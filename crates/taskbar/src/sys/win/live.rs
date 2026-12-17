//! A live picture of another program's window, drawn by Windows.
//!
//! The documented way: a window of ours is the frame, and Windows' compositor
//! draws the other one into it. We never get the picture itself.

use gpui::{Bounds, point};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
  DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
  DWM_TNP_VISIBLE, DWM_WINDOW_CORNER_PREFERENCE, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
  DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmQueryThumbnailSourceSize,
  DwmRegisterThumbnail, DwmSetWindowAttribute, DwmUnregisterThumbnail,
  DwmUpdateThumbnailProperties,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
  CreateWindowExW, DefWindowProcW, DestroyWindow, HMENU, HTTRANSPARENT, RegisterClassW,
  SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
  SetWindowPos, WM_NCHITTEST, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
  WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::w;

pub struct Live {
  frame: HWND,
  picture: isize,
  /// Where it is, which part of the window that is, and how much of it is
  /// seen: none, it is hidden.
  now: Option<(Bounds<i32>, Bounds<i32>, u8)>,
}

impl Live {
  /// Of the window `id`, over `owner`, a window of this thread. None if
  /// Windows has no picture of it.
  #[must_use]
  pub fn of(id: isize, owner: isize) -> Option<Self> {
    let class = w!("Winoxide.Live");
    // SAFETY: the class is registered once, or already there. The frame
    // belongs to this thread, and `Drop` takes back both.
    unsafe {
      let module = GetModuleHandleW(None).ok()?;
      RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: module.into(),
        lpszClassName: class,
        ..WNDCLASSW::default()
      });
      let frame = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
        class,
        w!(""),
        WS_POPUP,
        0,
        0,
        1,
        1,
        Some(super::hwnd(owner)),
        None::<HMENU>,
        Some(module.into()),
        None,
      )
      .ok()?;
      // Older Windows has no round corners, and that is all.
      let corner: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUNDSMALL;
      let _ = DwmSetWindowAttribute(
        frame,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&raw const corner).cast(),
        4,
      );
      let none = DWMWA_COLOR_NONE;
      let _ = DwmSetWindowAttribute(frame, DWMWA_BORDER_COLOR, (&raw const none).cast(), 4);
      let Ok(picture) = DwmRegisterThumbnail(frame, super::hwnd(id)) else {
        let _ = DestroyWindow(frame);
        return None;
      };
      Some(Self {
        frame,
        picture,
        now: None,
      })
    }
  }

  /// Its width by its height. None where only a title bar is left of it, as
  /// of some minimized windows.
  #[must_use]
  pub fn shape(&self) -> Option<f32> {
    // SAFETY: a query about a picture that is ours.
    let size = unsafe { DwmQueryThumbnailSourceSize(self.picture) }.ok()?;
    (size.cx > 0 && size.cy > 48).then_some(size.cx as f32 / size.cy as f32)
  }

  /// Puts it there on the screen, in physical pixels. `part` is what of the
  /// window is shown there, all of it being 1 wide and 1 tall, and `seen` is
  /// from 0 to 1.
  pub fn place(&mut self, at: Bounds<f32>, part: Bounds<f32>, seen: f32) {
    // SAFETY: a query about a picture that is ours.
    let all = unsafe { DwmQueryThumbnailSourceSize(self.picture) }.unwrap_or_default();
    let seen = if self.shape().is_some() { seen } else { 0.0 };
    let x = |v: f32| (v * all.cx as f32).round() as i32;
    let y = |v: f32| (v * all.cy as f32).round() as i32;
    let part = Bounds::from_corners(
      point(x(part.left()), y(part.top())),
      point(x(part.right()), y(part.bottom())),
    );
    let seen = (seen.clamp(0.0, 1.0) * 255.0).round() as u8;
    let at = at.map(|v| v.round() as i32);
    if self.now == Some((at, part, seen)) {
      return;
    }
    let was = self.now.replace((at, part, seen));
    let properties = DWM_THUMBNAIL_PROPERTIES {
      dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
      rcDestination: RECT {
        left: 0,
        top: 0,
        right: at.size.width,
        bottom: at.size.height,
      },
      rcSource: RECT {
        left: part.left(),
        top: part.top(),
        right: part.right(),
        bottom: part.bottom(),
      },
      opacity: seen,
      fVisible: true.into(),
      ..DWM_THUMBNAIL_PROPERTIES::default()
    };
    // Shown with nothing in it, its corners would be seen already.
    let quiet = SWP_NOACTIVATE | SWP_NOZORDER;
    // SAFETY: about our own window and picture.
    unsafe {
      let _ = DwmUpdateThumbnailProperties(self.picture, &raw const properties);
      let _ = if seen == 0 {
        let keep = quiet | SWP_NOMOVE | SWP_NOSIZE | SWP_HIDEWINDOW;
        SetWindowPos(self.frame, None, 0, 0, 0, 0, keep)
      } else if was.is_some_and(|(there, _, lit)| there == at && lit > 0) {
        Ok(())
      } else {
        SetWindowPos(
          self.frame,
          None,
          at.origin.x,
          at.origin.y,
          at.size.width,
          at.size.height,
          quiet | SWP_SHOWWINDOW,
        )
      };
    }
  }
}

impl Drop for Live {
  fn drop(&mut self) {
    // SAFETY: both are ours. The frame may be gone with its owner.
    unsafe {
      let _ = DwmUnregisterThumbnail(self.picture);
      let _ = DestroyWindow(self.frame);
    }
  }
}

/// The pointer goes through it, to the card below.
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if msg == WM_NCHITTEST {
    return LRESULT(HTTRANSPARENT as isize);
  }
  // SAFETY: the default for our own window.
  unsafe { DefWindowProcW(h, msg, wp, lp) }
}
