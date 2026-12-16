//! Elsewhere than on Windows: enough to develop and test with. Jobs that
//! change files are refused.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use crate::job::Job;
use crate::path::Held;
use crate::{Drive, Place};

pub fn without_console(_command: &mut Command) {}
pub fn let_lead(_pid: u32) {}
pub fn prepare_helper() {}
pub fn let_go_of_pointer() {}

/// # Errors
/// Always.
pub fn perform(_job: &Job) -> Result<(), String> {
  Err("Only on Windows".into())
}

#[must_use]
pub fn state_folder() -> Option<PathBuf> {
  std::env::home_dir().map(|h| h.join(".local/state"))
}

#[must_use]
pub fn held() -> Option<Held> {
  None
}

#[must_use]
pub fn traits(path: &Path, meta: &std::fs::Metadata, label: &str) -> (bool, bool) {
  let folder = meta.is_dir() || (meta.is_symlink() && path.is_dir());
  (folder, label.starts_with('.'))
}

#[must_use]
pub fn when(t: SystemTime) -> String {
  let secs = t
    .duration_since(SystemTime::UNIX_EPOCH)
    .map_or(0, |d| d.as_secs());
  format!("day {}", secs / 86400)
}

#[must_use]
pub fn places() -> Vec<Place> {
  std::env::home_dir()
    .map(|path| Place {
      name: "Home".into(),
      path,
    })
    .into_iter()
    .collect()
}

#[must_use]
pub fn drives() -> Vec<Drive> {
  vec![Drive {
    root: PathBuf::from("/"),
    label: "Disk".into(),
    network: false,
    space: None,
  }]
}

#[must_use]
pub fn ask(drive: Drive) -> Drive {
  Drive {
    space: Some((500 << 30, 120 << 30)),
    ..drive
  }
}

pub struct Watch(PathBuf, Option<SystemTime>);

impl Watch {
  #[must_use]
  pub fn new(path: &Path) -> Option<Self> {
    let at = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    Some(Self(path.into(), at))
  }

  /// Waits for a change; false if `stop` said so first.
  pub fn wait(&mut self, stop: impl Fn() -> bool) -> bool {
    while !stop() {
      std::thread::sleep(Duration::from_millis(500));
      let at = std::fs::metadata(&self.0).and_then(|m| m.modified()).ok();
      if at != self.1 {
        self.1 = at;
        return true;
      }
    }
    false
  }
}
