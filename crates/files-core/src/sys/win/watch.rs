//! Waiting for a folder to change.

use std::path::Path;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
  FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
  FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
  FindNextChangeNotification,
};
use windows::Win32::System::Threading::WaitForSingleObject;

use super::wide;

pub struct Watch(HANDLE);

impl Drop for Watch {
  fn drop(&mut self) {
    // SAFETY: ours, closed once.
    let _ = unsafe { FindCloseChangeNotification(self.0) };
  }
}

impl Watch {
  /// None where Windows can't tell, as on some network shares.
  #[must_use]
  pub fn new(path: &Path) -> Option<Self> {
    // SAFETY: the path outlives the call.
    unsafe {
      FindFirstChangeNotificationW(
        &wide(path),
        false,
        FILE_NOTIFY_CHANGE_FILE_NAME
          | FILE_NOTIFY_CHANGE_DIR_NAME
          | FILE_NOTIFY_CHANGE_SIZE
          | FILE_NOTIFY_CHANGE_LAST_WRITE,
      )
    }
    .ok()
    .map(Self)
  }

  /// Waits for a change; false if `stop` said so first, or it can't tell
  /// anymore.
  pub fn wait(&mut self, stop: impl Fn() -> bool) -> bool {
    while !stop() {
      // SAFETY: the handle is open as long as `self` is.
      let woke = unsafe { WaitForSingleObject(self.0, 400) };
      if woke == WAIT_TIMEOUT {
        continue;
      }
      // Changes come in bursts; read the folder once per burst.
      std::thread::sleep(Duration::from_millis(250));
      // SAFETY: as above.
      return woke == WAIT_OBJECT_0 && unsafe { FindNextChangeNotification(self.0) }.is_ok();
    }
    false
  }
}
