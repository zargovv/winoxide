//! Puts Windows' own taskbar aside and back. The only place that touches it.
//!
//! Two things are changed, both from outside: the setting "Automatically hide
//! the taskbar", which gives windows its space, and whether its windows are
//! shown. The setting as it was found is written down first, so that it can
//! be put back by whoever is left: us, the guard, or the next start.
//!
//! Explorer is asked and waited for here, so all of it has a thread of its
//! own.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::Sender as Events;
use gpui::{Bounds, Point};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
  GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::Shell::{
  ABE_BOTTOM, ABM_GETSTATE, ABM_NEW, ABM_REMOVE, ABM_SETPOS, ABM_SETSTATE, ABS_AUTOHIDE,
  APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
  FindWindowExW, GetForegroundWindow, GetWindowRect, IsWindowVisible, SW_HIDE, SW_SHOWNA,
  SetForegroundWindow, ShowWindowAsync, WM_APP,
};
use windows::core::{PCWSTR, w};

use crate::sys::{Event, Kept};

const FILE: &str = "taskbar-was.txt";
/// Explorer is busy with the changed setting for so long, and shows the bar
/// again meanwhile.
const SETTLING: Duration = Duration::from_millis(1800);
/// The bar is lent for at least so long: it has to come out first.
const LENT: Duration = Duration::from_secs(2);
/// How long Explorer is given to let go of its bar at the start, one wait
/// after the other: at logon it is still busy starting.
const PATIENCE: [Duration; 7] = [
  SETTLING,
  Duration::from_millis(900),
  Duration::from_millis(900),
  Duration::from_secs(2),
  Duration::from_secs(3),
  Duration::from_secs(5),
  Duration::from_secs(8),
];
/// Shown more often than this within [`FIGHT`], Windows' bar is left out for
/// [`TRUCE`] before it is put aside again.
const ROUNDS: usize = 12;
const FIGHT: Duration = Duration::from_secs(10);
const TRUCE: Duration = Duration::from_secs(4);
/// So many truces within [`WAR`], and Windows wants its bar back for good.
const TRUCES: usize = 5;
const WAR: Duration = Duration::from_secs(180);
const ASKED_BACK: &str = "Windows' own taskbar was asked back.";

fn refused_at_start() -> String {
  let waited: Duration = PATIENCE.iter().sum();
  format!(
    "Windows kept its own taskbar out for {} s after being asked to hide it, so that is back.",
    waited.as_secs()
  )
}

fn refused_later() -> String {
  format!(
    "Windows kept bringing its own taskbar back ({TRUCES} times in {} minutes, each time more than \
     {ROUNDS} times in {} s), so that is back.",
    WAR.as_secs() / 60,
    FIGHT.as_secs()
  )
}

enum Order {
  /// One of its windows was shown.
  Shown,
  Lend,
  /// Keep this space free at the lower edge, for these windows of ours.
  Reserve(Vec<(isize, Bounds<f32>)>),
  /// Explorer may have started anew, and knows of no space then.
  New,
  Stop,
}

/// Windows' taskbar, aside for as long as this is there.
pub struct Aside {
  orders: Sender<Order>,
  thread: Option<JoinHandle<()>>,
}

/// Tells that one of Windows' bars was shown.
#[derive(Clone)]
pub struct Tell(Sender<Order>);

impl Tell {
  pub fn shown(&self) {
    let _ = self.0.send(Order::Shown);
  }

  pub fn new_explorer(&self) {
    let _ = self.0.send(Order::Shown);
    let _ = self.0.send(Order::New);
  }
}

impl Aside {
  /// # Errors
  /// If there can be no thread for it.
  pub fn put(events: Events<Event>) -> std::io::Result<Self> {
    let (orders, todo) = channel();
    let thread = std::thread::Builder::new()
      .name("taskbar-aside".into())
      .spawn(move || serve(&todo, &events))?;
    Ok(Self {
      orders,
      thread: Some(thread),
    })
  }

  #[must_use]
  pub fn tell(&self) -> Tell {
    Tell(self.orders.clone())
  }

  /// Brings Windows' bar out for as long as it is used.
  pub fn lend(&self) {
    let _ = self.orders.send(Order::Lend);
  }

  pub fn reserve(&self, places: Vec<(isize, Bounds<f32>)>) {
    let _ = self.orders.send(Order::Reserve(places));
  }

  /// Puts it back. Waits for that, but not for an Explorer that hangs: then
  /// the thread does it once it can.
  pub fn end(mut self) {
    let _ = self.orders.send(Order::Stop);
    let Some(thread) = self.thread.take() else {
      return;
    };
    let began = Instant::now();
    while !thread.is_finished() && began.elapsed() < Duration::from_secs(3) {
      std::thread::sleep(Duration::from_millis(10));
    }
    if thread.is_finished() {
      let _ = thread.join();
    }
  }
}

impl Drop for Aside {
  fn drop(&mut self) {
    let _ = self.orders.send(Order::Stop);
  }
}

/// Explorer's main bar. Ours has the same class, and may be another run's.
pub(super) fn main_bar() -> Option<HWND> {
  let mut last = None;
  // SAFETY: looks for windows by their class.
  while let Ok(next) = unsafe { FindWindowExW(None, last, w!("Shell_TrayWnd"), PCWSTR::null()) } {
    let program = super::watch::program(super::watch::process_of(next));
    if program.to_lowercase().ends_with(r"\explorer.exe") {
      return Some(next);
    }
    last = Some(next);
  }
  None
}

/// Every taskbar of Windows: the main one and those of the other monitors.
fn bars() -> Vec<HWND> {
  let mut all: Vec<HWND> = main_bar().into_iter().collect();
  // SAFETY: looks for windows by their class.
  unsafe {
    let mut last = None;
    while let Ok(next) = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
      all.push(next);
      last = Some(next);
      if all.len() > 32 {
        break;
      }
    }
  }
  all
}

/// A check of ours, or a desktop without Explorer: there is nothing to touch.
fn hands_off() -> bool {
  left_alone() || bars().is_empty()
}

fn left_alone() -> bool {
  std::env::var("WINOXIDE_TASKBAR").is_ok_and(|v| v == "leave")
}

fn show(on: bool) {
  for bar in bars() {
    // SAFETY: asks for it and doesn't wait for Explorer.
    unsafe {
      let _ = ShowWindowAsync(bar, if on { SW_SHOWNA } else { SW_HIDE });
    }
  }
}

fn any_shown() -> bool {
  // SAFETY: plain queries.
  let shown = |bar: &HWND| unsafe { IsWindowVisible(*bar) }.as_bool();
  bars().iter().any(shown)
}

fn data() -> APPBARDATA {
  APPBARDATA {
    cbSize: size_of::<APPBARDATA>() as u32,
    ..APPBARDATA::default()
  }
}

fn state() -> u32 {
  // SAFETY: a query; waits for Explorer.
  unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data()) as u32 }
}

/// Only where it differs: setting it again brings the bar out.
fn set_state(to: u32) {
  if state() == to {
    return;
  }
  let mut data = data();
  data.hWnd = bars().first().copied().unwrap_or_default();
  data.lParam = LPARAM(to as isize);
  // SAFETY: the documented way to change this setting; waits for Explorer.
  unsafe {
    SHAppBarMessage(ABM_SETSTATE, &raw mut data);
  }
}

fn kept() -> Option<Kept> {
  let text = std::fs::read_to_string(settings::path(FILE)?).ok()?;
  Kept::of(&text)
}

/// Puts Windows' taskbar back as it was found, if somebody changed it.
pub fn put_back() {
  let Some(kept) = kept() else { return };
  if hands_off() {
    return;
  }
  show(true);
  set_state(kept.state);
  if let Some(file) = settings::path(FILE) {
    let _ = std::fs::remove_file(file);
  }
  // From another process: ours may have hidden it meanwhile. Now that the
  // file is gone, it gives up (`hide_again`).
  show(true);
}

/// Hides it once more. Not if somebody else has put it back: then the file
/// is gone, and so is the user's wish for it.
fn hide_again() -> bool {
  let Some(was) = kept() else { return false };
  show(false);
  // A new Explorer starts with the bar out.
  set_state(state() | ABS_AUTOHIDE);
  // It may have been put back right now, between the two.
  if kept().is_none() {
    show(true);
    set_state(was.state);
    return false;
  }
  true
}

/// The same, if it was this process that changed it: the guard's part. By
/// then another run may have its hands on it.
pub fn put_back_by(process: u32) {
  if kept().is_some_and(|k| k.by == process) {
    put_back();
  }
}

/// Puts it aside. False if it won't go: then it is back as it was.
fn put_aside(todo: &Receiver<Order>, later: &mut Vec<Order>) -> Option<bool> {
  // What an earlier run found is how it was; what is there now may be ours.
  let found = kept().map_or_else(state, |k| k.state);
  let by = std::process::id();
  if let Err(e) = settings::write(FILE, &Kept { state: found, by }.text()) {
    eprintln!("taskbar: left as it is, the setting can't be kept: {e}");
    return Some(false);
  }
  for wait in PATIENCE {
    // A new Explorer, as at logon, starts with the bar out and the setting as
    // it was: asked again, it is only changed where it differs.
    set_state(found | ABS_AUTOHIDE);
    if stopped(todo, wait, later) {
      return None;
    }
    show(false);
    if stopped(todo, Duration::from_millis(400), later) {
      return None;
    }
    if !any_shown() {
      return Some(true);
    }
  }
  put_back();
  Some(false)
}

/// Waits, unless it is told to stop. Space asked for meanwhile is for `later`.
fn stopped(todo: &Receiver<Order>, wait: Duration, later: &mut Vec<Order>) -> bool {
  let until = Instant::now() + wait;
  loop {
    let left = until.saturating_duration_since(Instant::now());
    match todo.recv_timeout(left) {
      Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return true,
      Err(RecvTimeoutError::Timeout) => return false,
      Ok(order @ (Order::Reserve(_) | Order::New)) => later.push(order),
      Ok(_) => {}
    }
  }
}

fn serve(todo: &Receiver<Order>, events: &Events<Event>) {
  let touch = !hands_off();
  let mut later = Vec::new();
  if touch {
    match put_aside(todo, &mut later) {
      Some(true) => {}
      Some(false) => {
        let _ = events.send_blocking(Event::GaveUp(refused_at_start()));
        return;
      }
      None => return put_back(),
    }
  }
  // Beside Explorer's own tray, in a check on the desktop, it stays the only.
  if touch || bars().is_empty() {
    let _ = events.send_blocking(Event::Aside);
  }
  let mut reserved: Vec<isize> = Vec::new();
  let mut places = Vec::new();
  let mut explorer = main_bar();
  let mut again: Vec<Instant> = Vec::new();
  let mut truces: Vec<Instant> = Vec::new();
  loop {
    let order = if later.is_empty() {
      todo.recv().unwrap_or(Order::Stop)
    } else {
      later.remove(0)
    };
    match order {
      Order::Shown if touch => {
        again.retain(|t| t.elapsed() < FIGHT);
        again.push(Instant::now());
        if again.len() > ROUNDS {
          // It wants it now, for something: it may have it for a moment.
          truces.retain(|t| t.elapsed() < WAR);
          truces.push(Instant::now());
          if truces.len() >= TRUCES {
            let _ = events.send_blocking(Event::GaveUp(refused_later()));
            break;
          }
          eprintln!("taskbar: Windows' own bar is left out for a moment");
          if stopped(todo, TRUCE, &mut later) {
            break;
          }
          // What was heard meanwhile was the same; anything else waits.
          loop {
            match todo.try_recv() {
              Ok(Order::Shown) => {}
              Ok(other) => break later.push(other),
              Err(_) => break,
            }
          }
          again.clear();
        }
        if !hide_again() {
          let _ = events.send_blocking(Event::GaveUp(ASKED_BACK.into()));
          break;
        }
      }
      Order::Lend if touch => {
        let _ = events.send_blocking(Event::Lent(true));
        let on = lend(todo, &mut later);
        let _ = events.send_blocking(Event::Lent(false));
        if !on {
          break;
        }
      }
      Order::Reserve(wanted) if touch => {
        places = wanted;
        reserve(&mut reserved, &places);
      }
      Order::New if touch => {
        let now = main_bar();
        if now.is_some() && now != explorer {
          explorer = now;
          reserved.clear();
          reserve(&mut reserved, &places);
        }
      }
      Order::Stop => break,
      Order::Shown | Order::Lend | Order::Reserve(_) | Order::New => {}
    }
  }
  reserve(&mut reserved, &[]);
  if touch {
    put_back();
  }
}

/// Shows Windows' main bar until the user has turned to something else.
/// False if it was told to stop meanwhile.
fn lend(todo: &Receiver<Order>, later: &mut Vec<Order>) -> bool {
  let Some(main) = bars().first().copied() else {
    return true;
  };
  // SAFETY: asks for it to be shown and in front; while it is, it stays out.
  unsafe {
    let _ = ShowWindowAsync(main, SW_SHOWNA);
    let _ = SetForegroundWindow(main);
  }
  let began = Instant::now();
  let mut idle = 0;
  loop {
    if stopped(todo, Duration::from_millis(250), later) {
      return false;
    }
    idle = if in_use(main) { 0 } else { idle + 1 };
    if began.elapsed() > LENT && idle >= 3 {
      break;
    }
  }
  // If it was asked back meanwhile, it shows itself, and that is heard.
  hide_again();
  true
}

/// The pointer is on the bar, or what came out of it is open.
fn in_use(bar: HWND) -> bool {
  let mut rect = RECT::default();
  // SAFETY: plain queries.
  let (front, known) = unsafe {
    (
      GetForegroundWindow(),
      GetWindowRect(bar, &raw mut rect).is_ok(),
    )
  };
  let pointer = lithe::platform::desktop::cursor().unwrap_or(Point { x: -1.0, y: -1.0 });
  let (x, y) = (pointer.x as i32, pointer.y as i32);
  let on_it = known && x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
  let name = super::class(front);
  on_it || name == "Shell_TrayWnd" || name.starts_with("TopLevelWindowForOverflow")
}

/// Keeps the places free the official way, and lets go of the others.
fn reserve(reserved: &mut Vec<isize>, places: &[(isize, Bounds<f32>)]) {
  if reserved.is_empty() && places.is_empty() {
    return;
  }
  ask(reserved, places);
  for tries in 1..=3 {
    // Explorer tells the windows first.
    std::thread::sleep(Duration::from_millis(250));
    let missing = places.iter().filter(|(_, place)| !kept_free(*place));
    let missing: Vec<_> = missing.copied().collect();
    if missing.is_empty() {
      return;
    }
    eprintln!("taskbar: the space is not kept free, try {tries}");
    // The same place once more would be no news to it.
    let ids: Vec<isize> = missing.iter().map(|(id, _)| *id).collect();
    let others = places.iter().filter(|(id, _)| !ids.contains(id));
    let others: Vec<_> = others.copied().collect();
    ask(reserved, &others);
    ask(reserved, places);
  }
}

/// Whether maximized windows end above this place.
fn kept_free(place: Bounds<f32>) -> bool {
  let at = POINT {
    x: place.center().x as i32,
    y: place.center().y as i32,
  };
  let mut info = MONITORINFO {
    cbSize: size_of::<MONITORINFO>() as u32,
    ..MONITORINFO::default()
  };
  // SAFETY: plain queries; the structure says how large it is.
  let known = unsafe {
    let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
    GetMonitorInfoW(monitor, &raw mut info).as_bool()
  };
  !known || info.rcWork.bottom <= place.top() as i32 + 1
}

fn ask(reserved: &mut Vec<isize>, places: &[(isize, Bounds<f32>)]) {
  let bar = |id: isize| APPBARDATA {
    hWnd: super::hwnd(id),
    uCallbackMessage: WM_APP + 77,
    uEdge: ABE_BOTTOM,
    ..data()
  };
  // SAFETY: documented calls about our own windows; they wait for Explorer.
  super::tray::behind(|| unsafe {
    reserved.retain(|id| {
      let stays = places.iter().any(|(p, _)| p == id);
      if !stays {
        SHAppBarMessage(ABM_REMOVE, &mut bar(*id));
      }
      stays
    });
    for (id, place) in places {
      let mut data = bar(*id);
      if !reserved.contains(id) {
        SHAppBarMessage(ABM_NEW, &raw mut data);
        reserved.push(*id);
      }
      data.rc = RECT {
        left: place.left() as i32,
        top: place.top() as i32,
        right: place.right() as i32,
        bottom: place.bottom() as i32,
      };
      // It moves the place off other programs' bars, but our window is where
      // it is, and Windows' own bar doesn't take any.
      SHAppBarMessage(ABM_SETPOS, &raw mut data);
    }
  });
}
