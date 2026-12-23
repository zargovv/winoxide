//! What is remembered between starts: small text files of our own, one for
//! each part of Winoxide. Reading and writing wait for the disk: not on a
//! window's thread.

pub mod ours;

use std::collections::HashMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

/// Where a file of ours is kept. `WINOXIDE_STATE` names another folder, for
/// checks.
#[must_use]
pub fn path(name: &str) -> Option<PathBuf> {
  let folder = match std::env::var_os("WINOXIDE_STATE") {
    Some(f) => PathBuf::from(f),
    None => home()?.join("winoxide"),
  };
  Some(folder.join(name))
}

/// Where programs keep what is only about this machine.
fn home() -> Option<PathBuf> {
  if cfg!(windows) {
    std::env::var_os("LOCALAPPDATA").map(Into::into)
  } else {
    std::env::home_dir().map(|h| h.join(".local/state"))
  }
}

/// Writes a file of ours whole or not at all.
///
/// # Errors
/// If there is no place for it, or it can't be written.
pub fn write(name: &str, text: &str) -> io::Result<()> {
  let file = path(name).ok_or(io::ErrorKind::NotFound)?;
  std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
  write_whole(&file, text)
}

/// Which of several texts for one file is the newest. Taken where they are
/// made; they may be written by threads that overtake each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Turn(u64);

#[must_use]
pub fn turn() -> Turn {
  static NEXT: AtomicU64 = AtomicU64::new(1);
  Turn(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Writes a file of ours like [`write`], unless a newer text was written
/// already.
///
/// # Errors
/// If there is no place for it, or it can't be written.
pub fn write_in(turn: Turn, name: &'static str, text: &str) -> io::Result<()> {
  static LAST: Mutex<Option<HashMap<&'static str, Turn>>> = Mutex::new(None);
  let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
  let last = last.get_or_insert_default().entry(name).or_insert(turn);
  if *last > turn {
    return Ok(());
  }
  *last = turn;
  write(name, text)
}

/// Adds to the end of a file of ours. When it has more than `most` bytes,
/// the older half goes first.
///
/// # Errors
/// If there is no place for it, or it can't be written.
pub fn add(name: &str, text: &str, most: usize) -> io::Result<()> {
  let file = path(name).ok_or(io::ErrorKind::NotFound)?;
  if let Some(folder) = file.parent() {
    std::fs::create_dir_all(folder)?;
  }
  let long = std::fs::metadata(&file).is_ok_and(|m| m.len() > most as u64);
  if long && let Ok(all) = std::fs::read_to_string(&file) {
    write_whole(&file, newer_half(&all))?;
  }
  let mut open = std::fs::OpenOptions::new();
  let mut file = open.append(true).create(true).open(file)?;
  file.write_all(text.as_bytes())
}

/// From the first line that starts something in the second half: what
/// belongs to a line before is indented.
fn newer_half(all: &str) -> &str {
  let half = all.len() / 2;
  let starts = all.match_indices('\n').map(|(at, _)| at + 1);
  let mut starts = starts.filter(|&at| at >= half && !all[at..].starts_with(' '));
  starts.next().map_or("", |at| &all[at..])
}

/// Writes a file whole or not at all: beside its place first, and there only
/// once the disk has it. One at a time, as two writing the same file would
/// mix.
///
/// # Errors
/// If it can't be written. What was there is still there then.
pub fn write_whole(file: &Path, text: &str) -> io::Result<()> {
  static ONE: Mutex<()> = Mutex::new(());
  let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
  let mut name = file.file_name().unwrap_or_default().to_os_string();
  name.push(".new");
  let new = file.with_file_name(name);
  let write = || {
    let mut to = std::fs::File::create(&new)?;
    to.write_all(text.as_bytes())?;
    // A name can be on the disk before what is in the file is: after a power
    // cut there would be an empty one.
    to.sync_all()?;
    drop(to);
    std::fs::rename(&new, file)
  };
  let done = write();
  if done.is_err() {
    let _ = std::fs::remove_file(&new);
  }
  done
}

/// A file of `name=value` lines.
pub struct Settings {
  file: &'static str,
  changing: Mutex<()>,
}

impl Settings {
  #[must_use]
  pub const fn new(file: &'static str) -> Self {
    Self {
      file,
      changing: Mutex::new(()),
    }
  }

  fn read(&self) -> String {
    self.look().unwrap_or_default()
  }

  /// What is in the file; nothing if there is none. One that is there and
  /// can't be read is an error: written over, all of it would be lost.
  fn look(&self) -> io::Result<String> {
    let file = path(self.file).ok_or(io::ErrorKind::NotFound)?;
    match std::fs::read(file) {
      Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
      Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
      Err(e) => Err(e),
    }
  }

  /// Whether something is on; off until it was turned on.
  #[must_use]
  pub fn is_on(&self, name: &str) -> bool {
    value(&self.read(), name) == Some("on")
  }

  #[must_use]
  pub fn get(&self, name: &str) -> Option<String> {
    value(&self.read(), name).map(str::to_string)
  }

  /// Changes one setting and leaves the others.
  ///
  /// # Errors
  /// If it can't be written.
  pub fn put(&self, name: &str, value: &str) -> io::Result<()> {
    let _one_at_a_time = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
    write(self.file, &with(&self.look()?, name, value))
  }

  /// Changes one setting and leaves the others. `on` is asked when it is its
  /// turn: of several changes at once, the last one stays.
  ///
  /// # Errors
  /// If it can't be written.
  pub fn turn(&self, name: &str, on: impl FnOnce() -> bool) -> io::Result<()> {
    let _one_at_a_time = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
    let on = if on() { "on" } else { "off" };
    write(self.file, &with(&self.look()?, name, on))
  }
}

fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
  text
    .lines()
    .filter_map(|l| l.trim().split_once('='))
    .find_map(|(n, v)| (n == name).then_some(v))
}

/// The same settings with one changed. Those we don't know stay.
fn with(text: &str, name: &str, value: &str) -> String {
  let before = format!("{name}=");
  let mut out = String::new();
  for line in text.lines().filter(|l| !l.trim().starts_with(&before)) {
    out.push_str(line);
    out.push('\n');
  }
  out + &before + value + "\n"
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_setting_changes_alone() {
    let text = with("later=what\nshow-hidden=off\n", "show-hidden", "on");
    assert_eq!(value(&text, "show-hidden"), Some("on"));
    assert_eq!(value(&text, "later"), Some("what"), "from a newer version");
    assert_eq!(text.matches("show-hidden").count(), 1);
    assert_eq!(value("", "show-hidden"), None);
  }

  #[test]
  fn the_older_half_goes_first() {
    let all = "one\n  of it\ntwo\n  of it\nthree\n  of it\n";
    assert_eq!(newer_half(all), "three\n  of it\n");
    assert_eq!(newer_half("é\n  one long note"), "", "none starts there");
    assert_eq!(newer_half(""), "");
  }

  #[test]
  fn a_file_is_written_whole_or_stays_as_it_was() {
    let dir = std::env::temp_dir().join(format!("winoxide-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("a.b.txt");
    write_whole(&file, "one").expect("written");
    write_whole(&file, "two").expect("written over");
    assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), Some("two"));
    // A folder is in the way.
    std::fs::create_dir(dir.join("c")).expect("a folder");
    std::fs::write(dir.join("c/d"), "").expect("something in it");
    assert!(write_whole(&dir.join("c"), "three").is_err());
    let left = std::fs::read_dir(&dir).expect("there").count();
    assert_eq!(left, 2, "nothing half done is left");
    std::fs::remove_dir_all(&dir).expect("cleans up");
  }
}
