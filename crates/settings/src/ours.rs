//! The file of our own program. If another version is put in its place while
//! we run, a helper would be started from that, and the two may not
//! understand each other. So whoever starts one asks here for the file.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

/// What tells one version from another: its size, and when it was written.
type Mark = (u64, SystemTime);

static WAS: OnceLock<Option<Mark>> = OnceLock::new();

fn mark(file: &Path) -> Option<Mark> {
  let of = std::fs::metadata(file).ok()?;
  Some((of.len(), of.modified().ok()?))
}

/// Another version is there. One that can't be looked at is no other.
fn is_other(was: Option<Mark>, now: Option<Mark>) -> bool {
  was.zip(now).is_some_and(|(was, now)| was != now)
}

/// Notes which file this run was started from. For the start of the program.
pub fn note() {
  if let Ok(file) = std::env::current_exe() {
    let _ = WAS.set(mark(&file));
  }
}

/// The file to start a helper from.
///
/// # Errors
/// If it isn't the one that runs any more, in words for the user.
pub fn file() -> io::Result<PathBuf> {
  let file = std::env::current_exe()?;
  let was = WAS.get().copied().flatten();
  if was.is_some() && is_other(was, mark(&file)) {
    let why = "Winoxide was updated: restart it for this";
    return Err(io::Error::other(why));
  }
  Ok(file)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn another_version_is_told_by_its_file() {
    let file = std::env::temp_dir().join(format!("winoxide-ours-{}", std::process::id()));
    std::fs::write(&file, "one").expect("a file");
    let was = mark(&file);
    assert!(was.is_some() && !is_other(was, mark(&file)));
    std::fs::write(&file, "another").expect("written over");
    assert!(is_other(was, mark(&file)));
    std::fs::remove_file(&file).expect("cleans up");
    assert!(!is_other(was, mark(&file)), "it can't be told");
    assert!(super::file().is_ok(), "nothing was noted");
  }
}
