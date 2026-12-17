//! Windows: one thread with an invisible window hears the shortcut
//! (`RegisterHotKey`) and keeps the cursor (`ClipCursor`). Windows lets the
//! cursor out whenever another window comes to the front, so it is looked at
//! then, and four times a second while it is kept. No hook sits in the way of
//! the mouse or the keyboard.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use gpui::Modifiers;
use lithe::Shortcut;
use plugin::{Home, Shown, Sign};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
  EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
  MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
  UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
  ClipCursor, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
  EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND, GetClipCursor, GetCursorPos, GetMessageW,
  HMENU, KillTimer, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetTimer,
  WINEVENT_OUTOFCONTEXT, WM_APP, WM_DISPLAYCHANGE, WM_HOTKEY, WM_TIMER, WNDCLASSW,
  WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, w};

use crate::pen::Pen;

/// How often it is looked at while the cursor is kept.
const LOOK: u32 = 250;
const HOTKEY: i32 = 1;
/// A trial, whether a shortcut can be had.
const TRIAL: i32 = 2;

/// To the window: keep it or let it go, take the shortcut anew, end.
const KEEP: u32 = WM_APP + 1;
const ASSIGN: u32 = WM_APP + 2;
const END: u32 = WM_APP + 3;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static KEPT: AtomicBool = AtomicBool::new(false);
static SHORTCUT: Mutex<Option<Shortcut>> = Mutex::new(None);

thread_local! {
  static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// For checks: says what it would do, and leaves the user's cursor and keys
/// alone.
fn is_dry() -> bool {
  std::env::var_os("CURSOR_DRY").is_some()
}

pub fn is_kept() -> bool {
  KEPT.load(Ordering::SeqCst)
}

/// Lets the cursor go at once, as all of Winoxide ends.
pub fn let_go() {
  if KEPT.swap(false, Ordering::SeqCst) {
    free();
  }
}

fn free() {
  if is_dry() {
    eprintln!("cursor: free");
    return;
  }
  // SAFETY: no rectangle means all screens. Refused, there is nothing to do.
  unsafe {
    let _ = ClipCursor(None);
  }
}

fn post(message: u32, what: bool) {
  let window = WINDOW.load(Ordering::SeqCst);
  if window != 0 {
    let window = HWND(window as *mut core::ffi::c_void);
    // SAFETY: only leaves a message. The window may be gone, and then nobody
    // has to hear it.
    unsafe {
      let _ = PostMessageW(Some(window), message, WPARAM(usize::from(what)), LPARAM(0));
    }
  }
}

fn assigned() -> Shortcut {
  let shortcut = SHORTCUT.lock().unwrap_or_else(PoisonError::into_inner);
  shortcut.clone().unwrap_or_default()
}

/// Windows' names for a shortcut.
fn chord(shortcut: &Shortcut) -> Option<(HOT_KEY_MODIFIERS, u32)> {
  let chord = shortcut.chords.first()?;
  let Modifiers {
    control,
    alt,
    shift,
    platform,
    ..
  } = chord.mods;
  let held = [
    (control, MOD_CONTROL),
    (alt, MOD_ALT),
    (shift, MOD_SHIFT),
    (platform, MOD_WIN),
  ];
  let mut mods = MOD_NOREPEAT;
  for (_, m) in held.into_iter().filter(|(on, _)| *on) {
    mods |= m;
  }
  Some((mods, u32::from(keys::code(&chord.key)?)))
}

/// Whether no other program has a shortcut. Returns at once.
pub fn is_free(shortcut: &Shortcut) -> bool {
  let Some((mods, key)) = chord(shortcut).filter(|_| !is_dry()) else {
    return true;
  };
  // SAFETY: asked for by this thread, and given back at once.
  unsafe {
    let free = RegisterHotKey(None, TRIAL, mods, key).is_ok();
    if free {
      let _ = UnregisterHotKey(None, TRIAL);
    }
    free
  }
}

/// Hears the shortcut for as long as it is there, and then lets go.
pub struct Keeper(Option<JoinHandle<()>>);

impl Keeper {
  /// # Errors
  /// If there can be no thread for it, or no window.
  pub fn start(home: Arc<dyn Home>, shortcut: &Shortcut) -> std::io::Result<Self> {
    *SHORTCUT.lock().unwrap_or_else(PoisonError::into_inner) = Some(shortcut.clone());
    let (tell, told) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
      .name("cursor-keeper".into())
      .spawn(move || serve(home, &tell))?;
    let started = told
      .recv()
      .unwrap_or_else(|_| Err(std::io::ErrorKind::BrokenPipe.into()));
    if let Err(e) = started {
      let _ = thread.join();
      return Err(e);
    }
    // A shortcut field wants to hear it too.
    keys::on_listening(|| post(ASSIGN, false));
    Ok(Self(Some(thread)))
  }

  #[expect(clippy::unused_self, reason = "only who has it may")]
  pub fn keep(&self, on: bool) {
    post(KEEP, on);
  }

  #[expect(clippy::unused_self, reason = "only who has it may")]
  pub fn assign(&self, shortcut: &Shortcut) {
    *SHORTCUT.lock().unwrap_or_else(PoisonError::into_inner) = Some(shortcut.clone());
    post(ASSIGN, true);
  }
}

impl Drop for Keeper {
  fn drop(&mut self) {
    post(END, true);
    if let Some(thread) = self.0.take() {
      let _ = thread.join();
    }
  }
}

/// The screen the cursor is kept on.
struct Kept {
  screen: [u16; 32],
  pen: Pen,
  hooks: [HWINEVENTHOOK; 2],
  _sign: Shown,
}

struct State {
  window: HWND,
  home: Arc<dyn Home>,
  kept: Option<Kept>,
}

fn serve(home: Arc<dyn Home>, tell: &std::sync::mpsc::Sender<std::io::Result<()>>) {
  // SAFETY: an invisible window of this thread, gone at the end.
  unsafe {
    let window = match window() {
      Ok(window) => window,
      Err(e) => {
        let _ = tell.send(Err(e.into()));
        return;
      }
    };
    let state = State {
      window,
      home,
      kept: None,
    };
    STATE.set(Some(state));
    WINDOW.store(window.0 as isize, Ordering::SeqCst);
    let _ = tell.send(Ok(()));
    with(|s| s.take_shortcut());
    let mut msg = MSG::default();
    while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
      DispatchMessageW(&raw const msg);
    }
    WINDOW.store(0, Ordering::SeqCst);
    with(State::release);
    STATE.set(None);
    // The shortcut goes with it.
    let _ = DestroyWindow(window);
  }
}

fn with(what: impl FnOnce(&mut State)) {
  STATE.with(|s| {
    // Windows may call back while it is asked something.
    if let Ok(mut s) = s.try_borrow_mut()
      && let Some(s) = &mut *s
    {
      what(s);
    }
  });
}

/// Not a message-only window: those aren't told when screens change.
///
/// # Safety
/// On the thread that will serve it.
unsafe fn window() -> windows::core::Result<HWND> {
  let class = w!("Winoxide.Cursor.Keeper");
  // SAFETY: registered once, or already there.
  unsafe {
    let module = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW {
      lpfnWndProc: Some(proc),
      hInstance: module.into(),
      lpszClassName: class,
      ..WNDCLASSW::default()
    });
    CreateWindowExW(
      WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
      class,
      w!(""),
      WS_POPUP,
      0,
      0,
      0,
      0,
      None,
      None::<HMENU>,
      Some(module.into()),
      None,
    )
  }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  match msg {
    WM_HOTKEY => with(|s| s.keep(s.kept.is_none())),
    KEEP => with(|s| s.keep(wp.0 != 0)),
    ASSIGN => with(|s| s.take_shortcut()),
    WM_TIMER => with(|s| s.look()),
    WM_DISPLAYCHANGE => with(State::screens_changed),
    // SAFETY: ends the loop of this thread.
    END => unsafe { PostQuitMessage(0) },
    // SAFETY: the default for our own window.
    _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
  }
  LRESULT(0)
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
  with(|s| s.look());
}

impl State {
  /// Takes the shortcut as it is now, or none while a field listens for one.
  fn take_shortcut(&self) {
    if is_dry() {
      eprintln!("cursor: shortcut {:?}", keys::text(&assigned()));
      return;
    }
    // SAFETY: of our own window. There may be none yet.
    unsafe {
      let _ = UnregisterHotKey(Some(self.window), HOTKEY);
    }
    if keys::is_listening() {
      return;
    }
    let shortcut = assigned();
    let Some((mods, key)) = chord(&shortcut) else {
      return;
    };
    // SAFETY: as above.
    if unsafe { RegisterHotKey(Some(self.window), HOTKEY, mods, key) }.is_err() {
      let keys = keys::text(&shortcut);
      let body = format!(
        "Another program has {keys}. Choose another shortcut in Winoxide's menu, under Shortcuts."
      );
      self.home.say("The cursor's shortcut is taken", &body);
    }
  }

  fn keep(&mut self, on: bool) {
    if !on {
      return self.release();
    }
    if self.kept.is_some() {
      return;
    }
    let mut at = POINT::default();
    // SAFETY: asks where the cursor is and what screen that is. Not told, it
    // is the main one.
    let (screen, pen) = unsafe {
      let _ = GetCursorPos(&raw mut at);
      let Some(found) = screen(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)) else {
        return;
      };
      found
    };
    if !put(pen) {
      let title = "The cursor could not be kept on this screen";
      return self.home.say(title, "Windows didn't allow it.");
    }
    let keys = keys::text(&assigned());
    let way = if keys.is_empty() {
      "Winoxide's menu lets it go.".into()
    } else {
      format!("{keys} lets it go.")
    };
    if !Sign::is_watched() {
      self.home.say("The cursor stays on this screen", &way);
    }
    let sign = Sign {
      plugin: crate::ID,
      glyph: "lock",
      says: "The cursor stays on its screen".into(),
    };
    // SAFETY: a timer of our own window, and hooks of this thread.
    let hooks = unsafe {
      SetTimer(Some(self.window), 1, LOOK, None);
      [EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MOVESIZEEND]
        .map(|e| SetWinEventHook(e, e, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT))
    };
    self.kept = Some(Kept {
      screen,
      pen,
      hooks,
      _sign: sign.show(),
    });
    KEPT.store(true, Ordering::SeqCst);
  }

  fn release(&mut self) {
    let Some(kept) = self.kept.take() else {
      return;
    };
    // SAFETY: ours, as made above.
    unsafe {
      let _ = KillTimer(Some(self.window), 1);
      for hook in kept.hooks {
        let _ = UnhookWinEvent(hook);
      }
    }
    KEPT.store(false, Ordering::SeqCst);
    // A game's own isn't ours to open.
    if now().is_none_or(|now| now == kept.pen) {
      free();
    }
  }

  fn look(&self) {
    if let Some(kept) = &self.kept
      && now().is_some_and(|now| kept.pen.is_left(&now))
    {
      // Refused, as while the screen is locked, the next look tries again.
      put(kept.pen);
    }
  }

  /// It stays on its screen if that moved or has another size, and goes free if
  /// that is gone.
  fn screens_changed(&mut self) {
    let Some(kept) = &mut self.kept else { return };
    let there = screens().into_iter().find(|(name, _)| *name == kept.screen);
    if let Some((_, pen)) = there {
      kept.pen = pen;
      put(pen);
    } else {
      self.release();
      let title = "The cursor is free again";
      self.home.say(title, "The screen it was kept on is gone.");
    }
  }
}

fn put(pen: Pen) -> bool {
  if is_dry() {
    eprintln!("cursor: kept in {pen:?}");
    return true;
  }
  let rect = RECT {
    left: pen.left,
    top: pen.top,
    right: pen.right,
    bottom: pen.bottom,
  };
  // SAFETY: the rectangle lives through the call.
  unsafe { ClipCursor(Some(&raw const rect)) }.is_ok()
}

fn pen(r: RECT) -> Pen {
  Pen {
    left: r.left,
    top: r.top,
    right: r.right,
    bottom: r.bottom,
  }
}

/// Where the cursor may go now.
fn now() -> Option<Pen> {
  let mut r = RECT::default();
  // SAFETY: writes the rectangle.
  unsafe { GetClipCursor(&raw mut r) }.ok()?;
  Some(pen(r))
}

/// A screen's name, which stays when it moves, and where it is.
fn screen(monitor: HMONITOR) -> Option<([u16; 32], Pen)> {
  let mut info = MONITORINFOEXW::default();
  info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
  // SAFETY: the size says which of the two records it is.
  let told = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) };
  told
    .as_bool()
    .then(|| (info.szDevice, pen(info.monitorInfo.rcMonitor)))
}

fn screens() -> Vec<([u16; 32], Pen)> {
  unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Vec` below, alive for the whole enumeration.
    unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) }.push(m);
    BOOL(1)
  }
  let mut all: Vec<HMONITOR> = Vec::new();
  // SAFETY: the callback only adds to `all`.
  unsafe {
    let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize));
  }
  all.into_iter().filter_map(screen).collect()
}
