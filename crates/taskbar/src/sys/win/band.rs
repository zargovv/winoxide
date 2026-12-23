//! Receives the buttons apps have for their windows on the taskbar.
//!
//! Apps ask Windows for a taskbar (`ITaskbarList3`), and that sends what they
//! say to a window the first taskbar names. While our tray is in front of
//! Explorer's, it names this one. Everything is passed on to Explorer's, so
//! that its taskbar is complete at any moment. Once ours is gone, apps find
//! Explorer's again by themselves.
//!
//! An app that found Explorer's before ours was there keeps to it until it
//! starts again.
//!
//! Development: `TASKBAR_BUTTONS` names a file that gets a line for whatever apps
//! send here, but not the words on it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::UI::Controls::{
  ILD_NORMAL, ImageList_Destroy, ImageList_GetIcon, ImageList_GetImageCount, ImageList_Read,
};
use windows::Win32::UI::Shell::{
  SHAllocShared, SHCreateMemStream, SHFreeShared, SHLockShared, SHUnlockShared, THBN_CLICKED,
};
use windows::Win32::UI::WindowsAndMessaging::{
  AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW,
  DestroyIcon, DestroyWindow, EnumWindows, GetPropW, HMENU, HWND_MESSAGE, IsWindow,
  IsWindowVisible, KillTimer, MSGFLT_ALLOW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
  RemovePropW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, SetTimer, WINDOW_EX_STYLE,
  WM_COMMAND, WM_USER, WNDCLASSW, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use super::aside;
use crate::buttons::{Shelf, read};
use crate::sys::Event;
use crate::told::Tales;

/// By this name a taskbar tells where its part for the apps is.
const NAME: PCWSTR = w!("TaskbandHWND");

/// What is sent there. None of it is documented. First how far a window is
/// with something, how it stands with that, and the picture on its icon: they
/// come as plain numbers.
const VALUE: u32 = WM_USER + 64;
const STAND: u32 = WM_USER + 65;
const BADGE: u32 = WM_USER + 79;
const ADD: u32 = WM_USER + 76;
const UPDATE: u32 = WM_USER + 77;
const IMAGES: u32 = WM_USER + 78;
/// The words and the part of a window for its preview, and the words for the
/// sign on its button.
const OTHERS: [u32; 3] = [WM_USER + 80, WM_USER + 81, WM_USER + 85];
/// More is nothing an app would send.
const MOST: usize = 1 << 20;
const EXPLORER: u32 = 1000;
/// A new window has sent its buttons by then, if it heard Explorer's word that
/// it can. Some aren't ready to listen when that comes.
const LATE: Duration = Duration::from_millis(2500);

thread_local! {
  static SHELF: RefCell<Shelf> = RefCell::default();
  static TALES: RefCell<Tales> = RefCell::default();
  /// The windows there are: those that are new, since when.
  static KNOWN: RefCell<HashMap<isize, Option<Instant>>> = RefCell::default();
}

/// Is named by our tray's window for as long as this is there.
pub struct Band {
  tray: HWND,
  window: HWND,
}

impl Band {
  /// On the tray's thread, which serves it too.
  pub fn put(tray: HWND) -> Option<Self> {
    let class = w!("Winoxide.Taskbar.Band");
    // SAFETY: a window of this thread, gone with what is returned. It hears no
    // broadcasts: Explorer's hears them itself.
    unsafe {
      let module = GetModuleHandleW(None).ok()?;
      RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: module.into(),
        lpszClassName: class,
        ..WNDCLASSW::default()
      });
      let window = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!(""),
        WS_POPUP,
        0,
        0,
        0,
        0,
        Some(HWND_MESSAGE),
        None::<HMENU>,
        Some(module.into()),
        None,
      )
      .ok()?;
      let band = Self { tray, window };
      // Apps with fewer rights than ours have buttons too.
      for msg in WM_USER..WM_USER + 0x100 {
        let _ = ChangeWindowMessageFilterEx(window, msg, MSGFLT_ALLOW, None);
      }
      SetPropW(tray, NAME, Some(HANDLE(window.0))).ok()?;
      Some(band)
    }
  }

  /// Tells the apps that there is a taskbar, as Explorer does for each button
  /// it makes: they send theirs again.
  pub fn ask() {
    let all = windows();
    for h in &all {
      made(*h);
    }
    KNOWN.set(all.into_iter().map(|h| (h, None)).collect());
  }

  /// Forgets windows that are gone, and has a look at new ones after a while.
  pub fn prune() {
    let all = windows();
    let new = KNOWN.with_borrow_mut(|known| {
      known.retain(|h, _| all.contains(h));
      let before = known.len();
      for h in all {
        known.entry(h).or_insert_with(|| Some(Instant::now()));
      }
      known.len() > before
    });
    if new {
      wait();
    }
    // SAFETY: a plain query.
    let there = |w: isize| unsafe { IsWindow(Some(super::hwnd(w))) }.as_bool();
    if SHELF.with_borrow_mut(|s| s.keep(there)) {
      tell();
    }
    if TALES.with_borrow_mut(|t| t.keep(there)) {
      say();
    }
  }
}

/// Those that are seen, whether or not they are on the bar.
fn windows() -> Vec<isize> {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Vec` below, alive for the whole enumeration.
    unsafe {
      if IsWindowVisible(h).as_bool() {
        (*(data.0 as *mut Vec<isize>)).push(h.0 as isize);
      }
    }
    BOOL(1)
  }
  let mut all: Vec<isize> = Vec::new();
  // SAFETY: the call above, for each window there is.
  unsafe {
    let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
  }
  all
}

/// Says to a window that it has a button now.
fn made(window: isize) {
  // SAFETY: only leaves a message, which programs that don't know it ignore.
  unsafe {
    let made = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
    let _ = PostMessageW(Some(super::hwnd(window)), made, WPARAM(0), LPARAM(0));
  }
}

fn wait() {
  // SAFETY: a timer of this thread, gone with its first call.
  unsafe { SetTimer(None, 0, LATE.as_millis() as u32, Some(late)) };
}

/// Windows on the bar that have sent nothing by now are told once more.
unsafe extern "system" fn late(_: HWND, _: u32, timer: usize, _: u32) {
  // SAFETY: the timer that called.
  unsafe {
    let _ = KillTimer(None, timer);
  }
  let due = KNOWN.with_borrow_mut(|known| {
    let old = known.iter_mut().filter(|(_, since)| {
      // A timer comes up to 16 ms early or late.
      since.is_some_and(|s| s.elapsed() + Duration::from_millis(50) >= LATE)
    });
    let old = old.map(|(h, since)| {
      *since = None;
      *h
    });
    old.collect::<Vec<_>>()
  });
  for window in due {
    let sent = SHELF.with_borrow(|s| s.has(window));
    if !sent && super::watch::belongs(super::hwnd(window)) {
      trace(|| format!("{window:x} sent nothing yet: asked once more"));
      made(window);
    }
  }
}

fn trace(what: impl FnOnce() -> String) {
  let Some(file) = std::env::var_os("TASKBAR_BUTTONS") else {
    return;
  };
  let mut options = std::fs::OpenOptions::new();
  if let Ok(mut file) = options.append(true).create(true).open(file) {
    let _ = writeln!(file, "{}", what());
  }
}

impl Drop for Band {
  fn drop(&mut self) {
    // SAFETY: our own windows, on their thread.
    unsafe {
      let _ = RemovePropW(self.tray, NAME);
      let _ = DestroyWindow(self.window);
    }
    SHELF.take();
    TALES.take();
    KNOWN.take();
  }
}

fn tell() {
  super::tray::say(Event::Buttons(SHELF.with_borrow(Shelf::all)));
}

fn say() {
  super::tray::say(Event::Told(TALES.with_borrow(Tales::clone)));
}

/// True if it was one of these.
fn told(msg: u32, window: isize, what: isize) -> bool {
  let new = TALES.with_borrow_mut(|t| match msg {
    VALUE => Some(t.value(window, what as usize)),
    STAND => Some(t.stand(window, what as usize)),
    // Only lent for as long as the app waits, like the buttons' pictures.
    BADGE => {
      let picture = (what != 0).then(|| icons::of_handle(what)).flatten();
      Some(t.badge(window, picture))
    }
    _ => None,
  });
  if new == Some(true) {
    trace(|| format!("{window:x} told {}: {what:x}", msg - WM_USER));
    say();
  }
  new.is_some()
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if !(WM_USER..0xC000).contains(&msg) {
    // SAFETY: the default for our own window.
    return unsafe { DefWindowProcW(h, msg, wp, lp) };
  }
  if told(msg, wp.0 as isize, lp.0) {
    return LRESULT(pass_on(msg, wp, lp).unwrap_or_default());
  }
  let ours = matches!(msg, ADD | UPDATE | IMAGES);
  if lp.0 == 0 || !(ours || OTHERS.contains(&msg)) {
    return LRESULT(pass_on(msg, wp, lp).unwrap_or_default());
  }
  let Some(bytes) = shared(lp) else {
    return LRESULT(0);
  };
  let window = wp.0 as isize;
  trace(|| {
    let program = super::watch::program(super::watch::process_of(super::hwnd(window)));
    let file = program.rsplit('\\').next().unwrap_or_default();
    let on_bar = super::watch::belongs(super::hwnd(window));
    let what = msg - WM_USER;
    let sent = matches!(msg, ADD | UPDATE).then(|| read(&bytes));
    format!("{window:x} of {file}, on the bar: {on_bar}, message {what}: {sent:?}")
  });
  match msg {
    ADD | UPDATE => {
      if let Some(sent) = read(&bytes) {
        // Pictures are only lent for as long as the app waits.
        let icon = |icon: u32| icons::of_handle(icon as i32 as isize);
        SHELF.with_borrow_mut(|s| s.put(window, sent, msg == ADD, icon));
        tell();
      }
    }
    IMAGES => {
      SHELF.with_borrow_mut(|s| s.images(window, pictures(&bytes)));
      tell();
    }
    _ => {}
  }
  let answer = pass_on_shared(msg, wp, &bytes);
  // Explorer may have had them already. Ours are there either way.
  LRESULT(if ours { 0 } else { answer })
}

/// What an app shares with us for the time of its call. Windows tells how much
/// of it can be read: the app isn't believed.
fn shared(lp: LPARAM) -> Option<Vec<u8>> {
  // SAFETY: no more is read than is mapped, and that stays until it is
  // unlocked.
  unsafe {
    let at = SHLockShared(HANDLE(lp.0 as *mut _), std::process::id());
    if at.is_null() {
      return None;
    }
    let mut area = MEMORY_BASIC_INFORMATION::default();
    let known = VirtualQuery(Some(at), &raw mut area, size_of_val(&area));
    let before = at as usize - area.BaseAddress as usize;
    let len = area.RegionSize.saturating_sub(before);
    let bytes = (known != 0 && len <= MOST)
      .then(|| std::slice::from_raw_parts(at.cast::<u8>().cast_const(), len).to_vec());
    let _ = SHUnlockShared(at);
    bytes
  }
}

/// How many bytes there are, then a list of pictures as Windows writes it.
fn pictures(bytes: &[u8]) -> Vec<Option<icons::Icon>> {
  let Some((len, rest)) = bytes.split_first_chunk::<4>() else {
    return Vec::new();
  };
  let Some(list) = rest.get(..u32::from_le_bytes(*len) as usize) else {
    return Vec::new();
  };
  // SAFETY: the stream has a copy; the list and its icons are destroyed here.
  unsafe {
    let Some(stream) = SHCreateMemStream(Some(list)) else {
      return Vec::new();
    };
    let list = ImageList_Read(&stream);
    if list.is_invalid() {
      return Vec::new();
    }
    let count = ImageList_GetImageCount(list).clamp(0, 64);
    let each = (0..count).map(|i| {
      let icon = ImageList_GetIcon(list, i, ILD_NORMAL);
      let picture = icons::of_handle(icon.0 as isize);
      let _ = DestroyIcon(icon);
      picture
    });
    let all = each.collect();
    let _ = ImageList_Destroy(Some(list));
    all
  }
}

/// Explorer's own.
fn real() -> Option<HWND> {
  // SAFETY: asks a window for what it carries.
  let band = unsafe { GetPropW(aside::main_bar()?, NAME) };
  (!band.is_invalid()).then_some(HWND(band.0))
}

fn pass_on(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
  let mut answer = 0usize;
  // SAFETY: only numbers; we wait for a moment.
  unsafe {
    let flags = SMTO_ABORTIFHUNG;
    SendMessageTimeoutW(real()?, msg, wp, lp, flags, EXPLORER, Some(&raw mut answer));
  }
  Some(answer as isize)
}

/// What was shared with us is shared with Explorer in turn.
fn pass_on_shared(msg: u32, wp: WPARAM, bytes: &[u8]) -> isize {
  let Some(process) = real().map(super::watch::process_of) else {
    return 0;
  };
  // SAFETY: Windows copies the bytes; it is freed after the answer.
  unsafe {
    let data = Some(bytes.as_ptr().cast());
    let lent = SHAllocShared(data, bytes.len() as u32, process);
    if lent.is_invalid() {
      return 0;
    }
    let answer = pass_on(msg, wp, LPARAM(lent.0 as isize));
    let _ = SHFreeShared(lent, process);
    answer.unwrap_or_default()
  }
}

/// Tells an app that a button of one of its windows was pressed.
///
/// # Errors
/// In words for the user, if Windows doesn't let us.
pub fn press_button(window: isize, id: u32) -> Result<(), String> {
  let h = super::hwnd(window);
  let what = WPARAM((THBN_CLICKED << 16 | id & 0xFFFF) as usize);
  // SAFETY: only leaves a message; a window that is gone is an error.
  let said = unsafe {
    // It may open something, which has to come in front.
    let _ = AllowSetForegroundWindow(super::watch::process_of(h));
    PostMessageW(Some(h), WM_COMMAND, what, LPARAM(0))
  };
  match said {
    Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
      Err("It runs as administrator. Use its button in Windows' own taskbar.".into())
    }
    _ => Ok(()),
  }
}
