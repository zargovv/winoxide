//! Waiting for a folder to change, without keeping its disk from being
//! removed.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
  CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
  CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_1, CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
  CM_Register_Notification, CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
  FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
  FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
  FindNextChangeNotification,
};
use windows::Win32::System::Threading::{
  CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

use super::wide;

/// Something one thread tells another, once.
struct Signal(HANDLE);

// SAFETY: an event may be set and waited for on any thread.
unsafe impl Send for Signal {}
// SAFETY: as above.
unsafe impl Sync for Signal {}

impl Drop for Signal {
  fn drop(&mut self) {
    // SAFETY: ours, closed once.
    let _ = unsafe { CloseHandle(self.0) };
  }
}

impl Signal {
  fn new() -> Option<Self> {
    // SAFETY: no pointers are passed.
    unsafe { CreateEventW(None, true, false, None) }
      .ok()
      .map(Self)
  }

  fn give(&self) {
    // SAFETY: open as long as `self` is.
    let _ = unsafe { SetEvent(self.0) };
  }
}

/// Between the watch and the thread on which Windows asks for the disk.
struct Leaving {
  asked: Signal,
  left: Signal,
}

/// Windows is about to remove the disk. It is told yes when this returns, and
/// fails as long as the folder is held open.
unsafe extern "system" fn on_device(
  _: HCMNOTIFICATION,
  leaving: *const c_void,
  action: CM_NOTIFY_ACTION,
  _: *const CM_NOTIFY_EVENT_DATA,
  _: u32,
) -> u32 {
  const PATIENCE: u32 = 3000;
  if action == CM_NOTIFY_ACTION_DEVICEQUERYREMOVE {
    // SAFETY: a `Leaving` that lives until after the registration ended.
    let leaving = unsafe { &*leaving.cast::<Leaving>() };
    leaving.asked.give();
    // SAFETY: open as long as `leaving` is.
    let _ = unsafe { WaitForSingleObject(leaving.left.0, PATIENCE) };
  }
  0
}

/// A folder held open, and the word that it is to be let go of.
struct Held {
  change: HANDLE,
  leaving: Arc<Leaving>,
  registered: Option<HCMNOTIFICATION>,
}

impl Drop for Held {
  fn drop(&mut self) {
    // SAFETY: ours, closed once.
    let _ = unsafe { FindCloseChangeNotification(self.change) };
    // Before the next call, which waits until nobody is being told anymore.
    self.leaving.left.give();
    if let Some(r) = self.registered {
      // SAFETY: registered below, ended once.
      let _ = unsafe { CM_Unregister_Notification(r) };
    }
  }
}

impl Held {
  fn new(path: &Path) -> Option<Self> {
    let leaving = Arc::new(Leaving {
      asked: Signal::new()?,
      left: Signal::new()?,
    });
    let what = FILE_NOTIFY_CHANGE_FILE_NAME
      | FILE_NOTIFY_CHANGE_DIR_NAME
      | FILE_NOTIFY_CHANGE_SIZE
      | FILE_NOTIFY_CHANGE_LAST_WRITE;
    // SAFETY: the path outlives the call.
    let change = unsafe { FindFirstChangeNotificationW(&wide(path), false, what) }.ok()?;
    let filter = CM_NOTIFY_FILTER {
      cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
      FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
      u: CM_NOTIFY_FILTER_0 {
        DeviceHandle: CM_NOTIFY_FILTER_0_1 { hTarget: change },
      },
      ..Default::default()
    };
    let mut registered = HCMNOTIFICATION::default();
    let told = Arc::as_ptr(&leaving).cast::<c_void>();
    // SAFETY: the filter outlives the call, and what is told to `leaving`,
    // which `Held` keeps until it has ended the registration.
    let done = unsafe {
      CM_Register_Notification(
        &raw const filter,
        Some(told),
        Some(on_device),
        &raw mut registered,
      )
    };
    Some(Self {
      change,
      leaving,
      // Shares have no device: nothing to be asked about.
      registered: (done == CR_SUCCESS).then_some(registered),
    })
  }
}

pub struct Watch {
  path: PathBuf,
  held: Option<Held>,
}

impl Watch {
  /// None where Windows can't tell, as on some network shares.
  #[must_use]
  pub fn new(path: &Path) -> Option<Self> {
    Some(Self {
      path: path.into(),
      held: Some(Held::new(path)?),
    })
  }

  /// Waits for a change; false if `stop` said so first, or it can't tell
  /// anymore.
  pub fn wait(&mut self, stop: impl Fn() -> bool) -> bool {
    const CHANGED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
    while !stop() {
      let Some(held) = &self.held else { return false };
      // The first goes first: the disk is waited for.
      let both = [held.leaving.asked.0, held.change];
      // SAFETY: the handles are open as long as `held` is.
      let woke = unsafe { WaitForMultipleObjects(&both, false, 400) };
      if woke == WAIT_TIMEOUT {
        continue;
      }
      if woke == WAIT_OBJECT_0 {
        self.let_go(&stop);
        return true;
      }
      // Changes come in bursts; read the folder once per burst.
      std::thread::sleep(Duration::from_millis(250));
      // SAFETY: as above.
      return woke == CHANGED && unsafe { FindNextChangeNotification(held.change) }.is_ok();
    }
    false
  }

  /// Lets the disk go, and looks a while later whether it went: another
  /// program may have kept it.
  fn let_go(&mut self, stop: &impl Fn() -> bool) {
    self.held = None;
    for _ in 0..10 {
      if stop() {
        return;
      }
      std::thread::sleep(Duration::from_millis(400));
    }
    self.held = Held::new(&self.path);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_folder_is_watched_and_let_go_of_when_its_disk_is_asked_for() {
    let dir = std::env::temp_dir().join(format!("winoxide-watch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("makes a folder");
    let mut watch = Watch::new(&dir).expect("watches a folder on a disk");
    std::fs::write(dir.join("a.txt"), b"1").expect("writes a file");
    assert!(watch.wait(|| false), "a new file is noticed");
    let held = watch.held.as_ref().expect("held");
    assert!(held.registered.is_some(), "Windows takes the handle");
    let leaving = held.leaving.clone();
    let asked = std::thread::spawn(move || {
      // As Windows would.
      unsafe {
        on_device(
          HCMNOTIFICATION::default(),
          Arc::as_ptr(&leaving).cast(),
          CM_NOTIFY_ACTION_DEVICEQUERYREMOVE,
          std::ptr::null(),
          0,
        );
        WaitForSingleObject(leaving.left.0, 0) == WAIT_OBJECT_0
      }
    });
    while !asked.is_finished() {
      assert!(watch.wait(|| false), "to be read again");
    }
    assert!(
      asked.join().expect("no panic"),
      "let go of before the answer"
    );
    assert!(watch.held.is_some(), "the disk stayed: watched again");
    drop(watch);
    std::fs::remove_dir_all(&dir).expect("cleans up");
  }
}
