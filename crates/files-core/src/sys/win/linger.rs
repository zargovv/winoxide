//! Staying for windows that belong to a helper: sheets and dialogs which
//! Windows or a shell extension opens in it and then returns from.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
  DispatchMessageW, EnumWindows, GetWindowThreadProcessId, IsWindowVisible, MSG,
  MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage,
};
use windows::core::BOOL;

/// Whether this process shows any window.
fn shows_window() -> bool {
  unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
    let mut pid = 0;
    // SAFETY: the window is live during the call; `found` is the flag below.
    unsafe {
      GetWindowThreadProcessId(window, Some(&raw mut pid));
      if pid == GetCurrentProcessId() && IsWindowVisible(window).as_bool() {
        *(found.0 as *mut bool) = true;
        return false.into();
      }
    }
    true.into()
  }
  let mut found = false;
  // SAFETY: the flag outlives the call. Stopping early counts as an error.
  let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
  found
}

/// Keeps windows alive until they have all closed, or until none has come
/// for `patience`. `busy` can ask for more time.
pub fn until_closed(patience: Duration, busy: impl Fn() -> bool) {
  let began = Instant::now();
  let mut seen = false;
  loop {
    let mut message = MSG::default();
    // SAFETY: an ordinary message loop of this thread.
    unsafe {
      while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
        let _ = TranslateMessage(&raw const message);
        DispatchMessageW(&raw const message);
      }
    }
    let shown = shows_window();
    seen |= shown;
    if !shown && !busy() && (seen || began.elapsed() > patience) {
      return;
    }
    // SAFETY: waits for messages only.
    unsafe { MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT) };
  }
}
