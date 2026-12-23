//! Windows: GDI capture per monitor, and gpui windows made into overlays.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use shutter_core::pixels::OwnedPlane;
use shutter_core::{Pt, Rect};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
  DWMWA_BORDER_COLOR, DWMWA_CLOAK, DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED,
  DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmFlush, DwmGetWindowAttribute,
  DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
  BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
  DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetMonitorInfoW, HBITMAP,
  HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
  EnumWindows, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetWindow,
  GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_TOPMOST, IsWindow,
  IsWindowVisible, LWA_ALPHA, MONITORINFOF_PRIMARY, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
  SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursorPos, SetForegroundWindow,
  SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
  ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
  WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::BOOL;

use crate::Monitor;

#[must_use]
pub fn rect_of(r: RECT) -> Rect {
  Rect::new(
    r.left as f32,
    r.top as f32,
    (r.right - r.left) as f32,
    (r.bottom - r.top) as f32,
  )
}

/// Every monitor, in the order gpui numbers them.
#[must_use]
pub fn monitors() -> Vec<Monitor> {
  unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
    list.push(m);
    BOOL(1)
  }
  let mut handles: Vec<HMONITOR> = Vec::new();
  unsafe {
    let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut handles as isize));
  }
  handles
    .into_iter()
    .enumerate()
    .filter_map(|(index, h)| {
      let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
      };
      unsafe { GetMonitorInfoW(h, &raw mut info) }
        .as_bool()
        .then_some(())?;
      let (mut dx, mut dy) = (96u32, 96u32);
      unsafe {
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &raw mut dx, &raw mut dy);
      }
      Some(Monitor {
        index,
        rect: rect_of(info.rcMonitor),
        work: rect_of(info.rcWork),
        scale: dx as f32 / 96.0,
        primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
      })
    })
    .collect()
}

/// A 32-bit top-down DIB section selected into a memory DC.
pub struct Dib {
  pub dc: HDC,
  bmp: HBITMAP,
  bits: *mut u8,
  w: i32,
  h: i32,
}

impl Dib {
  #[must_use]
  pub fn new(w: i32, h: i32) -> Option<Dib> {
    unsafe {
      let screen = GetDC(None);
      let dc = CreateCompatibleDC(Some(screen));
      ReleaseDC(None, screen);
      let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
          biSize: size_of::<BITMAPINFOHEADER>() as u32,
          biWidth: w,
          biHeight: -h,
          biPlanes: 1,
          biBitCount: 32,
          biCompression: BI_RGB.0,
          ..Default::default()
        },
        ..Default::default()
      };
      let mut bits: *mut c_void = std::ptr::null_mut();
      let bmp = CreateDIBSection(
        Some(dc),
        &raw const info,
        DIB_RGB_COLORS,
        &raw mut bits,
        None,
        0,
      )
      .ok()?;
      SelectObject(dc, bmp.into());
      Some(Dib {
        dc,
        bmp,
        bits: bits.cast(),
        w,
        h,
      })
    }
  }

  #[must_use]
  pub fn bytes(&self) -> &[u8] {
    unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
  }

  pub fn bytes_mut(&mut self) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize) }
  }
}

impl Drop for Dib {
  fn drop(&mut self) {
    unsafe {
      // It is selected there, and isn't deleted before that is gone.
      let _ = DeleteDC(self.dc);
      let _ = DeleteObject(self.bmp.into());
    }
  }
}

/// Our own windows, off the screen until this is dropped.
pub struct Unseen(Vec<HWND>);

/// Take Winoxide's menus and overlays off the screen for a
/// capture: a menu folding away or an overlay still lifting must not be in the
/// picture. The apps' windows stay: they are what one takes pictures of. Drop
/// it once the capture is taken.
///
/// They are cloaked (not composed, otherwise untouched: focus and gpui's idea
/// of them stay). Not `WDA_EXCLUDEFROMCAPTURE`: recorders that look for
/// protected windows, such as NVIDIA Instant Replay, turn themselves off
/// when a window has it.
#[must_use]
pub fn unseen() -> Unseen {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
    list.push(h);
    BOOL(1)
  }
  let mut ours: Vec<HWND> = Vec::new();
  unsafe {
    let _ = EnumWindows(Some(each), LPARAM(&raw mut ours as isize));
  }
  ours.retain(|&h| {
    surface_of_ours(h) && !stays(h) && unsafe { IsWindowVisible(h) }.as_bool() && !cloaked(h)
  });
  for &h in &ours {
    cloak(h, true);
  }
  if !ours.is_empty() {
    // The first may finish a frame begun before the cloaking.
    for _ in 0..2 {
      let _ = unsafe { DwmFlush() };
    }
  }
  crate::trace(|| format!("unseen: {} windows", ours.len()));
  Unseen(ours)
}

impl Drop for Unseen {
  fn drop(&mut self) {
    for &h in &self.0 {
      cloak(h, false);
    }
  }
}

/// Whether a window is a menu or an overlay of this process, and not one of
/// the apps'.
#[must_use]
pub fn surface_of_ours(h: HWND) -> bool {
  let mut process = 0u32;
  unsafe { GetWindowThreadProcessId(h, Some(&raw mut process)) };
  let style = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32;
  process == unsafe { GetCurrentProcessId() } && style & WS_EX_TOOLWINDOW.0 != 0
}

/// Whether it belongs to the screen, or to a window that does: the taskbar, and
/// its live previews.
fn stays(h: HWND) -> bool {
  let owner = unsafe { GetWindow(h, GW_OWNER) }.unwrap_or_default();
  [h, owner]
    .iter()
    .any(|h| plugin::PartOfScreen::has(h.0 as isize))
}

fn cloak(h: HWND, on: bool) {
  let on = BOOL::from(on);
  unsafe {
    let _ = DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast(), 4);
  }
}

/// The frozen screen: one plane per monitor (no cursor: GDI leaves it out).
#[must_use]
pub fn capture(monitors: &[Monitor]) -> Vec<OwnedPlane> {
  let screen = unsafe { GetDC(None) };
  let planes = monitors
    .iter()
    .filter_map(|m| {
      let (w, h) = (m.rect.w as i32, m.rect.h as i32);
      let mut dib = Dib::new(w, h)?;
      unsafe {
        BitBlt(
          dib.dc,
          0,
          0,
          w,
          h,
          Some(screen),
          m.rect.x as i32,
          m.rect.y as i32,
          SRCCOPY,
        )
      }
      .ok()?;
      // GDI leaves alpha undefined.
      for px in dib.bytes_mut().as_chunks_mut::<4>().0 {
        px[3] = 255;
      }
      Some(OwnedPlane {
        rect: m.rect,
        width: w as u32,
        height: h as u32,
        bgra: dib.bytes().to_vec(),
      })
    })
    .collect();
  unsafe { ReleaseDC(None, screen) };
  planes
}

/// The pointer's position in capture space.
#[must_use]
pub fn cursor_pos() -> Pt {
  let mut p = POINT::default();
  unsafe {
    let _ = GetCursorPos(&raw mut p);
  }
  Pt::new(p.x as f32, p.y as f32)
}

#[must_use]
pub fn cloaked(h: HWND) -> bool {
  let mut c: u32 = 0;
  unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut c).cast(), 4) }.is_ok() && c != 0
}

/// The `HWND` of a gpui window.
fn hwnd_of(window: &gpui::Window) -> Option<HWND> {
  match HasWindowHandle::window_handle(window).ok()?.as_raw() {
    RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut c_void)),
    _ => None,
  }
}

/// A window's native handle, to place it later (see [`place_overlay`]).
#[must_use]
pub fn window_id(window: &gpui::Window) -> Option<isize> {
  hwnd_of(window).map(|h| h.0 as isize)
}

/// Make a gpui window an overlay: borderless, topmost, square corners, no
/// show/hide animation, covering `rect` exactly (physical pixels).
///
/// Call it outside any gpui update (from a spawned task): gpui learns of
/// the new size from a callback that can't run while the app is being
/// updated, and would keep laying the window out at its old size.
pub fn place_overlay(id: isize, rect: Rect) {
  let h = HWND(id as *mut c_void);
  unsafe {
    SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP.0 | WS_VISIBLE.0) as isize);
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    SetWindowLongPtrW(
      h,
      GWL_EXSTYLE,
      // Taking input again (see `let_through`).
      ((ex | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0) & !(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0))
        as isize,
    );
    let now = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    crate::trace(|| format!("place_overlay {id:#x}: ex {ex:#x} -> {now:#x}"));
    let corner = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(
      h,
      DWMWA_WINDOW_CORNER_PREFERENCE,
      (&raw const corner).cast(),
      4,
    );
    let none: u32 = 0xFFFF_FFFE;
    let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
    let off = BOOL(1);
    let _ = DwmSetWindowAttribute(
      h,
      DWMWA_TRANSITIONS_FORCEDISABLED,
      (&raw const off).cast(),
      4,
    );
    // Moving onto a monitor with another DPI makes gpui resize the window to
    // the size Windows suggests (scaled by the DPI ratio), which on mixed
    // setups leaves part of a screen uncovered. Place it again until it
    // stays where it was put (the second move is within the monitor).
    let want = RECT {
      left: rect.x as i32,
      top: rect.y as i32,
      right: (rect.x + rect.w) as i32,
      bottom: (rect.y + rect.h) as i32,
    };
    for _ in 0..3 {
      let _ = SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        want.left,
        want.top,
        want.right - want.left,
        want.bottom - want.top,
        SWP_FRAMECHANGED | SWP_SHOWWINDOW | SWP_NOACTIVATE,
      );
      let mut got = RECT::default();
      if GetWindowRect(h, &raw mut got).is_err() || got == want {
        break;
      }
      crate::trace(|| format!("placed at {got:?}, wanted {want:?}: again"));
    }
  }
}

/// Bring a window to the front and give it the keyboard, even though the
/// key that asked for it went to another app.
pub fn focus(window: &gpui::Window) {
  unsafe {
    let fg = GetForegroundWindow();
    // Remembered, to hand the keyboard back the moment a capture ends.
    if !fg.is_invalid() && !surface_of_ours(fg) {
      BEFORE.store(fg.0 as isize, Ordering::Relaxed);
    }
  }
  lithe::platform::desktop::activate(window);
}

/// The window that had the keyboard before a capture took it.
static BEFORE: AtomicIsize = AtomicIsize::new(0);

/// A leaving overlay: still drawn on top (its closing motion plays out), but
/// every click, wheel and hover goes through it to what is underneath (a
/// layered, transparent window is skipped by hit testing), and the keyboard
/// goes back to the window that had it. Call outside any gpui update: the
/// focus change sends this window messages.
pub fn let_through(ids: &[isize]) {
  unsafe {
    for &id in ids {
      let h = HWND(id as *mut c_void);
      let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
      SetWindowLongPtrW(
        h,
        GWL_EXSTYLE,
        (ex | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize,
      );
      // A layered window is drawn only once it has its attributes.
      let ok = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
      let now = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
      crate::trace(|| format!("let_through {id:#x}: ex {ex:#x} -> {now:#x}, attrs {ok:?}"));
    }
    let before = HWND(BEFORE.load(Ordering::Relaxed) as *mut c_void);
    if !before.is_invalid() && IsWindow(Some(before)).as_bool() && IsWindowVisible(before).as_bool()
    {
      let _ = SetForegroundWindow(before);
    }
  }
}

/// Lays a small window over everything at `rect`. The keyboard stays with the
/// program that has it, then and when it is clicked; `through`: the pointer
/// goes through it too. Call it as [`place_overlay`].
pub fn float(id: isize, rect: Rect, through: bool) {
  place_overlay(id, rect);
  let h = HWND(id as *mut c_void);
  // SAFETY: styles of our own window.
  unsafe {
    let mut ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 | WS_EX_NOACTIVATE.0;
    if through {
      ex |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    }
    SetWindowLongPtrW(h, GWL_EXSTYLE, ex as isize);
    if through {
      // A layered window is drawn only once it has its attributes.
      let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
    }
  }
}

/// Moves a window laid over everything. Call it as [`place_overlay`].
pub fn shift(id: isize, to: Pt) {
  let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
  // SAFETY: moves our own window.
  unsafe {
    let h = HWND(id as *mut c_void);
    let _ = SetWindowPos(h, None, to.x as i32, to.y as i32, 0, 0, how);
  }
}

/// Leaves a window of ours out of pictures and films of the screen, or not
/// any more. Windows before 2004 can't, and it is in them.
pub fn keep_out(id: isize, out: bool) {
  let how = if out {
    WDA_EXCLUDEFROMCAPTURE
  } else {
    WDA_NONE
  };
  // SAFETY: a setting of our own window.
  let done = unsafe { SetWindowDisplayAffinity(HWND(id as *mut c_void), how) };
  crate::trace(|| format!("keep_out {id:#x} {out}: {done:?}"));
}

pub fn hide(window: &gpui::Window) {
  if let Some(h) = hwnd_of(window) {
    unsafe {
      let _ = ShowWindow(h, SW_HIDE);
    }
  }
}

/// Moves the pointer, as the user asked for with the keys.
pub fn put_cursor(to: Pt) {
  // SAFETY: takes numbers. Refused, it stays.
  unsafe {
    let _ = SetCursorPos(to.x as i32, to.y as i32);
  }
}
