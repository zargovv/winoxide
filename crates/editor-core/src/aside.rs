//! Writing a file beside its place and putting it there once it is whole:
//! what was there stays until then, and nothing half done is left.

use std::io;
use std::path::{Path, PathBuf};

/// Whether two paths are one file, however they are written. Asks the disk.
#[must_use]
pub fn is_same(a: &Path, b: &Path) -> bool {
  if files_core::path::same(a, b) {
    return true;
  }
  match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
    (Ok(a), Ok(b)) => files_core::path::same(&a, &b),
    _ => false,
  }
}

/// A file being written. Dropped, what was written goes.
pub struct Aside {
  to: PathBuf,
  /// Of the same kind, by its name: writers choose the kind by that.
  part: PathBuf,
}

impl Aside {
  #[must_use]
  pub fn new(to: &Path) -> Self {
    let kind = to.extension().map(|e| e.to_string_lossy().into_owned());
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let name = format!("{stem}.{}.part", std::process::id());
    let name = kind.map_or(name.clone(), |k| format!("{name}.{k}"));
    Self {
      part: to.with_file_name(name),
      to: to.into(),
    }
  }

  /// Where it is written until it is whole.
  #[must_use]
  pub fn part(&self) -> &Path {
    &self.part
  }

  /// Puts it in its place. If a program has the file there open, it goes
  /// beside it under another name: the work isn't lost. Gives where it is.
  ///
  /// # Errors
  /// If it can't be put anywhere there.
  pub fn done(self) -> io::Result<PathBuf> {
    let Err(why) = std::fs::rename(&self.part, &self.to) else {
      return Ok(self.to.clone());
    };
    let stem = self.to.file_stem().unwrap_or_default().to_string_lossy();
    let kind = self.to.extension().map(|e| e.to_string_lossy());
    for n in 2..100 {
      let name = format!("{stem} ({n})");
      let name = kind
        .as_ref()
        .map_or(name.clone(), |k| format!("{name}.{k}"));
      let other = self.to.with_file_name(name);
      if other.exists() {
        continue;
      }
      return std::fs::rename(&self.part, &other).map(|()| other);
    }
    Err(why)
  }
}

impl Drop for Aside {
  fn drop(&mut self) {
    // In its place already, there is none.
    let _ = std::fs::remove_file(&self.part);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_was_there_stays_until_the_new_one_is_whole() {
    let dir = std::env::temp_dir().join(format!("winoxide-aside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let to = dir.join("a.b.mp4");
    std::fs::write(&to, "old").expect("written");
    let aside = Aside::new(&to);
    assert_eq!(aside.part().extension(), Some("mp4".as_ref()));
    assert_eq!(aside.part().parent(), Some(dir.as_path()));
    std::fs::write(aside.part(), "half").expect("written");
    drop(aside);
    let read = || std::fs::read_to_string(&to).expect("there");
    assert_eq!(read(), "old");
    assert_eq!(std::fs::read_dir(&dir).expect("there").count(), 1);
    let aside = Aside::new(&to);
    std::fs::write(aside.part(), "new").expect("written");
    assert_eq!(aside.done().expect("put there"), to);
    assert_eq!(read(), "new");
    assert_eq!(std::fs::read_dir(&dir).expect("there").count(), 1);
    assert!(is_same(
      &to,
      &dir
        .join("..")
        .join(dir.file_name().expect("named"))
        .join("a.b.mp4")
    ));
    assert!(!is_same(&to, &dir.join("other.mp4")));
    std::fs::remove_dir_all(&dir).expect("cleans up");
  }
}
