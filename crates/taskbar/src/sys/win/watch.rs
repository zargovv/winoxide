//! Tells what windows there are, whenever that changes. Windows says when
//! (`SetWinEventHook`, from outside); nothing is looked up in between. No
//! window is asked anything that it would have to answer: one that hangs
//! can't hold this up.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use async_channel::Sender as Events;
use gpui::{Bounds, point, size};
use lithe::platform::desktop;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
  DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
  GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
  GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
  QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
  CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DestroyWindow, DispatchMessageW,
  EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
  EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
  EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND,
  EVENT_SYSTEM_MOVESIZESTART, EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow,
  GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HMENU,
  InternalGetWindowText, IsIconic, IsWindowVisible, IsZoomed, KillTimer, MSG, OBJID_WINDOW,
  PostThreadMessageW, RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW, SetTimer,
  WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_POWERBROADCAST,
  WM_QUIT, WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_APPWINDOW,
  WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
};
use windows::core::{BOOL, PWSTR, w};

use super::aside::Tell;
use super::tray::Nudge;
use super::typing::Typing;
use crate::model::{Filled, Layer, Seen, Win, covers, screen_of, spans};
use crate::sys::Event;

/// How long news are gathered before the windows are looked at again.
const GATHER: u32 = 50;
/// What the shell hook says of a window that asks for attention, and when the
/// keyboard's layout was changed.
const FLASH: usize = 0x8006;
const LANGUAGE: usize = 8;
/// The timer that gathers, and the one that looks at the layout.
const SOON: usize = 1;
const TYPING: usize = 2;
/// Looks once more when the screens have settled: a game that changes their
/// resolution goes on arranging itself after that, and not all of it is told.
const LATER: usize = 3;
const SETTLED: u32 = 1500;
/// Windows doesn't tell everybody of every change of layout: where there is more
/// than one, it is looked at this often.
const TYPES: u32 = 500;

/// The tray, while there is one.
static TRAY: Mutex<Option<Nudge>> = Mutex::new(None);

/// Looks after the tray too, from now on, or no more.
pub fn watch_tray(tray: Option<Nudge>) {
  *TRAY.lock().unwrap_or_else(PoisonError::into_inner) = tray;
}

thread_local! {
  static WATCHER: RefCell<Option<Watcher>> = const { RefCell::new(None) };
}

/// Watches for as long as it is there.
pub struct Watch {
  thread: Option<JoinHandle<()>>,
  id: u32,
}

impl Watch {
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(events: Events<Event>, bars: Tell) -> std::io::Result<Self> {
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
      .name("taskbar-watch".into())
      .spawn(move || {
        // SAFETY: the id of this thread.
        let _ = tx.send(unsafe { GetCurrentThreadId() });
        serve(events, bars);
      })?;
    Ok(Self {
      thread: Some(thread),
      id: rx.recv().unwrap_or_default(),
    })
  }
}

impl Drop for Watch {
  fn drop(&mut self) {
    let Some(thread) = self.thread.take() else {
      return;
    };
    // It may not have its message queue yet.
    while !thread.is_finished() {
      // SAFETY: asks our own thread to end.
      unsafe {
        let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
      }
      std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = thread.join();
  }
}

/// What a window's app is. It doesn't change while the window is there.
#[derive(Clone)]
struct Known {
  process: u32,
  app: String,
  program: String,
}

struct Watcher {
  events: Events<Event>,
  bars: Tell,
  window: HWND,
  shell_hook: u32,
  explorer_is_new: u32,
  /// Something changed and is looked at soon.
  due: bool,
  last: Seen,
  known: HashMap<isize, Known>,
  wants: Vec<isize>,
  /// Those that filled their screen while they were in front. Others that
  /// do, such as what a program lays over everything, don't count.
  full: Vec<isize>,
  /// The window the user is moving or resizing.
  moving: Option<isize>,
  /// The screens have changed, and what is on them still arranges itself.
  settling: bool,
  typing: Typing,
}

fn serve(events: Events<Event>, bars: Tell) {
  icons::prepare();
  // SAFETY: an invisible window and hooks of this thread, all gone below.
  unsafe {
    let Some(window) = window() else { return };
    let watcher = Watcher {
      events,
      bars,
      window,
      shell_hook: RegisterWindowMessageW(w!("SHELLHOOK")),
      explorer_is_new: RegisterWindowMessageW(w!("TaskbarCreated")),
      due: false,
      last: Seen::default(),
      known: HashMap::new(),
      wants: Vec::new(),
      full: Vec::new(),
      moving: None,
      settling: false,
      typing: Typing::default(),
    };
    WATCHER.set(Some(watcher));
    let _ = RegisterShellHookWindow(window);
    let hooks = [
      (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
      (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
      (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
      (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
      (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE),
      (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ]
    .map(|(from, to)| SetWinEventHook(from, to, None, Some(heard), 0, 0, WINEVENT_OUTOFCONTEXT));
    with(Watcher::look);
    let mut msg = MSG::default();
    while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
      DispatchMessageW(&raw const msg);
    }
    for hook in hooks {
      let _ = UnhookWinEvent(hook);
    }
    let _ = DeregisterShellHookWindow(window);
    WATCHER.set(None);
    let _ = DestroyWindow(window);
  }
}

fn with(what: impl FnOnce(&mut Watcher)) {
  WATCHER.with(|w| {
    // Windows may call back while it is asked something.
    if let Ok(mut w) = w.try_borrow_mut()
      && let Some(w) = &mut *w
    {
      what(w);
    }
  });
}

/// Not a message-only window: those hear none of the broadcasts.
///
/// # Safety
/// On the thread that will serve it.
unsafe fn window() -> Option<HWND> {
  let class = w!("Winoxide.Taskbar.Watch");
  // SAFETY: registered once, or already there.
  unsafe {
    let module = GetModuleHandleW(None).ok()?;
    RegisterClassW(&WNDCLASSW {
      lpfnWndProc: Some(proc),
      hInstance: module.into(),
      lpszClassName: class,
      ..WNDCLASSW::default()
    });
    CreateWindowExW(
      WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0),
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
    .ok()
  }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  match msg {
    WM_TIMER if wp.0 == TYPING => {
      with(Watcher::look_at_typing);
      return LRESULT(0);
    }
    WM_TIMER => {
      // SAFETY: our own timer.
      let _ = unsafe { KillTimer(Some(h), wp.0) };
      with(|w| {
        w.settling &= wp.0 != LATER;
        w.look();
      });
      return LRESULT(0);
    }
    WM_DISPLAYCHANGE => with(|w| {
      w.say(Event::Screens);
      w.settling = true;
      w.soon();
      // SAFETY: a timer of our own window; one that runs begins anew.
      unsafe {
        SetTimer(Some(w.window), LATER, SETTLED, None);
      }
    }),
    WM_TIMECHANGE | WM_POWERBROADCAST => with(|w| w.say(Event::Time)),
    WM_SETTINGCHANGE => with(|w| w.say(Event::Look)),
    // Windows ends, and us with it: Explorer keeps its setting for the next
    // time, so it has to be the user's.
    WM_ENDSESSION if wp.0 != 0 => super::put_back(),
    _ => with(|w| {
      if msg == w.shell_hook && wp.0 & 0xFFFF == FLASH {
        if !w.wants.contains(&lp.0) {
          w.wants.push(lp.0);
        }
        w.soon();
      } else if msg == w.shell_hook && wp.0 == LANGUAGE {
        w.look_at_typing();
      } else if msg == w.explorer_is_new {
        w.bars.new_explorer();
      }
    }),
  }
  // SAFETY: the default for our own window.
  unsafe { DefWindowProcW(h, msg, wp, lp) }
}

unsafe extern "system" fn heard(
  _: HWINEVENTHOOK,
  event: u32,
  h: HWND,
  object: i32,
  child: i32,
  _: u32,
  _: u32,
) {
  if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
    return;
  }
  with(|w| {
    if event == EVENT_OBJECT_SHOW {
      let name = super::class(h);
      // Explorer's: one of ours has the class too.
      let bar = name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd";
      if bar && process_of(h) != std::process::id() {
        w.bars.shown();
        return;
      }
    }
    match event {
      EVENT_SYSTEM_MOVESIZESTART => w.moving = Some(h.0 as isize),
      EVENT_SYSTEM_MOVESIZEEND => w.moving = None,
      _ => {}
    }
    // Of all that moves and changes its name, only what is on the bar
    // matters, what is in front, and what comes forward or goes.
    let moved = event == EVENT_OBJECT_LOCATIONCHANGE || event == EVENT_OBJECT_NAMECHANGE;
    if !moved || w.minds(h.0 as isize) {
      w.soon();
    }
  });
}

impl Watcher {
  /// Whether it matters where this window is. A game may not belong on the
  /// bar, and still fill the screen or stop doing so.
  fn minds(&self, id: isize) -> bool {
    self.known.contains_key(&id) || self.last.front == Some(id) || self.full.contains(&id)
  }

  fn say(&self, event: Event) {
    let _ = self.events.send_blocking(event);
  }

  fn soon(&mut self) {
    if !std::mem::replace(&mut self.due, true) {
      // SAFETY: a timer of our own window.
      unsafe {
        SetTimer(Some(self.window), SOON, GATHER, None);
      }
    }
  }

  fn look_at_typing(&mut self) {
    let was = self.typing.is_a_choice();
    if self.typing.look() {
      self.say(Event::Layouts(self.typing.now.clone()));
    }
    let is = self.typing.is_a_choice();
    // SAFETY: a timer of our own window.
    unsafe {
      if is && !was {
        SetTimer(Some(self.window), TYPING, TYPES, None);
      } else if was && !is {
        let _ = KillTimer(Some(self.window), TYPING);
      }
    }
  }

  fn look(&mut self) {
    self.due = false;
    self.look_at_typing();
    // A new Explorer is in front of it, and what has ended may have had an
    // icon.
    if let Some(tray) = *TRAY.lock().unwrap_or_else(PoisonError::into_inner) {
      tray.check();
    }
    let seen = self.seen();
    if seen != self.last {
      if lithe::platform::env_flag("TASKBAR_TRACE") {
        let (front, ours) = (seen.front, seen.ours);
        eprintln!("seen: front {front:?} ours {ours} filled {:?}", seen.filled);
      }
      self.last = seen.clone();
      self.say(Event::Seen(seen));
    }
  }

  fn seen(&mut self) -> Seen {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: the callback only adds to `all`.
    let front = unsafe {
      let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
      GetForegroundWindow()
    };
    let screens: Vec<Bounds<f32>> = desktop::monitors().iter().map(|m| m.rect).collect();
    let mut stack: Vec<(HWND, bool)> = all.into_iter().map(|h| (h, belongs(h))).collect();
    // A game may not be one that belongs on the bar.
    stack.retain(|(h, belongs)| *belongs || self.full.contains(&(h.0 as isize)));
    let all: Vec<HWND> = stack.iter().filter(|(_, b)| *b).map(|(h, _)| *h).collect();
    let stack: Vec<HWND> = stack.into_iter().map(|(h, _)| h).collect();
    self
      .known
      .retain(|id, _| all.iter().any(|h| h.0 as isize == *id));
    let front_id = front.0 as isize;
    // One that went in the middle of it doesn't say that it is over.
    self
      .moving
      .take_if(|m| all.iter().all(|h| h.0 as isize != *m));
    self.wants.retain(|id| *id != front_id);
    let windows: Vec<Win> = all
      .iter()
      .filter_map(|h| self.window(*h, &screens))
      .collect();
    let owner = process_of(front);
    // Our own menus and bars come in front without being it.
    let ours = owner == std::process::id() && windows.iter().all(|w| w.id != front_id);
    // While one window hands over to the next, none is: nothing has changed.
    let between = front.is_invalid();
    let keeps = ours || between;
    let program = if ours { String::new() } else { program(owner) };
    let name = program.rsplit('\\').next().unwrap_or_default();
    let start = ["StartMenuExperienceHost.exe", "SearchHost.exe"];
    let filled = if ours {
      self.last.filled.clone()
    } else {
      // Between two windows it is still the last one's: a game that lost its
      // screen may be left so for seconds.
      let id = self.last.front.filter(|_| between).unwrap_or(front_id);
      let now = self.filled(super::hwnd(id), &stack, &screens);
      // A game that changes the resolution is out of shape for a moment.
      let same = self.last.front == Some(id) && self.last.filled.front.is_some();
      if self.settling && same && now.front.is_none() {
        self.last.filled.clone()
      } else {
        now
      }
    };
    Seen {
      ours: ours || between && self.last.ours,
      moving: self.moving.is_some(),
      front: if keeps {
        self.last.front
      } else {
        Some(front_id)
      },
      start: between && self.last.start || start.iter().any(|s| name.eq_ignore_ascii_case(s)),
      filled,
      windows,
    }
  }

  /// The screens that are filled. `stack` has the windows from the front.
  fn filled(&mut self, front: HWND, stack: &[HWND], screens: &[Bounds<f32>]) -> Filled {
    let front_id = front.0 as isize;
    let of_front = filled(front, screens).or_else(|| taken(front, screens));
    self
      .full
      .retain(|id| *id != front_id && stack.iter().any(|h| h.0 as isize == *id));
    if of_front.is_some() {
      self.full.push(front_id);
    }
    let layers = stack.iter().filter_map(|h| {
      // SAFETY: plain queries.
      let (small, on_top) = unsafe {
        let ex = GetWindowLongPtrW(*h, GWL_EXSTYLE) as u32;
        (IsIconic(*h).as_bool(), ex & WS_EX_TOPMOST.0 != 0)
      };
      let screen = monitor(*h).and_then(|m| screen_of(m, screens))?;
      (!small).then(|| Layer {
        screen,
        fills: self.full.contains(&(h.0 as isize)) && filled(*h, screens).is_some(),
        on_top,
      })
    });
    Filled::of(of_front, layers)
  }

  fn window(&mut self, h: HWND, screens: &[Bounds<f32>]) -> Option<Win> {
    let id = h.0 as isize;
    let process = process_of(h);
    // Our own windows are shown a moment before they say which app they
    // are: until they do, they are asked again rather than taken for the
    // program.
    let unsaid = |k: &Known| k.process == std::process::id() && k.app == k.program.to_lowercase();
    let cached = self.known.get(&id).filter(|k| k.process == process);
    let known = if let Some(known) = cached.filter(|k| !unsaid(k)) {
      known.clone()
    } else if let Some(mut known) = cached.cloned() {
      if let Some(app) = app_id(h) {
        known.app = app;
        self.known.insert(id, known.clone());
      }
      known
    } else {
      let program = program(process);
      let app = app_id(h).unwrap_or_else(|| program.to_lowercase());
      let known = Known {
        process,
        app,
        program,
      };
      self.known.insert(id, known.clone());
      known
    };
    if known.app.is_empty() {
      return None;
    }
    let mut title = [0u16; 256];
    // SAFETY: the buffer goes with its length; reads what Windows remembers
    // without asking the window.
    let (len, minimized, maximized) = unsafe {
      (
        InternalGetWindowText(h, &mut title),
        IsIconic(h).as_bool(),
        IsZoomed(h).as_bool(),
      )
    };
    let rect = frame(h);
    Some(Win {
      id,
      app: known.app,
      program: known.program,
      title: super::text(&title[..len.max(0) as usize]),
      screen: monitor(h).and_then(|m| screen_of(m, screens)).unwrap_or(0),
      rect,
      minimized,
      maximized,
      wants: self.wants.contains(&id),
    })
  }
}

unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
  // SAFETY: `data` is the `Vec` in `seen`, alive for the whole enumeration.
  let all = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
  all.push(h);
  BOOL(1)
}

/// The rule of Windows' own taskbar, as far as it is documented: visible
/// windows without an owner, unless they say otherwise.
pub(super) fn belongs(h: HWND) -> bool {
  // SAFETY: plain queries.
  unsafe {
    if !IsWindowVisible(h).as_bool() {
      return false;
    }
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    if ex & WS_EX_APPWINDOW.0 == 0 {
      let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
      if owned || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
        return false;
      }
    }
    // On another virtual desktop, or an app from the Store that sleeps.
    let mut cloaked = 0u32;
    let asked = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
    if asked.is_ok() && cloaked != 0 {
      return false;
    }
  }
  !matches!(super::class(h).as_str(), "Progman" | "WorkerW")
}

pub(super) fn process_of(h: HWND) -> u32 {
  let mut process = 0;
  // SAFETY: writes one number.
  unsafe {
    GetWindowThreadProcessId(h, Some(&raw mut process));
  }
  process
}

pub(super) fn program(process: u32) -> String {
  let mut path = [0u16; 1024];
  let mut len = path.len() as u32;
  // SAFETY: the handle is closed here; the buffer goes with its length.
  unsafe {
    let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else {
      return String::new();
    };
    let read = QueryFullProcessImageNameW(
      handle,
      PROCESS_NAME_WIN32,
      PWSTR(path.as_mut_ptr()),
      &raw mut len,
    );
    let _ = CloseHandle(handle);
    if read.is_err() {
      return String::new();
    }
  }
  super::text(&path[..len as usize])
}

/// The id an app gave its window for the taskbar. Kept by Windows.
fn app_id(h: HWND) -> Option<String> {
  // SAFETY: the text handed out is freed here.
  unsafe {
    let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
    let key = PKEY_AppUserModel_ID;
    let value = store.GetValue(&raw const key).ok()?;
    let text = PropVariantToStringAlloc(&raw const value).ok()?;
    let id = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.as_ptr().cast()));
    (!id.is_empty()).then_some(id)
  }
}

fn bounds(r: RECT) -> Bounds<f32> {
  Bounds::new(
    point(r.left as f32, r.top as f32),
    size((r.right - r.left) as f32, (r.bottom - r.top) as f32),
  )
}

/// Where a window is seen: without the invisible edges it is resized by.
fn frame(h: HWND) -> Bounds<f32> {
  let mut r = RECT::default();
  // SAFETY: writes one rectangle.
  unsafe {
    let size = size_of::<RECT>() as u32;
    let seen = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size);
    if seen.is_err() {
      let _ = GetWindowRect(h, &raw mut r);
    }
  }
  bounds(r)
}

fn monitor(h: HWND) -> Option<Bounds<f32>> {
  let mut info = MONITORINFO {
    cbSize: size_of::<MONITORINFO>() as u32,
    ..MONITORINFO::default()
  };
  // SAFETY: writes one record of the stated size.
  let known = unsafe {
    let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
    GetMonitorInfoW(monitor, &raw mut info).as_bool()
  };
  known.then(|| bounds(info.rcMonitor))
}

/// The monitor a window has to itself, which a maximized one with a title bar
/// doesn't count as.
fn filled(h: HWND, screens: &[Bounds<f32>]) -> Option<usize> {
  if h.is_invalid() || matches!(super::class(h).as_str(), "Progman" | "WorkerW") {
    return None;
  }
  // SAFETY: plain queries.
  let (style, shown, zoomed) = unsafe {
    (
      GetWindowLongPtrW(h, GWL_STYLE) as u32,
      IsWindowVisible(h).as_bool(),
      IsZoomed(h).as_bool(),
    )
  };
  let titled = style & WS_CAPTION.0 == WS_CAPTION.0;
  if !shown || zoomed && titled {
    return None;
  }
  let (is, all) = (frame(h), monitor(h)?);
  let bare = !titled && style & WS_THICKFRAME.0 == 0;
  let has = covers(is, all) || bare && !zoomed && spans(is, all);
  has.then(|| screen_of(all, screens)).flatten()
}

/// The monitor a game in exclusive full screen has, where its window doesn't
/// tell: some leave it as large as it was. `front` is the window in front, as
/// a game that isn't has let go of the screen.
fn taken(front: HWND, screens: &[Bounds<f32>]) -> Option<usize> {
  // Start and other parts of Windows may be in front while a game that isn't
  // is still said to have a screen.
  let class = super::class(front);
  if front.is_invalid()
    || matches!(
      class.as_str(),
      "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow"
    )
  {
    return None;
  }
  // SAFETY: a plain query.
  let style = unsafe { GetWindowLongPtrW(front, GWL_STYLE) } as u32;
  let (is, all) = (frame(front), monitor(front)?);
  // Only asked for what may be one: it is a question to the shell.
  let large = is.size.width >= all.size.width / 3.0 && is.size.height >= all.size.height / 3.0;
  let may = large && style & WS_THICKFRAME.0 == 0;
  (may && desktop::exclusive())
    .then(|| screen_of(all, screens))
    .flatten()
}
