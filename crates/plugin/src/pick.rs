//! Files chosen in our Explorer for another app: to open some, or a place
//! and a name to save one. The app asks Winoxide ([`Home::pick`]); an
//! Explorer window opens that chooses, answers, and goes.
//!
//! [`Home::pick`]: crate::Home::pick

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use async_channel::{Receiver, Sender};

/// What is to be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
  /// Files to open, of these kinds (extensions, small letters); any kind if
  /// none are named.
  Open { kinds: Vec<String>, many: bool },
  /// A place to save a file, with the name it is offered under.
  Save { name: String },
}

/// One question to the Explorer.
pub struct Picking {
  /// What the window says it is for, such as "Add to the timeline".
  pub title: String,
  pub wanted: Wanted,
  /// Where it starts.
  pub folder: PathBuf,
  /// The files chosen. Dropped unanswered, nothing was.
  pub answer: Sender<Vec<PathBuf>>,
}

impl Picking {
  /// Whether a file is of a kind that is wanted.
  #[must_use]
  pub fn takes(&self, name: &std::path::Path) -> bool {
    match &self.wanted {
      Wanted::Save { .. } => true,
      Wanted::Open { kinds, .. } => {
        kinds.is_empty()
          || name
            .extension()
            .is_some_and(|e| kinds.iter().any(|k| e.eq_ignore_ascii_case(k.as_str())))
      }
    }
  }
}

/// A question, and where its answer comes.
#[must_use]
pub fn question(title: &str, wanted: Wanted, folder: PathBuf) -> (Picking, Receiver<Vec<PathBuf>>) {
  let (answer, answers) = async_channel::bounded(1);
  let picking = Picking {
    title: title.into(),
    wanted,
    folder,
    answer,
  };
  (picking, answers)
}

/// The one on its way to the Explorer's next window.
static WAITING: Mutex<Option<Picking>> = Mutex::new(None);

/// Leaves it for the Explorer's next window. One left before and not taken
/// is answered with nothing.
pub fn leave(picking: Picking) {
  *WAITING.lock().unwrap_or_else(PoisonError::into_inner) = Some(picking);
}

/// For the Explorer's window that opens now.
#[must_use]
pub fn take() -> Option<Picking> {
  WAITING
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .take()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_kinds_asked_for_are_taken() {
    let wanted = Wanted::Open {
      kinds: vec!["mp4".into(), "wav".into()],
      many: true,
    };
    let (p, _) = question("Add", wanted, PathBuf::new());
    assert!(p.takes("a.MP4".as_ref()) && p.takes(r"C:\x\b.wav".as_ref()));
    assert!(!p.takes("notes.txt".as_ref()) && !p.takes("mp4".as_ref()));
    let (any, _) = question(
      "Open",
      Wanted::Open {
        kinds: vec![],
        many: false,
      },
      PathBuf::new(),
    );
    assert!(any.takes("notes.txt".as_ref()));
  }

  #[test]
  fn one_left_waits_for_one_window() {
    let (p, answers) = question(
      "Save",
      Wanted::Save {
        name: "a.mp4".into(),
      },
      PathBuf::new(),
    );
    leave(p);
    let taken = take().expect("left");
    assert!(take().is_none(), "for one window only");
    drop(taken);
    assert!(answers.try_recv().is_err(), "dropped: nothing chosen");
  }
}
