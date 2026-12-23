//! Receives the icons other programs show in the tray.
//!
//! Programs send them to the first window of a certain class, which is
//! Explorer's. While the bar is on, a window of ours with that class is in
//! front of it. Everything is passed on to Explorer, so that its own tray is
//! complete at any moment: ours gone, for whatever reason, programs find
//! Explorer's again and nothing has to be put back.
//!
//! Programs wait for the answer. So this thread does nothing else, and waits
//! for Explorer only for a moment.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::Sender as Events;
use gpui::{Bounds, Point};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
  AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
  DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW, GetWindowRect, HMENU, HWND_BROADCAST,
  HWND_TOPMOST, IsWindow, MSG, MSGFLT_ALLOW, PostMessageW, PostThreadMessageW, RegisterClassW,
  RegisterWindowMessageW, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
  SendMessageTimeoutW, SendNotifyMessageW, SetWindowPos, WM_APP, WM_CLOSE, WM_COPYDATA, WM_DESTROY,
  WM_QUIT, WM_USER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::aside;
use super::band::Band;
use crate::notice::{Answer, Lost, Press, Table, Wire};
use crate::sys::Event;

/// Look whether we are still first, and which programs are gone.
const CHECK: u32 = WM_APP + 61;
/// After programs were asked for their icons, it is looked for those that
/// didn't answer: once most have, and once Windows has settled after a start.
const LOOKS: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(30)];
/// So long Explorer may take for its part, while a program waits.
const EXPLORER: u32 = 1000;

struct Shared {
  table: Mutex<Table>,
  /// Where the icon pressed last is on the screen: programs ask, to put
  /// something beside it.
  place: Mutex<Bounds<f32>>,
  events: Events<Event>,
  /// Its window, once there is one.
  window: AtomicIsize,
}

/// The one there is. The window's procedure has no other way to it.
static SHARED: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

fn shared() -> Option<Arc<Shared>> {
  SHARED
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .clone()
}

/// What apps have told a taskbar has changed.
pub(super) fn say(what: Event) {
  if let Some(shared) = shared() {
    let _ = shared.events.try_send(what);
  }
}

/// The tray, for as long as this is there.
pub struct Tray {
  shared: Arc<Shared>,
  window: isize,
  thread: Option<JoinHandle<()>>,
  /// That thread's id.
  id: u32,
}

/// Asks it to look after itself.
#[derive(Clone, Copy)]
pub struct Nudge(isize);

impl Nudge {
  pub fn check(self) {
    // SAFETY: only leaves a message for our own window.
    unsafe {
      let _ = PostMessageW(Some(super::hwnd(self.0)), CHECK, WPARAM(0), LPARAM(0));
    }
  }
}

impl Tray {
  /// # Errors
  /// If there can be no thread or window for it.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let shared = Arc::new(Shared {
      table: Mutex::default(),
      place: Mutex::default(),
      events,
      window: AtomicIsize::new(0),
    });
    *SHARED.lock().unwrap_or_else(PoisonError::into_inner) = Some(shared.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
      .name("taskbar-tray".into())
      .spawn(move || serve(&tx))?;
    let window = rx.recv().ok().flatten();
    if window.is_some() {
      let looked = shared.clone();
      std::thread::Builder::new()
        .name("taskbar-lost".into())
        .spawn(move || look_for_lost(&looked))?;
    }
    let (window, id) = window.ok_or(std::io::ErrorKind::Other)?;
    Ok(Self {
      shared,
      window,
      thread: Some(thread),
      id,
    })
  }

  #[must_use]
  pub fn nudge(&self) -> Nudge {
    Nudge(self.window)
  }

  /// Tells an icon's program that it was pressed. `place` is where the icon
  /// is, `at` the pointer.
  ///
  /// # Errors
  /// In words for the user, if Windows doesn't let us.
  pub fn press(
    &self,
    id: u64,
    press: Press,
    at: Point<f32>,
    place: Bounds<f32>,
  ) -> Result<(), String> {
    let table = self.shared.table.lock();
    let table = table.unwrap_or_else(PoisonError::into_inner);
    let Some(entry) = table.all.iter().find(|e| e.id == id) else {
      return Ok(());
    };
    *self
      .shared
      .place
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = place;
    let window = HWND(entry.window as usize as *mut core::ffi::c_void);
    if entry.callback == 0 {
      if !entry.early || press == Press::Over {
        return Ok(());
      }
      drop(table);
      return press_early(window, press);
    }
    // SAFETY: only leaves messages; a window that is gone is an error.
    unsafe {
      if press != Press::Over {
        // Its menu has to come in front, or it wouldn't close again.
        let _ = AllowSetForegroundWindow(super::watch::process_of(window));
      }
      for (wp, lp) in entry.messages(press, (at.x as i32, at.y as i32)) {
        let said = PostMessageW(Some(window), entry.callback, WPARAM(wp), LPARAM(lp));
        if said.is_err_and(|e| e.code() == ERROR_ACCESS_DENIED.to_hresult()) {
          return Err("It runs as administrator. Use its icon in Windows' own taskbar.".into());
        }
      }
    }
    Ok(())
  }
}

impl Drop for Tray {
  fn drop(&mut self) {
    // SAFETY: asks our own thread to end. It has a window, and so a queue.
    unsafe {
      let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    if let Some(thread) = self.thread.take() {
      // It may wait for Explorer, but not for long.
      for _ in 0..300 {
        if thread.is_finished() {
          let _ = thread.join();
          break;
        }
        std::thread::sleep(Duration::from_millis(10));
      }
    }
    let mut one = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    // Switched on again meanwhile, it is the next one's.
    one.take_if(|s| Arc::ptr_eq(s, &self.shared));
  }
}

/// Its program is all that is known of it.
fn press_early(window: HWND, press: Press) -> Result<(), String> {
  if matches!(press, Press::Left | Press::Double)
    && let Some(seen) = super::found::seen_of(super::watch::process_of(window))
    && super::forward(seen.0 as isize)
  {
    return Ok(());
  }
  Err(
    "It was running before Winoxide and hasn't said how its icon is pressed. Restart it, or use \
     its icon in Windows' own taskbar."
      .into(),
  )
}

/// Those that programs added before we were there, and didn't add again.
fn look_for_lost(tray: &Arc<Shared>) {
  let begun = Instant::now();
  for after in LOOKS {
    std::thread::sleep(after.saturating_sub(begun.elapsed()));
    // Switched off meanwhile, or another one's turn.
    if shared().is_none_or(|now| !Arc::ptr_eq(&now, tray)) {
      return;
    }
    // Not locked while Explorer is asked: that goes through our own window.
    let table = || tray.table.lock().unwrap_or_else(PoisonError::into_inner);
    let lost = super::found::lost(|window, uid, guid| table().knows(window, uid, guid));
    if lithe::platform::env_flag("TASKBAR_TRACE") {
      let name = |l: &Lost| format!("{} {}", l.program.rsplit('\\').next().unwrap_or(""), l.uid);
      let names: Vec<_> = lost.iter().map(name).collect();
      eprintln!(
        "tray: {} known, there before us {names:?}",
        table().all.len()
      );
    }
    let mut table = table();
    let before = table.shown();
    for l in lost {
      table.find(l);
    }
    let now = table.shown();
    if now != before {
      let _ = tray.events.try_send(Event::Tray(now));
    }
  }
}

fn serve(ready: &std::sync::mpsc::Sender<Option<(isize, u32)>>) {
  // SAFETY: a window of this thread, gone when it ends.
  unsafe {
    let window = window();
    let _ = ready.send(window.map(|w| (w.0 as isize, GetCurrentThreadId())));
    let Some(window) = window else { return };
    if let Some(shared) = shared() {
      shared.window.store(window.0 as isize, Ordering::Release);
    }
    // Programs with fewer rights than ours send their icons too.
    let _ = ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None);
    come_first(window);
    // As Explorer does when it is new: programs add their icons again.
    let created = RegisterWindowMessageW(w!("TaskbarCreated"));
    let _ = SendNotifyMessageW(HWND_BROADCAST, created, WPARAM(0), LPARAM(0));
    // And the buttons of their windows.
    let band = Band::put(window);
    if band.is_some() {
      Band::ask();
    }
    let mut msg = MSG::default();
    while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
      DispatchMessageW(&raw const msg);
    }
    if let Some(shared) = shared() {
      let _ =
        shared
          .window
          .compare_exchange(window.0 as isize, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
    drop(band);
    let _ = DestroyWindow(window);
  }
}

/// Never shown. It is where Explorer's is, for programs that ask.
///
/// # Safety
/// On the thread that will serve it.
unsafe fn window() -> Option<HWND> {
  let class = w!("Shell_TrayWnd");
  // SAFETY: registered once for this program, or already there.
  unsafe {
    let module = GetModuleHandleW(None).ok()?;
    RegisterClassW(&WNDCLASSW {
      lpfnWndProc: Some(proc),
      hInstance: module.into(),
      lpszClassName: class,
      ..WNDCLASSW::default()
    });
    let mut r = RECT::default();
    if let Some(real) = aside::main_bar() {
      let _ = GetWindowRect(real, &raw mut r);
    }
    CreateWindowExW(
      WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
      class,
      w!(""),
      WS_POPUP,
      r.left,
      r.top,
      r.right - r.left,
      r.bottom - r.top,
      None,
      None::<HMENU>,
      Some(module.into()),
      None,
    )
    .ok()
  }
}

/// Somebody here talks to Explorer itself right now.
static BACK: Mutex<()> = Mutex::new(());

/// Does something while Explorer's window is the first of its class. What is
/// asked through ours is answered, but space at the edge is not kept.
pub(super) fn behind<T>(what: impl FnOnce() -> T) -> T {
  // Only tried for by the tray's own thread, which answers meanwhile.
  let back = BACK.lock().unwrap_or_else(PoisonError::into_inner);
  let ours = shared().map(|s| super::hwnd(s.window.load(Ordering::Acquire)));
  let ours = ours.filter(|w| !w.is_invalid());
  let real = aside::main_bar();
  if let (Some(ours), Some(real)) = (ours, real) {
    let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: the order of our own window; it isn't shown by this.
    unsafe {
      let _ = SetWindowPos(ours, Some(real), 0, 0, 0, 0, keep);
    }
  }
  let done = what();
  drop(back);
  if let Some(ours) = ours {
    come_first(ours);
  }
  done
}

/// Programs look for the first window of this class.
fn come_first(window: HWND) {
  let Ok(_back) = BACK.try_lock() else { return };
  // SAFETY: the order of our own window; it isn't shown by this.
  unsafe {
    let first = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null());
    if first.is_ok_and(|f| f == window) {
      return;
    }
    let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, keep);
  }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  match msg {
    // SAFETY: Windows hands over a whole structure for the call's time.
    WM_COPYDATA => return unsafe { sent(wp, lp) },
    CHECK => {
      come_first(h);
      prune();
      Band::prune();
      return LRESULT(0);
    }
    // Meant for Explorer, from whoever sends it: that asks whether to shut
    // down. Ours ends in another way.
    WM_CLOSE => {
      if let Some(real) = aside::main_bar() {
        // SAFETY: only leaves a message.
        let _ = unsafe { PostMessageW(Some(real), WM_CLOSE, wp, lp) };
      }
      return LRESULT(0);
    }
    WM_DESTROY => return LRESULT(0),
    // What else programs say to the taskbar is Explorer's.
    // Numbers above these are broadcast, and it hears those itself.
    _ if (WM_USER..0xC000).contains(&msg) => return pass_on(msg, wp, lp),
    _ => {}
  }
  // SAFETY: the default for our own window.
  unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// # Safety
/// `lp` is what came with `WM_COPYDATA`.
unsafe fn sent(wp: WPARAM, lp: LPARAM) -> LRESULT {
  // SAFETY: as promised above; the data is as long as it says.
  let (kind, bytes) = unsafe {
    let Some(data) = (lp.0 as *const COPYDATASTRUCT).as_ref() else {
      return LRESULT(0);
    };
    if data.lpData.is_null() {
      return pass_on(WM_COPYDATA, wp, lp);
    }
    let len = data.cbData as usize;
    (
      data.dwData,
      std::slice::from_raw_parts(data.lpData.cast::<u8>(), len),
    )
  };
  let Some(shared) = shared() else {
    return pass_on(WM_COPYDATA, wp, lp);
  };
  match kind {
    // An icon.
    1 => {
      let Some(wire) = Wire::read(bytes) else {
        return pass_on(WM_COPYDATA, wp, lp);
      };
      // Winoxide has its own button on the bar.
      let handle = |h: u32| HWND(h as usize as *mut core::ffi::c_void);
      if super::watch::process_of(handle(wire.window)) == std::process::id() {
        return pass_on(WM_COPYDATA, wp, lp);
      }
      let picture = |icon: u32| icons::of_handle(icon as usize as isize);
      let program = |window: u32| super::watch::program(super::watch::process_of(handle(window)));
      let taken = {
        let mut table = shared.table.lock().unwrap_or_else(PoisonError::into_inner);
        let before = table.shown();
        let taken = table.heard(&wire, picture, program);
        let now = table.shown();
        if now != before {
          let _ = shared.events.try_send(Event::Tray(now));
        }
        taken
      };
      // Its own list stays complete, and it shows the notifications.
      let theirs = pass_on(WM_COPYDATA, wp, lp);
      if taken == Answer::No && theirs.0 == 1 {
        // It was there before us. Told that it isn't, most programs add it
        // anew; for the others, this is what we know.
        let mut table = shared.table.lock().unwrap_or_else(PoisonError::into_inner);
        let before = table.shown();
        table.adopt(&wire, picture, program);
        let now = table.shown();
        if now != before {
          let _ = shared.events.try_send(Event::Tray(now));
        }
      }
      match taken {
        Answer::Yes => LRESULT(1),
        Answer::No => LRESULT(0),
        Answer::Explorers => theirs,
      }
    }
    // Where an icon is: its corners, in two questions.
    3 => {
      let word = |at: usize| {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(four))
      };
      let (which, window, uid) = (word(4), word(16), word(20));
      let known = {
        let table = shared.table.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = table.all.iter();
        all.any(|e| Some(e.window) == window && (Some(e.uid) == uid || e.guid.is_some()))
      };
      let place = *shared.place.lock().unwrap_or_else(PoisonError::into_inner);
      if !known || place.size.width < 1.0 {
        return pass_on(WM_COPYDATA, wp, lp);
      }
      let at = if which == Some(2) {
        place.bottom_right()
      } else {
        place.origin
      };
      let (x, y) = (at.x as i32 & 0xFFFF, at.y as i32 & 0xFFFF);
      LRESULT((x | y << 16) as isize)
    }
    _ => pass_on(WM_COPYDATA, wp, lp),
  }
}

/// Explorer's part, and its answer.
fn pass_on(msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  let Some(real) = aside::main_bar() else {
    return LRESULT(1);
  };
  let mut answer = 0usize;
  // SAFETY: what `lp` points to lives until we answer; we wait no longer.
  unsafe {
    let flags = SMTO_ABORTIFHUNG;
    SendMessageTimeoutW(real, msg, wp, lp, flags, EXPLORER, Some(&raw mut answer));
  }
  LRESULT(answer as isize)
}

/// Programs that were ended take no leave.
fn prune() {
  let Some(shared) = shared() else { return };
  let mut table = shared.table.lock().unwrap_or_else(PoisonError::into_inner);
  let before = table.all.len();
  table.all.retain_mut(|e| {
    let window = HWND(e.window as usize as *mut core::ffi::c_void);
    // SAFETY: a plain query.
    if unsafe { IsWindow(Some(window)) }.as_bool() {
      return true;
    }
    // Which window it has was a guess: the icon is there while its program is.
    let other = (e.early && e.guid.is_some())
      .then(|| super::found::window_of(e.process))
      .flatten();
    if let Some(other) = other {
      e.window = other.0 as usize as u32;
    }
    other.is_some()
  });
  if table.all.len() != before {
    let _ = shared.events.try_send(Event::Tray(table.shown()));
  }
}
