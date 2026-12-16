//! The last minute of a figure.

use std::collections::VecDeque;

/// Samples kept: one a second for a minute.
pub const LENGTH: usize = 60;

#[derive(Clone, Debug, Default)]
pub struct History(VecDeque<f32>);

impl History {
  pub fn push(&mut self, value: f32) {
    // One more, for the edge it leaves by while the graph runs on.
    if self.0.len() > LENGTH {
      self.0.pop_front();
    }
    self
      .0
      .push_back(if value.is_finite() { value } else { 0.0 });
  }

  #[must_use]
  pub fn latest(&self) -> f32 {
    self.0.back().copied().unwrap_or(0.0)
  }

  #[must_use]
  pub fn peak(&self) -> f32 {
    self.0.iter().copied().fold(0.0, f32::max)
  }

  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  /// What it shows while it is still `behind` the latest sample.
  #[must_use]
  pub fn passing(&self, behind: f32) -> f32 {
    let latest = self.latest();
    let before = self.0.iter().rev().nth(1).copied().unwrap_or(latest);
    latest + (before - latest) * behind.clamp(0.0, 1.0)
  }

  /// Points as (x, y) shares of a graph whose top is `full`. The newest is at
  /// the right edge, or `behind` samples beyond it.
  #[must_use]
  pub fn points(&self, full: f32, behind: f32) -> Vec<(f32, f32)> {
    let full = full.max(f32::MIN_POSITIVE);
    let first = LENGTH as f32 - self.0.len() as f32 + behind;
    self
      .0
      .iter()
      .enumerate()
      .map(|(i, v)| {
        (
          (first + i as f32) / (LENGTH - 1) as f32,
          (v / full).clamp(0.0, 1.0),
        )
      })
      .collect()
  }
}

/// A round top for a graph of byte rates: the next 1, 2 or 5 × 10ⁿ.
#[must_use]
pub fn round_top(peak: f32) -> f32 {
  let floor = 100_000.0f32;
  let mut step = floor;
  loop {
    for m in [1.0, 2.0, 5.0] {
      if peak <= step * m {
        return step * m;
      }
    }
    step *= 10.0;
    if !step.is_finite() {
      return peak;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn keeps_a_minute_with_the_newest_at_the_edge() {
    let mut h = History::default();
    for i in 0..70 {
      h.push(i as f32);
    }
    for behind in [0.0, 0.4, 1.0] {
      let points = h.points(100.0, behind);
      let step = 1.0 / (LENGTH - 1) as f32;
      assert!((points[points.len() - 1].0 - 1.0 - behind * step).abs() < 1e-5);
      assert!(points[0].0 <= 1e-5, "no gap at the far edge: {behind}");
    }
    assert!((h.passing(1.0) - 68.0).abs() < 1e-5 && (h.passing(0.25) - 68.75).abs() < 1e-5);
    assert!((h.latest() - 69.0).abs() < 1e-6);
    assert!((h.peak() - 69.0).abs() < 1e-6);
  }

  #[test]
  fn tops_are_round() {
    assert!((round_top(0.0) - 100_000.0).abs() < 1.0);
    assert!((round_top(130_000.0) - 200_000.0).abs() < 1.0);
    assert!((round_top(3_000_000.0) - 5_000_000.0).abs() < 1.0);
  }
}
