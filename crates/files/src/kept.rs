//! What was cut or copied, marked where it is shown, in every window, until
//! something else is put on the clipboard.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use files_core::sys;

#[derive(Default)]
struct Kept {
  paths: Vec<PathBuf>,
  cut: bool,
  /// The clipboard's turn once they were put there; none while on their way.
  turn: Option<u32>,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

/// They are on their way to the clipboard.
pub fn keep(paths: Vec<PathBuf>, cut: bool) {
  *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Kept {
    paths,
    cut,
    turn: None,
  });
}

/// They are on the clipboard now: until it changes.
pub fn kept() {
  let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  if let Some(k) = kept.as_mut().filter(|k| k.turn.is_none()) {
    k.turn = Some(sys::clipboard_turn());
  }
}

/// They never got there.
pub fn lost() {
  *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// What was cut is somewhere else now.
pub fn pasted() {
  let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  if kept.as_ref().is_some_and(|k| k.cut) {
    *kept = None;
  }
}

/// Which of a folder's entries are kept, and whether they were cut.
pub fn within(folder: &Path) -> (HashSet<OsString>, bool) {
  let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  if kept
    .as_ref()
    .and_then(|k| k.turn)
    .is_some_and(|turn| turn != sys::clipboard_turn())
  {
    *kept = None;
  }
  let Some(k) = kept.as_ref() else {
    return (HashSet::new(), false);
  };
  let names = k.paths.iter().filter(|p| p.parent() == Some(folder));
  let names = names.filter_map(|p| p.file_name().map(Into::into));
  (names.collect(), k.cut)
}
