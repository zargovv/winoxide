//! What is remembered between starts: small text files of our own.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::sys;

/// Where a file of ours is kept. `FILES_STATE` names another folder, for
/// checks.
#[must_use]
pub fn file(name: &str) -> Option<PathBuf> {
  let folder = match std::env::var_os("FILES_STATE") {
    Some(f) => PathBuf::from(f),
    None => sys::state_folder()?.join("winoxide"),
  };
  Some(folder.join(name))
}

/// Writes a file whole or not at all.
///
/// # Errors
/// If there is no place for it, or it can't be written.
pub fn write(name: &str, text: &str) -> io::Result<()> {
  let file = file(name).ok_or(io::ErrorKind::NotFound)?;
  std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
  let new = file.with_extension("new");
  std::fs::write(&new, text)?;
  std::fs::rename(new, file)
}

const SETTINGS: &str = "explorer.txt";
const HIDDEN: &str = "show-hidden";

/// Whether hidden files are shown, in every window.
static SHOWN: AtomicBool = AtomicBool::new(false);
static WRITING: Mutex<()> = Mutex::new(());

fn read() -> String {
  file(SETTINGS)
    .and_then(|f| std::fs::read_to_string(f).ok())
    .unwrap_or_default()
}

fn is_on(text: &str, name: &str) -> bool {
  text.lines().any(|l| l.trim() == format!("{name}=on"))
}

/// The same settings with one changed. Those we don't know stay.
fn with(text: &str, name: &str, on: bool) -> String {
  let before = format!("{name}=");
  let mut out = String::new();
  for line in text.lines().filter(|l| !l.trim().starts_with(&before)) {
    out.push_str(line);
    out.push('\n');
  }
  out + &before + if on { "on\n" } else { "off\n" }
}

/// Whether hidden files are shown, as last chosen in any window.
#[must_use]
pub fn hidden_shown() -> bool {
  is_on(&read(), HIDDEN)
}

/// To be called in order; [`save_hidden`] then writes the last of them.
pub fn show_hidden(on: bool) {
  SHOWN.store(on, Ordering::SeqCst);
}

/// Remembers what [`show_hidden`] was last told.
///
/// # Errors
/// If it can't be written.
pub fn save_hidden() -> io::Result<()> {
  let _one_at_a_time = WRITING
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let on = SHOWN.load(Ordering::SeqCst);
  write(SETTINGS, &with(&read(), HIDDEN, on))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_setting_changes_alone() {
    let text = with("later=what\nshow-hidden=off\n", HIDDEN, true);
    assert!(is_on(&text, HIDDEN));
    assert!(text.contains("later=what"), "from a newer version");
    assert_eq!(text.matches(HIDDEN).count(), 1);
    assert!(!is_on(&with(&text, HIDDEN, false), HIDDEN));
    assert!(!is_on("", HIDDEN));
  }
}
