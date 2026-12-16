//! The places pinned to the sidebar, one path per line in a small file. With
//! no file there are the usual ones; with an empty one, none.

use std::io;
use std::path::{Path, PathBuf};

use crate::path::crumbs;
use crate::{Place, sys};

/// Where they are kept. `FILES_STATE` names another folder, for checks.
fn file() -> Option<PathBuf> {
  let folder = match std::env::var_os("FILES_STATE") {
    Some(f) => PathBuf::from(f),
    None => sys::state_folder()?.join("winoxide"),
  };
  Some(folder.join("places.txt"))
}

/// A place by its path: the user's own folders by the names they go by.
#[must_use]
pub fn place(path: PathBuf, usual: &[Place]) -> Place {
  if let Some(known) = usual.iter().find(|p| p.path == path) {
    return known.clone();
  }
  let name = crumbs(&path)
    .pop()
    .map_or_else(|| path.display().to_string(), |(name, _)| name);
  Place { name, path }
}

fn parse(text: &str, usual: &[Place]) -> Vec<Place> {
  let mut out: Vec<Place> = Vec::new();
  for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
    let path = PathBuf::from(line);
    if path.is_absolute() && !out.iter().any(|p| p.path == path) {
      out.push(place(path, usual));
    }
  }
  out
}

/// What is pinned. None of the folders is asked whether it is there.
#[must_use]
pub fn load(usual: &[Place]) -> Vec<Place> {
  match file().map(std::fs::read_to_string) {
    Some(Ok(text)) => parse(&text, usual),
    _ => usual.to_vec(),
  }
}

/// Changes what is pinned, starting from what is on disk now: another window
/// may have changed it.
///
/// # Errors
/// If it can't be written. The places are as asked for all the same.
pub fn change(usual: &[Place], edits: &[Edit]) -> (Vec<Place>, io::Result<()>) {
  let mut places = load(usual);
  for edit in edits {
    edit.apply(&mut places, usual);
  }
  let written = write(&places);
  (places, written)
}

fn write(places: &[Place]) -> io::Result<()> {
  let file = file().ok_or(io::ErrorKind::NotFound)?;
  std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
  let mut text = String::new();
  for path in places.iter().filter_map(|p| p.path.to_str()) {
    text.push_str(path);
    text.push('\n');
  }
  // Whole or not at all.
  let new = file.with_extension("new");
  std::fs::write(&new, text)?;
  std::fs::rename(new, file)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
  Pin(PathBuf),
  Unpin(PathBuf),
  /// Up (negative) or down by this many.
  Shift(PathBuf, isize),
  /// To before another, or to the end.
  Put(PathBuf, Option<PathBuf>),
  /// Back to the usual ones.
  Reset,
}

impl Edit {
  pub fn apply(&self, places: &mut Vec<Place>, usual: &[Place]) {
    let at = |places: &[Place], path: &Path| places.iter().position(|p| p.path == path);
    match self {
      Edit::Pin(path) => {
        if at(places, path).is_none() {
          places.push(place(path.clone(), usual));
        }
      }
      Edit::Unpin(path) => places.retain(|p| p.path != *path),
      Edit::Shift(path, by) => {
        if let Some(from) = at(places, path) {
          let to = from.saturating_add_signed(*by).min(places.len() - 1);
          let moved = places.remove(from);
          places.insert(to, moved);
        }
      }
      Edit::Put(path, before) => {
        if let Some(from) = at(places, path) {
          let moved = places.remove(from);
          let to = before.as_ref().and_then(|b| at(places, b));
          places.insert(to.unwrap_or(places.len()), moved);
        }
      }
      Edit::Reset => *places = usual.to_vec(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn path(name: &str) -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" }).join(name)
  }

  #[test]
  fn pins_come_go_and_move() {
    let usual = [Place {
      name: "Home".into(),
      path: path("h"),
    }];
    let mut places = usual.to_vec();
    let names = |p: &[Place]| p.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    Edit::Pin(path("a")).apply(&mut places, &usual);
    Edit::Pin(path("a")).apply(&mut places, &usual);
    assert_eq!(names(&places), ["Home", "a"], "pinned once");
    Edit::Shift(path("a"), -1).apply(&mut places, &usual);
    Edit::Shift(path("a"), -1).apply(&mut places, &usual);
    assert_eq!(names(&places), ["a", "Home"]);
    Edit::Put(path("a"), None).apply(&mut places, &usual);
    assert_eq!(names(&places), ["Home", "a"]);
    Edit::Put(path("a"), Some(path("h"))).apply(&mut places, &usual);
    assert_eq!(names(&places), ["a", "Home"]);
    Edit::Unpin(path("h")).apply(&mut places, &usual);
    assert_eq!(names(&places), ["a"], "the usual ones go too");
    Edit::Reset.apply(&mut places, &usual);
    assert_eq!(names(&places), ["Home"]);
  }

  #[test]
  fn the_file_is_read_leniently() {
    let (a, b) = (path("a"), path("b c"));
    let text = format!("{}\r\n\nnot a path\n{0}\n{}", a.display(), b.display());
    let places = parse(&text, &[]);
    let paths: Vec<_> = places.into_iter().map(|p| p.path).collect();
    assert_eq!(paths, [a, b]);
    assert!(parse("", &[]).is_empty(), "everything was unpinned");
  }
}
