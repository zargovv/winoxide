//! The notifications Windows keeps. It tells only packaged apps when one
//! comes, so the folder it keeps them in is the doorbell: nothing in there is
//! read, but when it changes, Windows is asked.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use async_channel::Sender as Events;
use windows::UI::Notifications::Management::{
  UserNotificationListener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, SYSTEMTIME, WAIT_OBJECT_0};
use windows::Win32::Globalization::{
  DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::Storage::FileSystem::{
  FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
  FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
  CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::core::{HSTRING, PCWSTR, Result};

use super::media::wait;
use crate::sys::{Date, Event, Note, Notes};

/// How long it goes on without a ring: one may be missed, and Windows doesn't
/// ring for what was taken away.
const SELDOM: Duration = Duration::from_secs(180);
/// While the panel is open.
const OFTEN: Duration = Duration::from_secs(3);
/// It rings many times for one.
const SETTLES: Duration = Duration::from_millis(250);
/// More of its words than this nobody reads here.
const WORDS: usize = 400;
/// Seconds between Windows' first year and everybody else's.
const SINCE: i64 = 11_644_473_600;

enum Order {
  Open(bool),
  Remove(Vec<u32>),
}

/// A handle that is closed with the last who has it.
struct Wake(HANDLE);

// SAFETY: an event may be used from any thread.
unsafe impl Send for Wake {}
// SAFETY: as above.
unsafe impl Sync for Wake {}

impl Drop for Wake {
  fn drop(&mut self) {
    // SAFETY: ours, and nobody has it any more.
    unsafe {
      let _ = CloseHandle(self.0);
    }
  }
}

/// Tells of them for as long as this is there.
pub struct Listener {
  orders: Option<Sender<Order>>,
  wake: Arc<Wake>,
}

impl Listener {
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (orders, todo) = channel();
    // SAFETY: a new event, closed with its last owner.
    let wake = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
    let wake = Arc::new(Wake(wake.map_err(std::io::Error::other)?));
    let woken = wake.clone();
    // Nobody waits for its end: Windows takes its time to answer.
    std::thread::Builder::new()
      .name("taskbar-notes".into())
      .spawn(move || {
        // SAFETY: COM for this thread, for as long as it lives.
        unsafe {
          let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if let Err(e) = serve(&todo, &woken, &events) {
          eprintln!("taskbar: no notifications: {e}");
          let _ = events.try_send(Event::Notes(Notes {
            allowed: Some(false),
            all: Vec::new(),
          }));
        }
        // SAFETY: as above.
        unsafe { CoUninitialize() };
      })?;
    Ok(Self {
      orders: Some(orders),
      wake,
    })
  }

  fn order(&self, order: Order) {
    if let Some(orders) = &self.orders {
      let _ = orders.send(order);
    }
    self.wake();
  }

  fn wake(&self) {
    // SAFETY: the event lives as long as this.
    unsafe {
      let _ = SetEvent(self.wake.0);
    }
  }

  /// Somebody looks at them, or no longer does.
  pub fn open(&self, on: bool) {
    self.order(Order::Open(on));
  }

  /// Takes these away, from Windows' own list too.
  pub fn remove(&self, ids: Vec<u32>) {
    self.order(Order::Remove(ids));
  }
}

impl Drop for Listener {
  fn drop(&mut self) {
    self.orders = None;
    self.wake();
  }
}

/// The folder Windows keeps them in, as far as it says that it changed.
struct Bell(Option<HANDLE>);

impl Bell {
  fn new() -> Self {
    let Some(home) = std::env::var_os("LOCALAPPDATA") else {
      return Self(None);
    };
    let folder = std::path::Path::new(&home).join(r"Microsoft\Windows\Notifications");
    let what = FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // SAFETY: the path lives through the call. Closed when this goes.
    let there =
      unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder.as_os_str()), false, what) };
    Self(there.ok())
  }

  /// Until it has been silent for a moment, though not for ever.
  fn settle(&self) {
    let Some(bell) = self.0 else { return };
    let since = Instant::now();
    // SAFETY: the handle is ours and open.
    unsafe {
      while WaitForSingleObject(bell, SETTLES.as_millis() as u32) == WAIT_OBJECT_0
        && FindNextChangeNotification(bell).is_ok()
        && since.elapsed() < SETTLES * 8
      {}
    }
  }
}

impl Drop for Bell {
  fn drop(&mut self) {
    if let Some(bell) = self.0 {
      // SAFETY: the handle is ours.
      unsafe {
        let _ = FindCloseChangeNotification(bell);
      }
    }
  }
}

fn serve(todo: &Receiver<Order>, wake: &Wake, events: &Events<Event>) -> Result<()> {
  let listener = UserNotificationListener::Current()?;
  if listener.GetAccessStatus()? == Access::Unspecified {
    // Windows may ask the user, who may take long: it is looked at again.
    let _ = listener.RequestAccessAsync();
  }
  let bell = Bell::new();
  let mut known = HashMap::new();
  let mut told: Option<Notes> = None;
  let mut open = false;
  loop {
    // One that doesn't answer in time is asked again later.
    if let Ok(now) = look(&listener, &mut known)
      && told.as_ref() != Some(&now)
    {
      if events.send_blocking(Event::Notes(now.clone())).is_err() {
        return Ok(());
      }
      told = Some(now);
    }
    // Our own look rang it as well.
    bell.settle();
    let all = [Some(wake.0), bell.0];
    let all: Vec<HANDLE> = all.into_iter().flatten().collect();
    let pause = if open { OFTEN } else { SELDOM };
    // SAFETY: the handles are open for as long as this waits.
    let rang = unsafe { WaitForMultipleObjects(&all, false, pause.as_millis() as u32) };
    if rang.0 == WAIT_OBJECT_0.0 + 1 {
      bell.settle();
    }
    loop {
      match todo.try_recv() {
        Ok(Order::Open(on)) => open = on,
        Ok(Order::Remove(ids)) => {
          for id in ids {
            // It may be gone already.
            let _ = listener.RemoveNotification(id);
          }
        }
        Err(TryRecvError::Empty) => break,
        Err(TryRecvError::Disconnected) => return Ok(()),
      }
    }
  }
}

/// All there are, the latest first. Only what is new is read.
fn look(
  listener: &UserNotificationListener,
  known: &mut HashMap<(u32, i64), Note>,
) -> Result<Notes> {
  let access = listener.GetAccessStatus()?;
  if access != Access::Allowed {
    return Ok(Notes {
      allowed: (access == Access::Denied).then_some(false),
      all: Vec::new(),
    });
  }
  let there = wait(&listener.GetNotificationsAsync(NotificationKinds::Toast)?)?;
  let mut all = Vec::new();
  for one in &there {
    // One that just went away can't be asked any more.
    let Ok(key) = one
      .Id()
      .and_then(|id| Ok((id, one.CreationTime()?.UniversalTime)))
    else {
      continue;
    };
    all.push((
      key,
      known
        .remove(&key)
        .unwrap_or_else(|| read(&one, key.0, key.1)),
    ));
  }
  *known = all.iter().cloned().collect();
  let mut all: Vec<Note> = all.into_iter().map(|(_, note)| note).collect();
  all.sort_by_key(|n| std::cmp::Reverse((n.at, n.id)));
  Ok(Notes {
    allowed: Some(true),
    all,
  })
}

fn read(one: &UserNotification, id: u32, ticks: i64) -> Note {
  let app = one.AppInfo().ok();
  let of = |s: Result<HSTRING>| s.map(|s| s.to_string_lossy()).unwrap_or_default();
  let words = words(one).unwrap_or_default();
  let mut words = words.into_iter().filter(|w| !w.trim().is_empty());
  let (date, time, short) = when(ticks);
  Note {
    id,
    app: app
      .as_ref()
      .map(|a| of(a.AppUserModelId()))
      .unwrap_or_default(),
    name: app
      .and_then(|a| a.DisplayInfo().ok())
      .map(|d| of(d.DisplayName()))
      .unwrap_or_default(),
    title: words.next().unwrap_or_default(),
    body: words
      .collect::<Vec<_>>()
      .join("\n")
      .chars()
      .take(WORDS)
      .collect(),
    at: ticks / 10_000_000 - SINCE,
    date,
    time,
    short,
  }
}

fn words(one: &UserNotification) -> Result<Vec<String>> {
  let seen = one.Notification()?.Visual()?;
  let seen = seen.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
  let all = seen.GetTextElements()?;
  let all = all.into_iter().map(|t| t.Text());
  Ok(all.flatten().map(|t| t.to_string_lossy()).collect())
}

/// The day, the time and the day in short, as the user writes them.
fn when(ticks: i64) -> (Date, String, String) {
  let from = FILETIME {
    dwLowDateTime: ticks as u32,
    dwHighDateTime: (ticks >> 32) as u32,
  };
  let (mut plain, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
  let (mut time, mut short) = ([0u16; 80], [0u16; 80]);
  let user = PCWSTR::null();
  // SAFETY: buffers with their lengths, and times that live through the calls.
  unsafe {
    let _ = FileTimeToSystemTime(&raw const from, &raw mut plain);
    let _ = SystemTimeToTzSpecificLocalTime(None, &raw const plain, &raw mut here);
    let at = Some(&raw const here);
    GetTimeFormatEx(user, TIME_NOSECONDS, at, user, Some(&mut time));
    GetDateFormatEx(user, DATE_SHORTDATE, at, user, Some(&mut short), user);
  }
  let date = Date {
    year: here.wYear.into(),
    month: here.wMonth.into(),
    day: here.wDay.into(),
  };
  (date, super::text(&time), super::text(&short))
}
