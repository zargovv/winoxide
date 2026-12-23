//! The roll: captures kept on disk. Names say when they were taken; old
//! ones go when the settings say so. Only files Shutter named are touched.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A local date and time (the platform supplies it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
  pub year: u16,
  pub month: u8,
  pub day: u8,
  pub hour: u8,
  pub minute: u8,
  pub second: u8,
}

/// Every capture's file name starts with this.
pub const PREFIX: &str = "Shutter ";

/// `Shutter 2026-12-06 at 14.03.22.png`; `taken` counts captures within the
/// same second (`… 14.03.22 (2).png`).
#[must_use]
pub fn file_name(at: Stamp, ext: &str, taken: u32) -> String {
  let Stamp {
    year,
    month,
    day,
    hour,
    minute,
    second,
  } = at;
  let n = if taken > 1 {
    format!(" ({taken})")
  } else {
    String::new()
  };
  format!("{PREFIX}{year:04}-{month:02}-{day:02} at {hour:02}.{minute:02}.{second:02}{n}.{ext}")
}

/// A free path for a new capture in `dir`, held by an empty file: two taken
/// within one second don't get the same.
///
/// # Errors
/// If nothing can be written there.
pub fn new_path(dir: &Path, at: Stamp, ext: &str) -> std::io::Result<PathBuf> {
  std::fs::create_dir_all(dir)?;
  let mut n = 1;
  loop {
    let path = dir.join(file_name(at, ext, n));
    match std::fs::File::create_new(&path) {
      Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
      made => return made.map(|_| path),
    }
  }
}

/// One capture on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
  pub path: PathBuf,
  pub modified: SystemTime,
}

fn ours(p: &Path) -> bool {
  let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
  let ext = p
    .extension()
    .and_then(|e| e.to_str())
    .unwrap_or("")
    .to_ascii_lowercase();
  name.starts_with(PREFIX) && matches!(ext.as_str(), "png" | "jpg")
}

/// The newest `limit` captures in `dir`, newest first.
#[must_use]
pub fn recent(dir: &Path, limit: usize) -> Vec<Shot> {
  let Ok(rd) = std::fs::read_dir(dir) else {
    return Vec::new();
  };
  let mut shots: Vec<Shot> = rd
    .filter_map(Result::ok)
    .map(|e| e.path())
    .filter(|p| ours(p))
    .filter_map(|path| {
      let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
      Some(Shot { path, modified })
    })
    .collect();
  shots.sort_by_key(|s| std::cmp::Reverse(s.modified));
  shots.truncate(limit);
  shots
}

/// Delete captures in `dir` older than `days`; returns how many went.
#[must_use]
pub fn prune(dir: &Path, days: u32, now: SystemTime) -> usize {
  let Some(cutoff) = now.checked_sub(Duration::from_secs(u64::from(days) * 86_400)) else {
    return 0;
  };
  let Ok(rd) = std::fs::read_dir(dir) else {
    return 0;
  };
  rd.filter_map(Result::ok)
    .map(|e| e.path())
    .filter(|p| ours(p))
    .filter(|p| {
      std::fs::metadata(p)
        .and_then(|m| m.modified())
        .is_ok_and(|m| m < cutoff)
    })
    .filter(|p| std::fs::remove_file(p).is_ok())
    .count()
}

#[cfg(test)]
mod tests {
  use super::*;

  const AT: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 6,
    hour: 9,
    minute: 3,
    second: 7,
  };

  #[test]
  fn names_sort_by_time_and_never_collide() {
    assert_eq!(
      file_name(AT, "png", 1),
      "Shutter 2026-12-06 at 09.03.07.png"
    );
    let dir = std::env::temp_dir().join(format!("shutter-roll-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let a = new_path(&dir, AT, "png").expect("a name");
    assert!(a.exists(), "held before anything is written");
    let b = new_path(&dir, AT, "png").expect("another");
    assert!(b.to_string_lossy().ends_with("09.03.07 (2).png"));
    std::fs::write(dir.join("holiday.png"), b"x").expect("write");
    let list = recent(&dir, 10);
    assert_eq!(list.len(), 2, "only ours");
    let far = SystemTime::now() + Duration::from_secs(3 * 86_400);
    assert_eq!(prune(&dir, 1, far), 2);
    assert!(dir.join("holiday.png").exists());
    std::fs::remove_dir_all(&dir).ok();
  }
}
