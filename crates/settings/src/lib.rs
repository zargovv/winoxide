//! What is remembered between starts: small text files of our own, one for
//! each part of Winoxide. Reading and writing wait for the disk: not on a
//! window's thread.

use std::io;
use std::path::{Path, PathBuf};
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

/// Writes a file whole or not at all.
///
/// # Errors
/// If there is no place for it, or it can't be written.
pub fn write(name: &str, text: &str) -> io::Result<()> {
  let file = path(name).ok_or(io::ErrorKind::NotFound)?;
  std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
  let new = file.with_extension("new");
  std::fs::write(&new, text)?;
  std::fs::rename(new, file)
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
    path(self.file)
      .and_then(|f| std::fs::read_to_string(f).ok())
      .unwrap_or_default()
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
    write(self.file, &with(&self.read(), name, value))
  }

  /// Changes one setting and leaves the others. `on` is asked when it is its
  /// turn: of several changes at once, the last one stays.
  ///
  /// # Errors
  /// If it can't be written.
  pub fn turn(&self, name: &str, on: impl FnOnce() -> bool) -> io::Result<()> {
    let _one_at_a_time = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
    let on = if on() { "on" } else { "off" };
    write(self.file, &with(&self.read(), name, on))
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
}
