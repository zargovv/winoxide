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

use std::cell::RefCell;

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
  IsWindowVisible, MSGFLT_ALLOW, PostMessageW, RegisterClassW, RegisterWindowMessageW, RemovePropW,
  SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetPropW, WINDOW_EX_STYLE, WM_COMMAND, WM_USER, WNDCLASSW,
  WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use super::aside;
use crate::buttons::{Shelf, read};

/// By this name a taskbar tells where its part for the apps is.
const NAME: PCWSTR = w!("TaskbandHWND");

/// What is sent there. None of it is documented.
const ADD: u32 = WM_USER + 76;
const UPDATE: u32 = WM_USER + 77;
const IMAGES: u32 = WM_USER + 78;
/// The words and the part of a window for its preview, and the words for the
/// sign on its button.
const OTHERS: [u32; 3] = [WM_USER + 80, WM_USER + 81, WM_USER + 85];
/// More is nothing an app would send.
const MOST: usize = 1 << 20;
const EXPLORER: u32 = 1000;

thread_local! {
  static SHELF: RefCell<Shelf> = RefCell::default();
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
    unsafe extern "system" fn each(h: HWND, msg: LPARAM) -> BOOL {
      // SAFETY: only leaves a message, which programs that don't know it
      // ignore.
      unsafe {
        if IsWindowVisible(h).as_bool() {
          let _ = PostMessageW(Some(h), msg.0 as u32, WPARAM(0), LPARAM(0));
        }
      }
      BOOL(1)
    }
    // SAFETY: the call above, for each window there is.
    unsafe {
      let made = RegisterWindowMessageW(w!("TaskbarButtonCreated"));
      let _ = EnumWindows(Some(each), LPARAM(made as isize));
    }
  }

  /// Forgets windows that are gone.
  pub fn prune() {
    // SAFETY: a plain query.
    let there = |w: isize| unsafe { IsWindow(Some(super::hwnd(w))) }.as_bool();
    if SHELF.with_borrow_mut(|s| s.keep(there)) {
      tell();
    }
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
  }
}

fn tell() {
  super::tray::say_buttons(SHELF.with_borrow(Shelf::all));
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if !(WM_USER..0xC000).contains(&msg) {
    // SAFETY: the default for our own window.
    return unsafe { DefWindowProcW(h, msg, wp, lp) };
  }
  let ours = matches!(msg, ADD | UPDATE | IMAGES);
  if lp.0 == 0 || !(ours || OTHERS.contains(&msg)) {
    return LRESULT(pass_on(msg, wp, lp).unwrap_or_default());
  }
  let Some(bytes) = shared(lp) else {
    return LRESULT(0);
  };
  let window = wp.0 as isize;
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
