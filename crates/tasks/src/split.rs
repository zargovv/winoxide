//! The large graph, whole or in a part for each processor. There is one
//! graph in both: whole, the parts lie edge to edge and each shows its piece
//! of the curve. Apart, each has drawn the curve together into its own.

use gpui::{
  BorderStyle, Bounds, ContentMask, Corners, Hsla, IntoElement, Pixels, Styled as _, Window,
  canvas, point, px, quad, size, transparent_black,
};
use lithe::{Motion, SpringCfg, lerp, lerp_bounds};

use crate::app::Resource;
use crate::graph::{GraphStyle, draw};

type Curve = Vec<(f32, f32)>;

/// Heavy, and without a bounce: the parts would run into each other.
const PART: SpringCfg = SpringCfg::new(0.55, 1.0);
/// What a part's spring goes to: far enough that its precision is below a
/// pixel across a screen.
const APART: f32 = 4000.0;
/// From the first part to leave to the last, in seconds.
const RIPPLE: f32 = 0.14;
const FLOW: SpringCfg = SpringCfg::new(0.5, 1.0);
const GAP: f32 = 5.0;
const RADIUS: f32 = 8.0;
const PART_RADIUS: f32 = 5.0;

/// The curve in the large graph. When another resource is chosen it flows
/// from what it was into that one's.
#[derive(Default)]
pub struct Flow {
  of: Option<Resource>,
  last: Curve,
  /// How far off the new curve the old one was, along the graph.
  off: Curve,
}

impl Flow {
  pub fn step(&mut self, m: &mut Motion, of: &Resource, mut curve: Curve) -> Curve {
    const KEY: lithe::Key = lithe::Key::new("flow");
    if self.of.as_ref() != Some(of) {
      if self.of.is_some() {
        self.off = curve
          .iter()
          .map(|&(x, y)| (x, height(&self.last, x) - y))
          .collect();
        m.forget(KEY);
      }
      self.of = Some(of.clone());
    }
    if !self.off.is_empty() {
      let left = m.spring_from(KEY, 1.0, 0.0, FLOW);
      if left.abs() < 0.001 {
        self.off.clear();
      }
      for (x, y) in &mut curve {
        *y = (*y + height(&self.off, *x) * left).clamp(0.0, 1.0);
      }
    }
    self.last.clone_from(&curve);
    curve
  }
}

/// How high a curve is at `x`.
fn height(curve: &[(f32, f32)], x: f32) -> f32 {
  let after = curve.partition_point(|p| p.0 < x);
  match (after.checked_sub(1).map(|i| curve[i]), curve.get(after)) {
    (Some(a), Some(b)) => lerp(a.1, b.1, (x - a.0) / (b.0 - a.0).max(f32::EPSILON)),
    (Some(p), None) => p.1,
    (None, Some(p)) => p.1,
    (None, None) => 0.0,
  }
}

/// Columns that make a grid of `n` cells about twice as wide as it is tall.
fn columns(n: usize) -> usize {
  ((n as f32 * 2.0).sqrt().round() as usize).clamp(1, n.max(1))
}

/// How far apart each of `n` parts is now, 0 to 1. They leave from the top
/// left and come back in reverse, so none ever runs over another.
pub fn parting(m: &mut Motion, n: usize, apart: bool) -> Vec<f32> {
  let columns = columns(n);
  let last = (n.div_ceil(columns) + columns).saturating_sub(2);
  // Parts on the same diagonal move as one.
  let steps: Vec<f32> = (0..=last)
    .map(|d| {
      let turn = if apart { d } else { last - d };
      let delay = RIPPLE * turn as f32 / last.max(1) as f32;
      let target = if apart { APART } else { 0.0 };
      m.delayed(("part", d), target, PART, delay) / APART
    })
    .collect();
  (0..n)
    .map(|i| steps[i / columns + i % columns].clamp(0.0, 1.0))
    .collect()
}

/// Where part `i` of `n` lies in the whole graph, and where when apart.
fn places(b: Bounds<Pixels>, i: usize, n: usize) -> (Bounds<Pixels>, Bounds<Pixels>) {
  let columns = columns(n);
  let rows = n.div_ceil(columns);
  let (row, column) = (i / columns, i % columns);
  // The parts of a last row that isn't full share all of it while whole.
  let across = columns.min(n - row * columns);
  let cell = |of: usize, gap: f32| {
    let one = size(
      (b.size.width - px(gap) * (of - 1) as f32) / of as f32,
      (b.size.height - px(gap) * (rows - 1) as f32) / rows as f32,
    );
    let corner = point(
      (one.width + px(gap)) * column as f32,
      (one.height + px(gap)) * row as f32,
    );
    Bounds::new(b.origin + corner, one)
  };
  (cell(across, 0.0), cell(columns, GAP))
}

pub struct Part {
  /// 0 in the whole graph, 1 apart.
  pub apart: f32,
  pub curve: Curve,
  pub fill: Hsla,
}

/// The whole curve on its way to a part's own. Both end at the latest
/// sample.
fn between(whole: &[(f32, f32)], own: &[(f32, f32)], t: f32) -> Curve {
  let n = whole.len().min(own.len());
  whole[whole.len() - n..]
    .iter()
    .zip(&own[own.len() - n..])
    .map(|(a, b)| (lerp(a.0, b.0, t), lerp(a.1, b.1, t)))
    .collect()
}

fn frame(b: Bounds<Pixels>, corners: Corners<Pixels>, fill: Hsla, line: Hsla, window: &mut Window) {
  window.paint_quad(quad(b, corners, fill, px(1.), line, BorderStyle::Solid));
}

/// Draws the whole graph and its parts. `whole` is the style of the graph,
/// `small` that of a part.
pub fn split(
  curve: Curve,
  parts: Vec<Part>,
  whole: GraphStyle,
  small: GraphStyle,
  line: Hsla,
) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |b, (), window, _| {
      let inner = b.inset(px(1.));
      let n = parts.len();
      let apart = parts.iter().map(|p| p.apart).sum::<f32>() / n.max(1) as f32;
      if apart < 1.0 {
        let line = line.opacity(1.0 - apart);
        let corners = Corners::all(px(RADIUS));
        frame(b, corners, transparent_black(), line, window);
      }
      if apart <= 0.0 {
        let mask = Some(ContentMask { bounds: inner });
        window.with_content_mask(mask, |window| draw(inner, &curve, whole, window));
        return;
      }
      for (i, part) in parts.iter().enumerate() {
        let t = part.apart;
        let (from, to) = places(b, i, n);
        let at = lerp_bounds(from, to, t);
        let corners = Corners::all(px(PART_RADIUS * t));
        frame(at, corners, part.fill.opacity(t), line.opacity(t), window);
        let mask = lerp_bounds(from.intersect(&inner), to.inset(px(1.)), t);
        let style = GraphStyle {
          // Gone before its lines are crowded.
          grid: whole.grid.opacity((1.0 - t * 1.6).max(0.0)),
          width: lerp(whole.width, small.width, t),
          ..whole
        };
        let drawn = lerp_bounds(inner, to.inset(px(1.)), t);
        let curve = between(&curve, &part.curve, t);
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
          draw(drawn, &curve, style, window);
        });
      }
    },
  )
  .size_full()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn near(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() < 0.01
  }

  #[test]
  fn processors_fill_a_wide_grid() {
    assert_eq!(columns(0), 1);
    assert_eq!(columns(1), 1);
    assert_eq!(columns(8), 4);
    assert_eq!(columns(32), 8);
  }

  #[test]
  fn parts_cover_the_whole_graph_and_stay_in_it() {
    let b = Bounds::new(point(px(10.), px(20.)), size(px(800.), px(400.)));
    for n in [1, 2, 6, 12, 20, 32] {
      let area: f32 = (0..n)
        .map(|i| {
          let (from, to) = places(b, i, n);
          assert!(to.right() <= b.right() + px(0.01) && to.bottom() <= b.bottom() + px(0.01));
          f32::from(from.size.width) * f32::from(from.size.height)
        })
        .sum();
      assert!((area - 800.0 * 400.0).abs() < 1.0, "{n} parts");
      let (from, to) = places(b, 0, n);
      assert!(near(from.left(), to.left()) && near(from.top(), to.top()));
    }
  }

  #[test]
  fn a_curve_flows_from_where_the_last_one_was() {
    let mut m = Motion::new();
    let mut flow = Flow::default();
    m.begin_frame();
    let low = vec![(0.0, 0.2), (1.0, 0.2)];
    assert_eq!(flow.step(&mut m, &Resource::Cpu, low.clone()), low);
    let high = vec![(0.1, 0.9), (1.1, 0.9)];
    let first = flow.step(&mut m, &Resource::Memory, high);
    assert!(first.iter().all(|p| (p.1 - 0.2).abs() < 0.05));
  }

  #[test]
  fn a_height_between_points_is_between_theirs() {
    let curve = [(0.0, 0.0), (1.0, 1.0)];
    assert!((height(&curve, 0.25) - 0.25).abs() < 1e-6);
    assert!((height(&curve, 3.0) - 1.0).abs() < 1e-6);
    assert!(height(&[], 0.5).abs() < 1e-6);
  }
}
