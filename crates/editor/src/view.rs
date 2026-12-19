//! Where the timeline looks: which time is at its left edge, and how many
//! pixels a second takes.

use editor_core::{SECOND, Us};

/// So close, in pixels, an edge is caught or a clip snaps.
pub const NEAR: f32 = 8.0;
/// The closest a second may be drawn, and the farthest.
const WIDEST: f32 = 2400.0;
const NARROWEST: f32 = 0.02;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
  /// The time at the left edge, in seconds.
  pub left: f64,
  /// Pixels a second.
  pub scale: f32,
}

impl Default for View {
  fn default() -> Self {
    Self {
      left: 0.0,
      scale: 60.0,
    }
  }
}

#[must_use]
pub fn seconds(at: Us) -> f64 {
  at as f64 / SECOND as f64
}

#[must_use]
pub fn us(seconds: f64) -> Us {
  (seconds * SECOND as f64).round() as Us
}

impl View {
  /// Where a time is, from the left edge.
  #[must_use]
  pub fn x(&self, at: Us) -> f32 {
    ((seconds(at) - self.left) * f64::from(self.scale)) as f32
  }

  /// The time at so far from the left edge.
  #[must_use]
  pub fn at(&self, x: f32) -> Us {
    us(self.left + f64::from(x) / f64::from(self.scale))
  }

  /// Time for so many pixels.
  #[must_use]
  pub fn span(&self, pixels: f32) -> Us {
    us(f64::from(pixels) / f64::from(self.scale))
  }

  /// Closer by `by` (more than 1) or farther, keeping the time at `x` where
  /// it is.
  pub fn zoom(&mut self, by: f32, x: f32) {
    let held = self.left + f64::from(x) / f64::from(self.scale);
    self.scale = (self.scale * by).clamp(NARROWEST, WIDEST);
    self.left = (held - f64::from(x) / f64::from(self.scale)).max(0.0);
  }

  /// How far `self`, as shown, is behind `goal`, where the view is going:
  /// the time at `anchor` pixels from the left, in pixels of the goal, and
  /// the scale, as the log of their ratio. Springs that take these to 0 zoom
  /// about the anchor without it ever moving.
  #[must_use]
  pub fn lags(&self, goal: &View, anchor: f32) -> (f32, f32) {
    let under = |v: &View| v.left + f64::from(anchor) / f64::from(v.scale);
    let along = (under(self) - under(goal)) * f64::from(goal.scale);
    (along as f32, (self.scale / goal.scale).ln())
  }

  /// What is shown, so far behind `self`, the goal ([`View::lags`]).
  #[must_use]
  pub fn lagging(&self, anchor: f32, (along, zoom): (f32, f32)) -> View {
    let scale = (self.scale * zoom.exp()).clamp(NARROWEST * 0.5, WIDEST * 2.0);
    let under = self.left + f64::from(anchor + along) / f64::from(self.scale);
    View {
      left: (under - f64::from(anchor) / f64::from(scale)).max(0.0),
      scale,
    }
  }

  /// Moves along by so many pixels.
  pub fn slide(&mut self, pixels: f32) {
    self.left = (self.left + f64::from(pixels) / f64::from(self.scale)).max(0.0);
  }

  /// All of `length` in `width`, with a little room after it.
  pub fn fit(&mut self, length: Us, width: f32) {
    let length = seconds(length).max(1.0);
    self.scale = ((width * 0.92) / length as f32).clamp(NARROWEST, WIDEST);
    self.left = 0.0;
  }

  /// Keeps `at` in sight, moving by pages as playing does.
  pub fn follow(&mut self, at: Us, width: f32) {
    let x = self.x(at);
    if x < 0.0 || x > width * 0.95 {
      self.left = (seconds(at) - f64::from(width * 0.1 / self.scale)).max(0.0);
    }
  }

  /// The step between marks on the ruler, in seconds, and how many small
  /// ticks go between them, so marks are at least 80 pixels apart.
  #[must_use]
  pub fn marks(&self) -> (f64, u32) {
    const STEPS: [(f64, u32); 15] = [
      (0.1, 2),
      (0.25, 5),
      (0.5, 5),
      (1.0, 4),
      (2.0, 4),
      (5.0, 5),
      (10.0, 5),
      (15.0, 3),
      (30.0, 6),
      (60.0, 4),
      (120.0, 4),
      (300.0, 5),
      (600.0, 5),
      (1800.0, 6),
      (3600.0, 4),
    ];
    let wanted = 80.0 / f64::from(self.scale);
    STEPS
      .into_iter()
      .find(|(s, _)| *s >= wanted)
      .unwrap_or((7200.0, 4))
  }
}

/// A time as it is read: minutes and seconds, with tenths and hundredths
/// when `fine`, and hours when there are any.
#[must_use]
pub fn clock(at: Us, fine: bool) -> String {
  let at = at.max(0);
  let hundredths = at / (SECOND / 100);
  let (h, m, s, c) = (
    hundredths / 360_000,
    hundredths / 6000 % 60,
    hundredths / 100 % 60,
    hundredths % 100,
  );
  let whole = if h > 0 {
    format!("{h}:{m:02}:{s:02}")
  } else {
    format!("{m}:{s:02}")
  };
  if fine {
    format!("{whole}.{c:02}")
  } else {
    whole
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn times_and_places_go_both_ways() {
    let v = View {
      left: 2.0,
      scale: 100.0,
    };
    assert!((v.x(3 * SECOND) - 100.0).abs() < 1e-3);
    assert_eq!(v.at(100.0), 3 * SECOND);
    assert_eq!(v.span(50.0), SECOND / 2);
  }

  #[test]
  fn a_view_on_its_way_keeps_the_time_under_the_pointer() {
    let shown = View {
      left: 12.0,
      scale: 40.0,
    };
    let mut goal = shown;
    goal.zoom(4.0, 300.0);
    let lags = shown.lags(&goal, 300.0);
    let back = goal.lagging(300.0, lags);
    assert!((back.left - shown.left).abs() < 1e-4 && (back.scale - shown.scale).abs() < 1e-3);
    // However far along the zoom is, the time at the pointer stays.
    for share in [0.0, 0.3, 0.7, 1.0] {
      let now = goal.lagging(300.0, (lags.0 * (1.0 - share), lags.1 * (1.0 - share)));
      assert!((now.at(300.0) - shown.at(300.0)).abs() < 2_000, "{share}");
    }
    assert_eq!(goal.lagging(300.0, (0.0, 0.0)), goal);
  }

  #[test]
  fn zoom_keeps_the_time_under_the_pointer() {
    let mut v = View {
      left: 10.0,
      scale: 50.0,
    };
    let under = v.at(200.0);
    v.zoom(2.0, 200.0);
    assert_eq!(v.scale, 100.0);
    assert!((v.at(200.0) - under).abs() < 10);
    // Never before the start.
    v.zoom(0.01, 600.0);
    assert!(v.left >= 0.0);
  }

  #[test]
  fn marks_are_far_enough_apart() {
    for scale in [0.05, 1.0, 13.0, 60.0, 400.0, 2400.0] {
      let v = View { left: 0.0, scale };
      let (step, _) = v.marks();
      assert!(step * f64::from(scale) >= 80.0 || step >= 3600.0, "{scale}");
    }
  }

  #[test]
  fn clocks_read_as_usual() {
    assert_eq!(clock(0, false), "0:00");
    assert_eq!(clock(83 * SECOND + SECOND / 4, true), "1:23.25");
    assert_eq!(clock(3 * 3600 * SECOND + 5 * SECOND, false), "3:00:05");
  }

  #[test]
  fn playing_keeps_the_playhead_in_sight() {
    let mut v = View::default();
    v.follow(100 * SECOND, 600.0);
    let x = v.x(100 * SECOND);
    assert!((0.0..600.0).contains(&x), "{x}");
  }
}
