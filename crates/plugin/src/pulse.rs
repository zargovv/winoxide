//! Whether a plugin's thread still answers.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// As long as a busy thread may take. Then it counts as stuck.
pub const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub struct Pulse(Arc<Mutex<Option<Instant>>>);

impl Pulse {
  fn asked(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// The thread is asked to answer. False if it still owes an answer: one
  /// that is stuck isn't sent more and more.
  pub fn ask(&self) -> bool {
    let mut asked = self.asked();
    let first = asked.is_none();
    asked.get_or_insert_with(Instant::now);
    first
  }

  pub fn answer(&self) {
    *self.asked() = None;
  }

  pub fn is_stuck(&self) -> bool {
    self.asked().is_some_and(|at| at.elapsed() >= PATIENCE)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_long_silence_is_being_stuck() {
    let pulse = Pulse::default();
    assert!(!pulse.is_stuck(), "nobody asked");
    assert!(pulse.ask());
    assert!(!pulse.is_stuck(), "it may be busy");
    let long_ago = Instant::now().checked_sub(PATIENCE);
    *pulse.asked() = Some(long_ago.expect("the machine runs longer"));
    assert!(!pulse.ask(), "the first question still stands");
    assert!(pulse.is_stuck());
    pulse.answer();
    assert!(!pulse.is_stuck());
  }
}
