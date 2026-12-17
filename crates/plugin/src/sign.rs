//! What a plugin has going on that the user should see without asking, such as
//! a cursor that is kept on its screen. Whoever has a place for it shows it:
//! the taskbar does, on Start.

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_channel::{Receiver, Sender};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
  pub plugin: &'static str,
  /// The name of its glyph, known to those who show signs.
  pub glyph: &'static str,
  pub says: String,
}

#[derive(Default)]
struct Board {
  signs: Vec<Sign>,
  watchers: Vec<Sender<()>>,
}

static BOARD: Mutex<Board> = Mutex::new(Board {
  signs: Vec::new(),
  watchers: Vec::new(),
});

fn board() -> MutexGuard<'static, Board> {
  BOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Board {
  fn tell(&self) {
    for watcher in &self.watchers {
      // Told already, and not looked yet.
      let _ = watcher.try_send(());
    }
  }
}

/// The sign is there for as long as this is kept.
#[must_use]
pub struct Shown(Sign);

impl Sign {
  pub fn show(self) -> Shown {
    let mut board = board();
    board.signs.push(self.clone());
    board.tell();
    Shown(self)
  }

  #[must_use]
  pub fn all() -> Vec<Self> {
    board().signs.clone()
  }

  /// Hears of every change, for as long as it is kept.
  #[must_use]
  pub fn watch() -> Receiver<()> {
    let (tx, rx) = async_channel::bounded(1);
    board().watchers.push(tx);
    rx
  }

  /// Whether anybody shows signs.
  #[must_use]
  pub fn is_watched() -> bool {
    let mut board = board();
    board.watchers.retain(|w| !w.is_closed());
    !board.watchers.is_empty()
  }
}

impl Drop for Shown {
  fn drop(&mut self) {
    let mut board = board();
    if let Some(at) = board.signs.iter().position(|s| *s == self.0) {
      board.signs.remove(at);
    }
    board.tell();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_sign_is_there_while_it_is_kept() {
    assert!(!Sign::is_watched());
    let told = Sign::watch();
    assert!(Sign::is_watched());
    let sign = Sign {
      plugin: "one",
      glyph: "a",
      says: "It is on".into(),
    };
    let shown = sign.clone().show();
    assert_eq!(told.try_recv(), Ok(()));
    assert_eq!(Sign::all(), [sign]);
    drop(shown);
    assert_eq!(told.try_recv(), Ok(()));
    assert_eq!(Sign::all(), []);
    drop(told);
    assert!(!Sign::is_watched());
  }
}
