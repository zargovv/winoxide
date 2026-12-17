//! What there is to know about files and folders, for their properties. It is
//! read on a thread of its own: what is in a folder may take long to count,
//! and a disk may sleep. What other programs' code has to find out (pictures,
//! tags, what opens a file) is a helper's work: see [`crate::job::Job::Facts`].

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use async_channel::{Receiver, Sender};

use crate::sys;

/// What can be switched on a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trait {
  ReadOnly,
  Hidden,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Basics {
  /// All of them are folders.
  pub folders: bool,
  /// For a single one.
  pub created: Option<SystemTime>,
  pub modified: Option<SystemTime>,
  pub opened: Option<SystemTime>,
  /// None: some are and some aren't.
  pub read_only: Option<bool>,
  pub hidden: Option<bool>,
  /// Windows holds it for a file from the internet.
  pub blocked: bool,
  /// It can't be asked.
  pub gone: Option<String>,
}

/// What a disk is like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
  pub label: String,
  pub system: String,
  pub total: u64,
  pub free: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
  pub files: u64,
  pub folders: u64,
  pub size: u64,
  pub on_disk: u64,
  /// Folders that nobody may look into.
  pub closed: u64,
}

impl Tally {
  /// Counts one, and puts it on the list if there is something in it.
  fn add(
    &mut self,
    path: PathBuf,
    meta: &std::fs::Metadata,
    cluster: u64,
    within: &mut Vec<PathBuf>,
  ) {
    let (folder, _) = sys::traits(&path, meta, "");
    if !folder {
      self.files += 1;
      self.size += meta.len();
      self.on_disk += sys::on_disk(&path, meta, cluster);
      return;
    }
    self.folders += 1;
    if !meta.is_symlink() {
      within.push(path);
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Learned {
  Basics(Basics),
  Disk(Disk),
  /// So far, or with `true`, all of it.
  Tally(Tally, bool),
}

/// Whether this is a whole disk.
#[must_use]
pub fn is_root(path: &Path) -> bool {
  path.parent().is_none()
}

/// Finds out about them. Counting stops when the receiver is dropped.
#[must_use]
pub fn study(paths: Vec<PathBuf>) -> Receiver<Learned> {
  let (tx, rx) = async_channel::unbounded();
  std::thread::spawn(move || {
    if tx.send_blocking(Learned::Basics(basics(&paths))).is_err() {
      return;
    }
    if let [root] = paths.as_slice()
      && is_root(root)
    {
      if let Some(disk) = sys::disk(root) {
        // The window may be gone.
        let _ = tx.send_blocking(Learned::Disk(disk));
      }
      return;
    }
    count(paths, &tx);
  });
  rx
}

/// One answer for all, if they agree.
fn all(mut each: impl Iterator<Item = bool>) -> Option<bool> {
  let first = each.next().unwrap_or(false);
  each.all(|e| e == first).then_some(first)
}

#[must_use]
pub fn basics(paths: &[PathBuf]) -> Basics {
  let mut found = Vec::new();
  for path in paths {
    match std::fs::symlink_metadata(path) {
      Ok(meta) => {
        let label = path.to_string_lossy();
        let (folder, _) = sys::traits(path, &meta, &label);
        found.push((folder, sys::marks(path, &meta), meta));
      }
      Err(e) => {
        return Basics {
          gone: Some(sys::why(&e)),
          ..Basics::default()
        };
      }
    }
  }
  let one = match found.as_slice() {
    [(.., meta)] => Some(meta),
    _ => None,
  };
  let when = |of: fn(&std::fs::Metadata) -> std::io::Result<SystemTime>| of(one?).ok();
  Basics {
    folders: all(found.iter().map(|f| f.0)) == Some(true),
    created: when(std::fs::Metadata::created),
    modified: when(std::fs::Metadata::modified),
    opened: when(std::fs::Metadata::accessed),
    read_only: all(found.iter().map(|f| f.1.0)),
    hidden: all(found.iter().map(|f| f.1.1)),
    blocked: paths.iter().any(|p| sys::is_blocked(p)),
    gone: None,
  }
}

/// Counts what is in them. Links are counted, not followed: what is behind
/// them is somewhere else, and may lead back here.
fn count(paths: Vec<PathBuf>, tx: &Sender<Learned>) {
  const OFTEN: Duration = Duration::from_millis(100);
  let cluster = paths.first().map_or(1, |p| sys::cluster(p)).max(1);
  let mut tally = Tally::default();
  let mut within = Vec::new();
  let mut told = Instant::now();
  // Several folders chosen are part of what is counted; a single one isn't in
  // itself.
  let alone = paths.len() == 1;
  for path in paths {
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
      tally.add(path, &meta, cluster, &mut within);
      if alone {
        tally.folders = 0;
      }
    }
  }
  while let Some(folder) = within.pop() {
    if tx.is_closed() {
      return;
    }
    let Ok(entries) = std::fs::read_dir(&folder) else {
      tally.closed += 1;
      continue;
    };
    for entry in entries.flatten() {
      let Ok(meta) = entry.metadata() else {
        continue;
      };
      tally.add(entry.path(), &meta, cluster, &mut within);
      if told.elapsed() > OFTEN {
        told = Instant::now();
        if tx.send_blocking(Learned::Tally(tally, false)).is_err() {
          return;
        }
      }
    }
  }
  let _ = tx.send_blocking(Learned::Tally(tally, true));
}

/// Switches something on these files. Only on them, not on what is in them.
///
/// # Errors
/// In words for the user, about the first that could not be changed.
pub fn mark(paths: &[PathBuf], what: Trait, on: bool) -> Result<(), String> {
  each(paths, |p| sys::mark(p, what, on))
}

/// Says that these files are trusted.
///
/// # Errors
/// As [`mark`].
pub fn unblock(paths: &[PathBuf]) -> Result<(), String> {
  each(paths, sys::unblock)
}

/// All are tried: one that fails doesn't keep the others from it.
fn each(paths: &[PathBuf], act: impl Fn(&Path) -> std::io::Result<()>) -> Result<(), String> {
  let mut first = Ok(());
  for path in paths {
    if let Err(e) = act(path)
      && first.is_ok()
    {
      first = Err(sys::why(&e));
    }
  }
  first
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Folder(PathBuf);
  impl Folder {
    fn new(name: &str) -> Self {
      let at = std::env::temp_dir().join(format!("winoxide-about-{name}-{}", std::process::id()));
      std::fs::create_dir_all(at.join("a/b")).expect("a folder of our own");
      std::fs::write(at.join("one"), [1; 10]).expect("a file");
      std::fs::write(at.join("a/two"), [1; 5000]).expect("a file");
      std::fs::write(at.join("a/b/three"), []).expect("a file");
      Self(at)
    }
  }
  impl Drop for Folder {
    fn drop(&mut self) {
      let _ = std::fs::remove_dir_all(&self.0);
    }
  }

  fn counted(paths: Vec<PathBuf>) -> Tally {
    let rx = study(paths);
    let mut last = None;
    while let Ok(now) = rx.recv_blocking() {
      if let Learned::Tally(t, true) = now {
        last = Some(t);
      }
    }
    last.expect("it ends with all of it")
  }

  #[test]
  fn a_folder_is_counted_to_the_bottom() {
    let at = Folder::new("count");
    let t = counted(vec![at.0.clone()]);
    assert_eq!((t.files, t.folders, t.size, t.closed), (3, 2, 5010, 0));
    let t = counted(vec![at.0.join("a"), at.0.join("one")]);
    assert_eq!((t.files, t.folders, t.size), (3, 2, 5010), "both chosen");
    let t = counted(vec![at.0.join("one")]);
    assert_eq!((t.files, t.folders, t.size), (1, 0, 10));
  }

  #[cfg(unix)]
  #[test]
  fn a_link_back_is_not_followed() {
    let at = Folder::new("link");
    std::os::unix::fs::symlink(&at.0, at.0.join("a/back")).expect("a link");
    assert_eq!(counted(vec![at.0.clone()]).files, 3);
  }

  #[test]
  fn marks_are_one_answer_or_none() {
    assert_eq!(all([true, true].into_iter()), Some(true));
    assert_eq!(all([true, false].into_iter()), None);
    let at = Folder::new("marks");
    let files = [at.0.join("one"), at.0.join("a/two")];
    assert_eq!(basics(&files).read_only, Some(false));
    mark(&files[..1], Trait::ReadOnly, true).expect("ours");
    assert_eq!(basics(&files).read_only, None);
    mark(&files, Trait::ReadOnly, false).expect("ours");
    assert_eq!(basics(&files).read_only, Some(false));
    assert!(basics(&files).modified.is_none(), "two have no one date");
    assert!(basics(&files[..1]).modified.is_some());
  }

  #[test]
  fn what_is_gone_says_so() {
    let gone = basics(&[PathBuf::from("/no/such/file")]).gone;
    assert!(gone.is_some_and(|why| !why.is_empty()));
  }
}
