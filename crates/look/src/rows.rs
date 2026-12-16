//! How rows of a list answer and arrive.

use std::time::{Duration, Instant};

use gpui::{AnyElement, Hsla, IntoElement as _, ParentElement as _, Styled as _, div, px};
use lithe::{Host, Key, SpringCfg, layer, mix};

use crate::Theme;

/// Rows of a page that has just opened come in one after another. Once they
/// have, it costs nothing: rows that scroll into view are simply there.
#[derive(Default)]
pub struct Wave {
  count: usize,
  since: Option<Instant>,
}

impl Wave {
  const LASTS: Duration = Duration::from_millis(900);
  /// After these the rest come together, so that no one waits for them.
  const STEPS: usize = 14;

  pub fn begin(&mut self) {
    self.count += 1;
    self.since = Some(Instant::now());
  }

  /// `i` counts from the first row in view.
  pub fn carry<V: Host>(&self, host: &mut V, i: usize, el: AnyElement) -> AnyElement {
    if self.since.is_none_or(|s| s.elapsed() > Self::LASTS) {
      return el;
    }
    let a = host.motion().delayed_from(
      (Key::from(("wave", self.count)), i),
      0.0,
      1.0,
      SpringCfg::DEFAULT,
      0.018 * i.min(Self::STEPS) as f32,
    );
    layer(el)
      .offset(0.0, (1.0 - a) * 10.0)
      .opacity(a)
      .into_any_element()
  }
}

/// What lies under a row: it lights under the pointer, and more when chosen.
#[must_use]
pub fn row_fill(t: &Theme, chosen: f32, hover: f32) -> Hsla {
  let lit = Hsla {
    a: t.selected.a * (1.0 + 0.35 * hover),
    ..t.selected
  };
  mix(t.row.opacity(hover), lit, chosen)
}

/// The mark of the chosen row: one mark, which slides to the next row that
/// is chosen. `glide` is false when the row moved by itself; the mark then
/// stays on it.
pub fn marker<V: Host>(
  host: &mut V,
  t: &Theme,
  row: Option<f32>,
  height: f32,
  glide: bool,
) -> Option<AnyElement> {
  /// Farther than this it doesn't travel: that would only be a blur.
  const FAR: f32 = 480.0;
  const TALL: f32 = 16.0;
  let (at, shown) = (Key::new("marker"), Key::new("marker:shown"));
  let m = host.motion();
  let p = m.spring_from(
    shown,
    0.0,
    f32::from(u8::from(row.is_some())),
    SpringCfg::SNAPPY,
  );
  if p <= 0.002 && row.is_none() {
    m.forget(at);
    return None;
  }
  let y = match (row, m.value(at)) {
    (Some(y), Some(now)) if glide && (y - now).abs() < FAR => m.px(at, y, SpringCfg::DEFAULT),
    (Some(y), _) => {
      m.set(at, y);
      y
    }
    (None, now) => now?,
  };
  let top = y + (height - TALL) / 2.0;
  Some(
    layer(
      div()
        .absolute()
        .left_0()
        .top(px(top.round()))
        .w(px(3.))
        .h(px(TALL))
        .rounded_full()
        .bg(t.accent),
    )
    .offset(0.0, top - top.round())
    .scale(p.clamp(0.0, 1.1))
    .into_any_element(),
  )
}

/// A line that folds open or shut uncovers what is under it from the top.
/// `y` is a row's place, `end` where the uncovered part stops now: how much
/// of the row shows, from 0 to 1.
#[must_use]
pub fn uncovered(y: f32, height: f32, end: f32) -> f32 {
  ((end - y) / height).clamp(0.0, 1.0)
}

/// A row at its exact place, cut off at `end` while it is being uncovered.
#[must_use]
pub fn uncover(el: AnyElement, y: f32, height: f32, end: f32) -> AnyElement {
  let shows = uncovered(y, height, end);
  let row = div()
    .absolute()
    .top(px(y.round()))
    .left_0()
    .right_0()
    .h(px(height));
  let off = y - y.round();
  if shows >= 1.0 {
    return row.child(layer(el).offset(0.0, off)).into_any_element();
  }
  row
    .h(px((height * shows).ceil()))
    .overflow_hidden()
    .child(
      layer(div().h(px(height)).child(el))
        .offset(0.0, off - (1.0 - shows) * 6.0)
        .opacity(lithe::smooth(0.15, 1.0, shows)),
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
  use super::uncovered;

  #[test]
  fn rows_are_uncovered_from_the_top() {
    let shown = [0.0, 32.0, 64.0].map(|y| uncovered(y, 32.0, 48.0));
    assert!((shown[0] - 1.0).abs() < 1e-6);
    assert!((shown[1] - 0.5).abs() < 1e-6);
    assert!(shown[2].abs() < 1e-6);
  }
}
