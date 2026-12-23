//! Which programs have a file open: what "the file is in use" doesn't say.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::ProcId;

/// Of a folder, so many files are asked about.
const MOST: usize = 1000;

/// Who has it open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
  pub by: HashSet<ProcId>,
  /// It is a folder with more files than were asked about.
  pub more: bool,
}

/// The file or folder a search is about, if it is a whole path rather than
/// words: as typed, or as copied from the Explorer, in quotes.
#[must_use]
pub fn path_in(search: &str) -> Option<PathBuf> {
  let path = search.trim().trim_matches('"').trim();
  let bytes = path.as_bytes();
  let slash = |b: &u8| matches!(b, b'\\' | b'/');
  let drive = bytes.len() > 3
    && bytes[0].is_ascii_alphabetic()
    && bytes[1] == b':'
    && bytes.get(2).is_some_and(slash);
  let share = path
    .strip_prefix(r"\\")
    .is_some_and(|rest| rest.split('\\').filter(|p| !p.is_empty()).count() > 2);
  (drive || share).then(|| PathBuf::from(path))
}

/// The files to ask about: the file itself, or those in a folder, and
/// whether there are more.
///
/// # Errors
/// If there is nothing there.
pub fn files(path: &Path) -> std::io::Result<(Vec<PathBuf>, bool)> {
  if !std::fs::metadata(path)?.is_dir() {
    return Ok((vec![path.to_path_buf()], false));
  }
  let (mut found, mut folders) = (Vec::new(), vec![path.to_path_buf()]);
  while let Some(folder) = folders.pop() {
    // One that may not be looked into holds up nothing.
    let Ok(entries) = std::fs::read_dir(folder) else {
      continue;
    };
    for entry in entries.flatten() {
      let Ok(kind) = entry.file_type() else {
        continue;
      };
      if kind.is_dir() {
        folders.push(entry.path());
      } else if found.len() == MOST {
        return Ok((found, true));
      } else {
        found.push(entry.path());
      }
    }
  }
  Ok((found, false))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_whole_path_is_told_from_words() {
    let path = |s: &str| path_in(s).map(|p| p.to_string_lossy().into_owned());
    assert_eq!(path(r"C:\a b.txt").as_deref(), Some(r"C:\a b.txt"));
    let quoted = " \"D:/x/y.db\" ";
    assert_eq!(path(quoted).as_deref(), Some("D:/x/y.db"));
    let share = r"\\server\share\z.xls";
    assert_eq!(path(share).as_deref(), Some(share));
    for words in [
      "",
      "chrome",
      "C:",
      r"C:\",
      r"\\server",
      r"\\server\share",
      "a:b",
    ] {
      assert_eq!(path(words), None, "{words}");
    }
  }

  #[test]
  fn a_folder_is_asked_about_by_its_files() {
    let top = std::env::temp_dir().join(format!("wx-held-{}", std::process::id()));
    std::fs::create_dir_all(top.join("in")).expect("a folder of ours");
    for name in ["a.txt", "in/b.txt"] {
      std::fs::write(top.join(name), "x").expect("a file of ours");
    }
    let (mut all, more) = files(&top).expect("it is there");
    all.sort();
    assert_eq!(
      (all, more),
      (vec![top.join("a.txt"), top.join("in/b.txt")], false)
    );
    let one = files(&top.join("a.txt")).expect("it is there").0;
    assert_eq!(one, [top.join("a.txt")]);
    assert!(files(&top.join("nothing")).is_err());
    std::fs::remove_dir_all(&top).expect("ours to remove");
  }
}
