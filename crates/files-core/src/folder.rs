//! Reading a folder, on a thread of its own per request.

use std::path::{Path, PathBuf};

use async_channel::{Receiver, Sender};

use crate::{Entry, sys};

#[derive(Debug)]
pub enum News {
  /// The folder's name as the disk has it: `c:\users` was typed, and it is
  /// `C:\Users`.
  At(PathBuf),
  /// Everything in the folder.
  Read(Vec<Entry>),
  Failed(String),
}

/// Reads a folder now and whenever it changes, until the receiver is
/// dropped. A disk that doesn't answer holds only this thread.
#[must_use]
pub fn open(path: PathBuf) -> Receiver<News> {
  let (tx, rx) = async_channel::bounded(1);
  std::thread::spawn(move || follow(&path, &tx));
  rx
}

fn follow(path: &Path, tx: &Sender<News>) {
  // Watched from before the first reading, so no change falls in between.
  let mut watch = sys::Watch::new(path);
  let mut named = false;
  loop {
    let news = match read(path) {
      Ok(entries) => News::Read(entries),
      Err(e) => News::Failed(explain(&e)),
    };
    let failed = matches!(news, News::Failed(_));
    if tx.send_blocking(news).is_err() || failed {
      return;
    }
    if !std::mem::replace(&mut named, true)
      && let Some(real) = sys::as_named(path).filter(|p| p.as_path() != path)
      && tx.send_blocking(News::At(real)).is_err()
    {
      return;
    }
    let Some(watch) = &mut watch else { return };
    if !watch.wait(|| tx.is_closed()) {
      return;
    }
  }
}

fn explain(e: &std::io::Error) -> String {
  match e.kind() {
    std::io::ErrorKind::NotFound => "This folder isn't there anymore".into(),
    std::io::ErrorKind::PermissionDenied => "You don't have permission to open this folder".into(),
    std::io::ErrorKind::NotADirectory => "This is not a folder".into(),
    _ => format!("This folder can't be opened: {e}"),
  }
}

/// # Errors
/// If the folder can't be read.
pub fn read(path: &Path) -> std::io::Result<Vec<Entry>> {
  let all = read_below(path)?;
  Ok(all.into_iter().map(|(entry, _)| entry).collect())
}

/// The same, with whether each can be looked through in turn: folders, except
/// links to some other place, which may lead back here, and what is only in
/// the cloud.
///
/// # Errors
/// If the folder can't be read.
pub fn read_below(path: &Path) -> std::io::Result<Vec<(Entry, bool)>> {
  let mut out = Vec::new();
  for entry in std::fs::read_dir(path)? {
    let entry = entry?;
    // It can vanish between being listed and being looked at.
    let Ok(meta) = entry.metadata() else { continue };
    let name = entry.file_name();
    let label = name.to_string_lossy().into_owned();
    let (folder, hidden) = sys::traits(&entry.path(), &meta, &label);
    let enters = folder && !meta.file_type().is_symlink() && !sys::is_only_away(&meta);
    let entry = Entry {
      folder,
      size: if folder { 0 } else { meta.len() },
      modified: meta.modified().ok(),
      hidden,
      label,
      name,
    };
    out.push((entry, enters));
  }
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_folder_is_read() {
    let dir = std::env::temp_dir().join(format!("winoxide-folder-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("makes a folder");
    std::fs::write(dir.join("a.txt"), b"12345").expect("writes a file");
    let mut list = read(&dir).expect("reads it back");
    std::fs::remove_dir_all(&dir).expect("cleans up");
    list.sort_by(|a, b| a.label.cmp(&b.label));
    assert_eq!(list.len(), 2);
    assert_eq!(
      (list[0].folder, list[0].size, list[0].extension().as_str()),
      (false, 5, "txt")
    );
    assert!(list[1].folder);
    assert!(read(&dir).is_err());
  }
}
