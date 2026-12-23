//! Elsewhere than on Windows: enough to develop and test with. Jobs that
//! change files are refused.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use crate::about::{Disk, Trait};
use crate::job::Job;
use crate::looks::Look;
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
pub fn look(_path: &Path, _side: u32) -> Option<Look> {
  None
}

/// Names have one case here.
#[must_use]
pub fn as_named(_path: &Path) -> Option<PathBuf> {
  None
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
pub fn is_only_away(_meta: &std::fs::Metadata) -> bool {
  false
}

#[must_use]
pub fn when(t: SystemTime) -> String {
  let secs = t
    .duration_since(SystemTime::UNIX_EPOCH)
    .map_or(0, |d| d.as_secs());
  format!("day {}", secs / 86400)
}

#[must_use]
pub fn clipboard_turn() -> u32 {
  0
}

#[must_use]
pub fn day(t: SystemTime) -> Option<i64> {
  let secs = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
  i64::try_from(secs / 86_400).ok()
}

#[must_use]
pub fn long_date(t: SystemTime) -> String {
  day(t).map(|d| format!("day {d}")).unwrap_or_default()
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

/// Nothing here has such a note.
#[must_use]
pub fn is_blocked(_path: &Path) -> bool {
  false
}

/// # Errors
/// Never.
pub fn unblock(_path: &Path) -> io::Result<()> {
  Ok(())
}

#[must_use]
pub fn marks(path: &Path, meta: &std::fs::Metadata) -> (bool, bool) {
  let name = path.file_name().map(|n| n.to_string_lossy());
  let hidden = name.is_some_and(|n| n.starts_with('.'));
  (meta.permissions().readonly(), hidden)
}

/// # Errors
/// If it may not be changed. Hiding is renaming here, which this doesn't do.
pub fn mark(path: &Path, what: Trait, on: bool) -> io::Result<()> {
  if what == Trait::Hidden {
    return Err(io::ErrorKind::Unsupported.into());
  }
  let mut may = std::fs::metadata(path)?.permissions();
  may.set_readonly(on);
  std::fs::set_permissions(path, may)
}

#[must_use]
pub fn why(e: &io::Error) -> String {
  e.to_string()
}

#[must_use]
pub fn cluster(_path: &Path) -> u64 {
  4096
}

#[must_use]
pub fn on_disk(_path: &Path, meta: &std::fs::Metadata, cluster: u64) -> u64 {
  meta.len().next_multiple_of(cluster)
}

#[must_use]
pub fn disk(root: &Path) -> Option<Disk> {
  let all = drives().into_iter().map(ask);
  let drive = all.into_iter().find(|d| d.root == root)?;
  let (total, free) = drive.space?;
  Some(Disk {
    label: drive.label,
    system: String::new(),
    total,
    free,
  })
}

/// The window seen at a point of the screen: not known here.
#[must_use]
pub fn window_at(_x: f32, _y: f32) -> isize {
  0
}
