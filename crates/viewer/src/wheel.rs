//! The wheel goes through the folder: a notch is a file.

use std::time::{Duration, Instant};

/// A notch, in the lines Windows gives for one unless the user set others.
const NOTCH: f32 = 3.0;
/// After so long it is another turn.
const RESTS: Duration = Duration::from_millis(250);
/// One swipe over a touchpad goes on for a while, and is one file after
/// another, not all of them.
const APART: Duration = Duration::from_millis(220);

/// Adds up what comes in parts, from wheels without notches and touchpads.
#[derive(Debug, Default)]
pub struct Wheel {
  turned: f32,
  last: Option<Instant>,
  went: Option<Instant>,
}

impl Wheel {
  /// How many files on, or back if less than 0. `lines` are more than 0 away
  /// from the user, or to the left, as Windows has it.
  pub fn turn(&mut self, lines: f32, smooth: bool, now: Instant) -> isize {
    let since = |at: Option<Instant>| at.map(|at| now.duration_since(at));
    let goes_on = since(self.last).is_some_and(|t| t < RESTS);
    self.last = Some(now);
    if !goes_on || self.turned * lines < 0.0 {
      self.turned = 0.0;
    }
    if smooth && since(self.went).is_some_and(|t| t < APART) {
      return 0;
    }
    self.turned += lines;
    // A whole notch is one file, however many lines the user made of it.
    let notch = !smooth && lines.abs() >= 1.0;
    if !notch && self.turned.abs() < NOTCH {
      return 0;
    }
    let by = if self.turned > 0.0 { -1 } else { 1 };
    self.turned = 0.0;
    self.went = Some(now);
    by
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn at(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
  }

  #[test]
  fn a_notch_is_a_file() {
    let (mut w, t) = (Wheel::default(), Instant::now());
    assert_eq!(w.turn(-3.0, false, t), 1, "toward the user: on");
    assert_eq!(w.turn(-3.0, false, at(t, 20)), 1, "as fast as it is turned");
    assert_eq!(w.turn(3.0, false, at(t, 40)), -1);
    assert_eq!(w.turn(-1.0, false, at(t, 60)), 1, "one line for a notch");
    assert_eq!(w.turn(0.0, false, at(t, 80)), 0);
  }

  #[test]
  fn parts_of_one_add_up() {
    let (mut w, t) = (Wheel::default(), Instant::now());
    let all: Vec<isize> = (0..8)
      .map(|i| w.turn(-0.375, false, at(t, i * 10)))
      .collect();
    assert_eq!(all, [0, 0, 0, 0, 0, 0, 0, 1]);
    // What was left of a turn long ago doesn't count, nor one the other way.
    assert_eq!(w.turn(-2.0, true, at(t, 1000)), 0);
    assert_eq!(w.turn(-2.0, true, at(t, 2000)), 0);
    assert_eq!(w.turn(2.0, true, at(t, 2010)), 0);
  }

  #[test]
  fn a_swipe_is_not_the_whole_folder() {
    let (mut w, t) = (Wheel::default(), Instant::now());
    let gone = (0..60).map(|i| w.turn(-1.5, true, at(t, i * 10)));
    let gone: isize = gone.sum();
    assert!((2..=3).contains(&gone), "{gone}");
  }
}
