//! Windows: GDI capture per monitor, `EnumWindows` + UI Automation for what
//! can be taken, a low-level keyboard hook for Print Screen,
//! `CF_DIBV5` + PNG on the clipboard.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU16, AtomicU32, Ordering};

use image::RgbaImage;
use shutter_core::roll::Stamp;
use shutter_core::targets::{Scene, Win};
use shutter_core::{Pt, Rect};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP};
use windows::Win32::System::Com::{
  CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::DataExchange::{
  CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
  GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Accessibility::{
  CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_BoundingRectanglePropertyId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
  SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
  FOLDERID_Pictures, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CURSOR_SHOWING, CURSORINFO, CallNextHookEx, CreateWindowExW, DI_NORMAL, DefWindowProcW,
  DestroyWindow, DispatchMessageW, DrawIconEx, EnumChildWindows, EnumWindows, FindWindowW,
  GWL_EXSTYLE, GetClassNameW, GetCursorInfo, GetIconInfo, GetMessageW, GetWindowLongPtrW,
  GetWindowRect, HHOOK, HICON, ICONINFO, InternalGetWindowText, IsIconic, IsWindowVisible,
  KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
  RegisterClassW, SW_SHOWNORMAL, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
  WH_KEYBOARD_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP, WNDCLASSW,
  WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::BOOL;
use windows::core::{PCWSTR, PWSTR, w};

use screen::{Dib, cloaked, rect_of, surface_of_ours};
pub use screen::{capture, monitors, unseen};

use super::{CursorShot, Event, Hotkey, Monitor, emit};

// ---------------------------------------------------------------------------
// Monitors and capture

/// The cursor's picture and place, if it is showing.
#[must_use]
pub fn cursor() -> Option<CursorShot> {
  unsafe {
    let mut ci = CURSORINFO {
      cbSize: size_of::<CURSORINFO>() as u32,
      ..Default::default()
    };
    GetCursorInfo(&raw mut ci).ok()?;
    if ci.flags.0 & CURSOR_SHOWING.0 == 0 || ci.hCursor.is_invalid() {
      return None;
    }
    let icon = HICON(ci.hCursor.0);
    let mut ii = ICONINFO::default();
    GetIconInfo(icon, &raw mut ii).ok()?;
    let size = bitmap_size(if ii.hbmColor.is_invalid() {
      ii.hbmMask
    } else {
      ii.hbmColor
    });
    let _ = DeleteObject(ii.hbmMask.into());
    if !ii.hbmColor.is_invalid() {
      let _ = DeleteObject(ii.hbmColor.into());
    }
    let (w, mut h) = size?;
    if ii.hbmColor.is_invalid() {
      // A monochrome cursor's mask holds AND over XOR: twice as tall.
      h /= 2;
    }
    // Draw on black and on white: alpha is what differs.
    let draw = |bg: u8| -> Option<Vec<u8>> {
      let mut dib = Dib::new(w, h)?;
      dib.bytes_mut().fill(bg);
      DrawIconEx(dib.dc, 0, 0, icon, w, h, 0, None, DI_NORMAL).ok()?;
      Some(dib.bytes().to_vec())
    };
    let (black, white) = (draw(0)?, draw(255)?);
    let mut img = RgbaImage::new(w as u32, h as u32);
    for ((px, b), wh) in img
      .pixels_mut()
      .zip(black.as_chunks::<4>().0)
      .zip(white.as_chunks::<4>().0)
    {
      let a = 255 - (i32::from(wh[1]) - i32::from(b[1])).clamp(0, 255);
      let un = |c: u8| {
        if a == 0 {
          0
        } else {
          ((i32::from(c) * 255) / a).clamp(0, 255) as u8
        }
      };
      px.0 = [un(b[2]), un(b[1]), un(b[0]), a as u8];
    }
    Some(CursorShot {
      image: img,
      hot: Pt::new(ii.xHotspot as f32, ii.yHotspot as f32),
      at: Pt::new(ci.ptScreenPos.x as f32, ci.ptScreenPos.y as f32),
    })
  }
}

fn bitmap_size(b: HBITMAP) -> Option<(i32, i32)> {
  use windows::Win32::Graphics::Gdi::{BITMAP, GetObjectW};
  let mut bm = BITMAP::default();
  let n = unsafe {
    GetObjectW(
      b.into(),
      size_of::<BITMAP>() as i32,
      Some((&raw mut bm).cast()),
    )
  };
  (n > 0).then_some((bm.bmWidth, bm.bmHeight))
}

// ---------------------------------------------------------------------------
// Windows and their parts

fn dwm_rect(h: HWND) -> Option<RECT> {
  let mut r = RECT::default();
  unsafe {
    DwmGetWindowAttribute(
      h,
      DWMWA_EXTENDED_FRAME_BOUNDS,
      (&raw mut r).cast(),
      size_of::<RECT>() as u32,
    )
    .ok()?;
  }
  Some(r)
}

fn class_of(h: HWND) -> String {
  let mut buf = [0u16; 128];
  let n = unsafe { GetClassNameW(h, &mut buf) };
  String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn title_of(h: HWND) -> String {
  let mut buf = [0u16; 256];
  // Never asks the window: one of our own apps may be stuck, and
  // `GetWindowTextW` would wait for it.
  let n = unsafe { InternalGetWindowText(h, &mut buf) };
  String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Everything takeable now: screens and visible windows, front to back, with
/// their child windows. UI Automation parts come later (`find_elements`).
#[must_use]
pub fn scene(monitors: &[Monitor]) -> Scene {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    list.push(h);
    BOOL(1)
  }
  let mut handles: Vec<HWND> = Vec::new();
  unsafe {
    let _ = EnumWindows(Some(each), LPARAM(&raw mut handles as isize));
  }
  let windows = handles
    .into_iter()
    .filter(|&h| unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() } && !cloaked(h))
    .filter(|&h| {
      let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
      !surface_of_ours(h) && ex & WS_EX_TRANSPARENT.0 == 0
    })
    .filter(|&h| !matches!(class_of(h).as_str(), "Progman" | "WorkerW"))
    .filter_map(|h| {
      let rect = rect_of(dwm_rect(h)?);
      if rect.w < 8.0 || rect.h < 8.0 {
        return None;
      }
      let title = match class_of(h).as_str() {
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => crate::i18n::tr().taskbar.to_string(),
        _ => title_of(h),
      };
      let elements = children(h)
        .into_iter()
        .filter_map(|r| r.intersect(&rect))
        .collect();
      Some(Win {
        id: h.0 as u64,
        rect,
        title,
        elements,
      })
    })
    .collect();
  Scene {
    screens: monitors.iter().map(|m| m.rect).collect(),
    windows,
  }
}

fn children(parent: HWND) -> Vec<Rect> {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
    if unsafe { IsWindowVisible(h).as_bool() } {
      let mut r = RECT::default();
      if unsafe { GetWindowRect(h, &raw mut r) }.is_ok() {
        list.push(rect_of(r));
      }
    }
    BOOL(i32::from(list.len() < 400))
  }
  let mut list: Vec<Rect> = Vec::new();
  unsafe {
    let _ = EnumChildWindows(Some(parent), Some(each), LPARAM(&raw mut list as isize));
  }
  list
}

thread_local! {
  static UIA: Option<IUIAutomation> = unsafe {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
  };
}

/// The parts of window `id` that UI Automation knows (buttons, panes,
/// fields). Slow for large apps: call it off the UI thread.
#[must_use]
pub fn find_elements(id: u64) -> Vec<Rect> {
  UIA.with(|uia| {
    let Some(uia) = uia else { return Vec::new() };
    unsafe {
      let Ok(root) = uia.ElementFromHandle(HWND(id as *mut c_void)) else {
        return Vec::new();
      };
      let Ok(cache) = uia.CreateCacheRequest() else {
        return Vec::new();
      };
      if cache.AddProperty(UIA_BoundingRectanglePropertyId).is_err() {
        return Vec::new();
      }
      let Ok(cond) = uia.ControlViewCondition() else {
        return Vec::new();
      };
      let Ok(all) = root.FindAllBuildCache(TreeScope_Descendants, &cond, &cache) else {
        return Vec::new();
      };
      let n = all.Length().unwrap_or(0).min(4000);
      (0..n)
        .filter_map(|i| all.GetElement(i).ok())
        .filter_map(|e| e.CachedBoundingRectangle().ok())
        .map(rect_of)
        .filter(|r| r.w >= 8.0 && r.h >= 8.0)
        .collect()
    }
  })
}

// ---------------------------------------------------------------------------
// Shortcuts from anywhere

/// The shortcuts the hook takes: key, modifiers, what it does.
static SHORTCUTS: Mutex<Vec<(u16, gpui::Modifiers, Hotkey)>> = Mutex::new(Vec::new());
/// A shortcut field listens: keys go to it, not to the shortcuts.
static RECORDING: AtomicBool = AtomicBool::new(false);
/// The key whose press the hook took: its repeats and release are taken too.
static TAKEN: AtomicU16 = AtomicU16::new(0);

/// Keys the window never gets (Windows sends no key-down for Print Screen):
/// a listening shortcut field hears them from the hook.
fn unseen_key(vk: u16) -> Option<&'static str> {
  match vk {
    0x2C => Some("printscreen"),
    0x13 => Some("pause"),
    0x91 => Some("scrolllock"),
    _ => None,
  }
}

/// Take these shortcuts from now on (the first chord of each; a shortcut
/// from anywhere is one chord).
pub fn set_shortcuts(list: &[(Hotkey, lithe::Shortcut)]) {
  let taken = list
    .iter()
    .filter_map(|(kind, s)| {
      let chord = s.chords.first()?;
      let mods = gpui::Modifiers {
        function: false,
        ..chord.mods
      };
      Some((keys::code(&chord.key)?, mods, *kind))
    })
    .collect();
  if let Ok(mut s) = SHORTCUTS.lock() {
    *s = taken;
  }
}

/// A shortcut field started (or stopped) listening.
pub fn set_recording(on: bool) {
  RECORDING.store(on, Ordering::Relaxed);
  keys::listen(on);
}

fn held(v: VIRTUAL_KEY) -> bool {
  (unsafe { GetAsyncKeyState(i32::from(v.0)) }) < 0
}

fn mods_now() -> gpui::Modifiers {
  gpui::Modifiers {
    control: held(VK_CONTROL),
    alt: held(VK_MENU),
    shift: held(VK_SHIFT),
    platform: held(VK_LWIN) || held(VK_RWIN),
    function: false,
  }
}

/// A key taken while Win is held: Windows would open Start when Win goes up
/// alone. A press of an unassigned key (0xE8) in between says it wasn't.
fn keep_start_closed() {
  let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: VIRTUAL_KEY(0xE8),
        dwFlags: flags,
        ..Default::default()
      },
    },
  };
  let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
  unsafe {
    SendInput(&inputs, size_of::<INPUT>() as i32);
  }
}

unsafe extern "system" fn keyboard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if code >= 0 {
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    let msg = wp.0 as u32;
    let vk = k.vkCode as u16;
    let ours = (k.flags.0 & LLKHF_INJECTED.0) != 0;
    if !ours && matches!(msg, WM_KEYUP | WM_SYSKEYUP) && TAKEN.load(Ordering::Relaxed) == vk {
      TAKEN.store(0, Ordering::Relaxed);
      return LRESULT(1);
    }
    if !ours && matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) {
      let mods = mods_now();
      let repeat = TAKEN.load(Ordering::Relaxed) == vk;
      if RECORDING.load(Ordering::Relaxed) {
        if let Some(key) = unseen_key(vk) {
          if !repeat {
            emit(Event::Key(gpui::Keystroke {
              modifiers: mods,
              key: key.into(),
              key_char: None,
            }));
          }
          TAKEN.store(vk, Ordering::Relaxed);
          return LRESULT(1);
        }
      } else if keys::is_listening() {
        // A field elsewhere in Winoxide.
        if let Some(key) = unseen_key(vk) {
          if !repeat {
            keys::feed(&gpui::Keystroke {
              modifiers: mods,
              key: key.into(),
              key_char: None,
            });
          }
          TAKEN.store(vk, Ordering::Relaxed);
          return LRESULT(1);
        }
      } else {
        let kind = SHORTCUTS.lock().ok().and_then(|s| {
          s.iter()
            .find(|(v, m, _)| *v == vk && *m == mods)
            .map(|(_, _, kind)| *kind)
        });
        if let Some(kind) = kind {
          if !repeat {
            // How long Windows took to hand the key to the hook (slow when
            // the hook's thread had to be paged back in).
            let late = unsafe { windows::Win32::System::SystemInformation::GetTickCount() }
              .wrapping_sub(k.time);
            super::trace(|| format!("hook: {kind:?}, {late} ms after the key went down"));
            emit(Event::Hotkey(kind));
          }
          TAKEN.store(vk, Ordering::Relaxed);
          if mods.platform {
            keep_start_closed();
          }
          return LRESULT(1);
        }
      }
    }
  }
  unsafe { CallNextHookEx(Some(HHOOK::default()), code, wp, lp) }
}

// ---------------------------------------------------------------------------
// Listening

/// The threads that listen to Windows for us. They end when it is dropped.
pub struct Ears(Vec<Ear>);

type Ear = (u32, std::thread::JoinHandle<()>);

impl Drop for Ears {
  fn drop(&mut self) {
    KEYS.store(0, Ordering::Release);
    for (id, _) in &self.0 {
      // Ends its loop; it has one, or we wouldn't know its id.
      let _ = unsafe { PostThreadMessageW(*id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
    for (_, thread) in self.0.drain(..) {
      let _ = thread.join();
    }
  }
}

/// Listens to the keyboard, and for the PC waking and monitors changing.
#[must_use]
pub fn listen() -> Ears {
  // The hook has a thread for itself: Windows waits for its answer with
  // every key that is typed anywhere.
  let keys = ear(
    "shutter-keys",
    || {
      let module = unsafe { GetModuleHandleW(None) }.ok();
      let module = module.map(|m| HINSTANCE(m.0));
      // It answers at once also when the PC is busy, or Windows goes on
      // without its answer, and in the end without the hook.
      let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
      unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0) }.ok()
    },
    |hook| {
      let _ = unsafe { UnhookWindowsHookEx(hook) };
      TAKEN.store(0, Ordering::Relaxed);
    },
  );
  let changes = ear("shutter-changes", changes_window, |window| {
    CHANGES.store(0, Ordering::Release);
    let _ = unsafe { DestroyWindow(window) };
  });
  KEYS.store(keys.as_ref().map_or(0, |(id, _)| *id), Ordering::Release);
  Ears(keys.into_iter().chain(changes).collect())
}

/// Tells a thread of [`ear`] to begin anew.
const ANEW: u32 = WM_APP + 1;
/// The thread that hears the keys, or 0.
static KEYS: AtomicU32 = AtomicU32::new(0);

/// A thread with a message loop, between a start and an end on it. None if
/// the start came to nothing.
fn ear<T>(
  name: &str,
  start: impl Fn() -> Option<T> + Send + 'static,
  end: impl Fn(T) + Send + 'static,
) -> Option<Ear> {
  let (tell, told) = std::sync::mpsc::channel();
  let thread = std::thread::Builder::new()
    .name(name.into())
    .spawn(move || {
      let Some(mut made) = start() else { return };
      let mut msg = MSG::default();
      // Has Windows make the queue, so that a message to us finds it.
      let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
      let _ = tell.send(unsafe { GetCurrentThreadId() });
      while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
        if msg.hwnd.is_invalid() && msg.message == ANEW {
          end(made);
          let Some(again) = start() else { return };
          made = again;
          continue;
        }
        unsafe {
          let _ = TranslateMessage(&raw const msg);
          DispatchMessageW(&raw const msg);
        }
      }
      end(made);
    })
    .ok()?;
  Some((told.recv().ok()?, thread))
}

unsafe extern "system" fn changes_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  match msg {
    // Woken from sleep (PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND).
    0x0218 if matches!(wp.0, 0x12 | 0x07) => {
      // Windows may have dropped the hook, and tells nobody.
      let keys = KEYS.load(Ordering::Acquire);
      let _ = unsafe { PostThreadMessageW(keys, ANEW, WPARAM(0), LPARAM(0)) };
      emit(Event::Woke);
      LRESULT(1)
    }
    // WM_DISPLAYCHANGE: monitors came, went or changed.
    0x007E => {
      emit(Event::Woke);
      unsafe { DefWindowProcW(h, msg, wp, lp) }
    }
    _ => unsafe { DefWindowProcW(h, msg, wp, lp) },
  }
}

/// The window below, while it is there: it also owns what we put on the
/// clipboard.
static CHANGES: AtomicIsize = AtomicIsize::new(0);

fn changes_hwnd() -> Option<HWND> {
  let h = CHANGES.load(Ordering::Acquire);
  (h != 0).then_some(HWND(h as *mut c_void))
}

/// A window nobody sees: Windows tells of these changes to windows only, and
/// not to message-only ones.
fn changes_window() -> Option<HWND> {
  let name = w!("Winoxide.Shutter");
  unsafe {
    let module = HINSTANCE(GetModuleHandleW(None).ok()?.0);
    let class = WNDCLASSW {
      lpfnWndProc: Some(changes_proc),
      hInstance: module,
      lpszClassName: name,
      ..Default::default()
    };
    // Refused if we were on before: then it is there.
    RegisterClassW(&raw const class);
    CreateWindowExW(
      WS_EX_TOOLWINDOW,
      name,
      name,
      WS_POPUP,
      0,
      0,
      0,
      0,
      None,
      None,
      Some(module),
      None,
    )
    .ok()
    .inspect(|h| CHANGES.store(h.0 as isize, Ordering::Release))
  }
}

/// Whether the Shutter that is a program of its own runs too. Both would
/// want the same keys.
#[must_use]
pub fn runs_elsewhere() -> bool {
  unsafe { FindWindowW(w!("Shutter.Tray.shutter"), PCWSTR::null()) }.is_ok()
}

/// The language of the user's Windows display: Russian or English.
#[must_use]
pub fn system_language() -> crate::i18n::Lang {
  // The primary language of the user's UI language (LANG_RUSSIAN is 0x19).
  let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
  if id & 0x3FF == 0x19 {
    crate::i18n::Lang::Ru
  } else {
    crate::i18n::Lang::En
  }
}

// ---------------------------------------------------------------------------
// Our windows

// ---------------------------------------------------------------------------
// Clipboard

/// Put a picture on the clipboard as `CF_DIBV5` (with alpha) and PNG.
///
/// # Errors
/// When the clipboard stays busy or memory runs out.
pub fn copy_image(img: &RgbaImage, png: &[u8]) -> Result<(), String> {
  with_clipboard(|| {
    let dib = dibv5(img);
    // SAFETY: the clipboard is ours for the time of this.
    unsafe {
      set_clip(u32::from(CF_DIBV5.0), &dib)?;
      let png_format = RegisterClipboardFormatW(w!("PNG"));
      if png_format != 0 {
        set_clip(png_format, png)?;
      }
    }
    Ok(())
  })
}

/// Put text on the clipboard.
///
/// # Errors
/// When the clipboard stays busy or memory runs out.
pub fn copy_text(text: &str) -> Result<(), String> {
  let units = text.encode_utf16().chain([0]);
  let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
  // SAFETY: the clipboard is ours for the time of this; the text ends with 0.
  with_clipboard(|| unsafe { set_clip(u32::from(CF_UNICODETEXT.0), &bytes) })
}

/// Put a file on the clipboard, to be pasted wherever files can be.
///
/// # Errors
/// When the clipboard stays busy or memory runs out.
pub fn copy_file(path: &Path) -> Result<(), String> {
  let bytes = dropped(path.as_os_str());
  // SAFETY: the clipboard is ours for the time of this; the bytes are what
  // the format says.
  with_clipboard(|| unsafe { set_clip(u32::from(CF_HDROP.0), &bytes) })
}

/// One file as a `DROPFILES`: a header of 20 bytes, then the names in UTF-16,
/// each ending with 0, and one more 0.
fn dropped(path: &std::ffi::OsStr) -> Vec<u8> {
  const HEADER: u32 = 20;
  // Where the names begin, no point, not of a window, in UTF-16.
  let header = [HEADER, 0, 0, 0, 1];
  let mut bytes: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
  let names = wide(path).into_iter().chain([0]);
  bytes.extend(names.flat_map(u16::to_le_bytes));
  bytes
}

/// Empties the clipboard, for something new.
fn with_clipboard(put: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
  let owner = changes_hwnd();
  let mut open = false;
  for _ in 0..20 {
    if unsafe { OpenClipboard(owner) }.is_ok() {
      open = true;
      break;
    }
    std::thread::sleep(std::time::Duration::from_millis(15));
  }
  if !open {
    return Err(crate::i18n::tr().clipboard_busy.into());
  }
  let result = unsafe { EmptyClipboard() }.map_err(|e| e.to_string());
  let result = result.and_then(|()| put());
  unsafe {
    let _ = CloseClipboard();
  }
  result
}

unsafe fn set_clip(format: u32, bytes: &[u8]) -> Result<(), String> {
  unsafe {
    let g: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(|e| e.to_string())?;
    let p = GlobalLock(g);
    if p.is_null() {
      return Err(crate::i18n::tr().clipboard_memory.into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len());
    let _ = GlobalUnlock(g);
    SetClipboardData(format, Some(HANDLE(g.0))).map_err(|e| e.to_string())?;
  }
  Ok(())
}

/// A `BITMAPV5HEADER` + bottom-up BGRA pixels.
#[expect(
  clippy::many_single_char_names,
  reason = "a bitmap header reads best as w, h, r, g, b"
)]
fn dibv5(img: &RgbaImage) -> Vec<u8> {
  let (w, h) = img.dimensions();
  let mut out = Vec::with_capacity(124 + (w * h * 4) as usize);
  let le32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
  le32(&mut out, 124); // bV5Size
  le32(&mut out, w); // bV5Width
  le32(&mut out, h); // bV5Height (positive: bottom-up)
  out.extend_from_slice(&1u16.to_le_bytes()); // bV5Planes
  out.extend_from_slice(&32u16.to_le_bytes()); // bV5BitCount
  le32(&mut out, 3); // BI_BITFIELDS
  le32(&mut out, w * h * 4); // bV5SizeImage
  le32(&mut out, 2835); // 72 dpi
  le32(&mut out, 2835);
  le32(&mut out, 0); // bV5ClrUsed
  le32(&mut out, 0); // bV5ClrImportant
  le32(&mut out, 0x00FF_0000); // red mask
  le32(&mut out, 0x0000_FF00); // green
  le32(&mut out, 0x0000_00FF); // blue
  le32(&mut out, 0xFF00_0000); // alpha
  le32(&mut out, 0x7352_4742); // LCS_sRGB ('sRGB')
  out.resize(124, 0); // endpoints, gamma, intent, profile: zero
  // bV5Intent = LCS_GM_IMAGES (4) at offset 108.
  out[108..112].copy_from_slice(&4u32.to_le_bytes());
  for y in (0..h).rev() {
    for x in 0..w {
      let [r, g, b, a] = img.get_pixel(x, y).0;
      out.extend_from_slice(&[b, g, r, a]);
    }
  }
  out
}

// ---------------------------------------------------------------------------
// Folders, files, time

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
  unsafe {
    let p: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const c_void));
    s.map(PathBuf::from)
  }
}

#[must_use]
pub fn pictures_dir() -> PathBuf {
  known_folder(&FOLDERID_Pictures)
    .unwrap_or_else(|| {
      std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Pictures")
    })
    .join("Shutter")
}

#[must_use]
pub fn config_dir() -> PathBuf {
  known_folder(&FOLDERID_RoamingAppData)
    .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
    .unwrap_or_else(std::env::temp_dir)
    .join("Shutter")
}

#[must_use]
pub fn now() -> Stamp {
  let t = unsafe { GetLocalTime() };
  Stamp {
    year: t.wYear,
    month: t.wMonth as u8,
    day: t.wDay as u8,
    hour: t.wHour as u8,
    minute: t.wMinute as u8,
    second: t.wSecond as u8,
  }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
  use std::os::windows::ffi::OsStrExt;
  s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Open a file with its default app.
pub fn open(path: &Path) {
  let p = wide(path.as_os_str());
  unsafe {
    ShellExecuteW(
      None,
      w!("open"),
      PCWSTR(p.as_ptr()),
      PCWSTR::null(),
      PCWSTR::null(),
      SW_SHOWNORMAL,
    );
  }
}
