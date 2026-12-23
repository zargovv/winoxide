//! The time in a recording: it stands still while the recording is paused.
//! What comes from the screen and from the sound says when it was, by the
//! computer's clock, and often only some time later.

use editor_core::Us;

/// From one moment of the computer's clock to another, without a pause.
#[derive(Clone, Copy, Debug)]
struct Stretch {
  from: Us,
  /// None while it lasts.
  to: Option<Us>,
  /// The time in the recording at `from`.
  at: Us,
}

#[derive(Clone, Debug)]
pub struct Clock(Vec<Stretch>);

impl Clock {
  /// It starts now.
  #[must_use]
  pub fn new(now: Us) -> Self {
    Self(vec![Stretch {
      from: now,
      to: None,
      at: 0,
    }])
  }

  fn last(&self) -> Option<&Stretch> {
    self.0.last()
  }

  #[must_use]
  pub fn is_paused(&self) -> bool {
    self.last().is_none_or(|s| s.to.is_some())
  }

  /// Stops or goes on. Again is nothing new.
  pub fn pause(&mut self, on: bool, now: Us) {
    if on == self.is_paused() {
      return;
    }
    let at = self.long(now);
    if !on {
      self.0.push(Stretch {
        from: now,
        to: None,
        at,
      });
    } else if let Some(s) = self.0.last_mut() {
      s.to = Some(now.max(s.from));
    }
  }

  /// How long the recording is.
  #[must_use]
  pub fn long(&self, now: Us) -> Us {
    self
      .last()
      .map_or(0, |s| s.at + (s.to.unwrap_or(now) - s.from).max(0))
  }

  /// When in the recording a moment of the computer's clock was. None if it
  /// was before it, or in a pause.
  #[must_use]
  pub fn at(&self, moment: Us) -> Option<Us> {
    let within = |s: &&Stretch| s.from <= moment && s.to.is_none_or(|to| moment < to);
    let s = self.0.iter().rev().find(within)?;
    Some(s.at + moment - s.from)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn time_stands_still_in_a_pause() {
    let mut c = Clock::new(1_000);
    assert_eq!(c.long(1_500), 500);
    c.pause(true, 2_000);
    assert!(c.is_paused());
    assert_eq!(c.long(9_000), 1_000);
    c.pause(true, 3_000);
    c.pause(false, 10_000);
    assert_eq!(c.long(10_250), 1_250);
  }

  #[test]
  fn what_comes_late_is_put_where_it_was() {
    let mut c = Clock::new(1_000);
    c.pause(true, 2_000);
    c.pause(false, 10_000);
    assert_eq!(c.at(999), None);
    assert_eq!(c.at(1_800), Some(800));
    assert_eq!(c.at(5_000), None);
    assert_eq!(c.at(10_100), Some(1_100));
  }
}
