//! Drawing with modifiers, as in drawing apps (all combinable, live):
//! `Shift` constrains (squares and circles, lines at 15° steps), `Alt`
//! draws from the centre, `Space` moves what is being drawn (the app shifts
//! the anchor), `Ctrl` snaps.

use crate::geom::{Grip, Pt, Rect};
use std::ops::{Add, Sub};

/// The modifiers held during a drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
  clippy::struct_excessive_bools,
  reason = "one flag per keyboard modifier"
)]
pub struct Mods {
  pub shift: bool,
  pub alt: bool,
  pub ctrl: bool,
  pub space: bool,
}

/// Lines snap to multiples of this angle with `Shift`.
pub const ANGLE_STEP: f32 = 15.0;

/// A box dragged from `anchor` to `cur`.
#[must_use]
pub fn drag_box(anchor: Pt, cur: Pt, mods: Mods) -> Rect {
  let mut d = cur.sub(anchor);
  if mods.shift {
    let s = d.x.abs().max(d.y.abs());
    d = Pt::new(s.copysign(d.x), s.copysign(d.y));
  }
  if mods.alt {
    Rect::from_corners(anchor.sub(d), anchor.add(d))
  } else {
    Rect::from_corners(anchor, anchor.add(d))
  }
}

/// A line dragged from `anchor` to `cur`: its two ends.
#[must_use]
pub fn drag_line(anchor: Pt, cur: Pt, mods: Mods) -> (Pt, Pt) {
  let mut d = cur.sub(anchor);
  if mods.shift {
    d = snap_angle(d, ANGLE_STEP);
  }
  if mods.alt {
    (anchor.sub(d), anchor.add(d))
  } else {
    (anchor, anchor.add(d))
  }
}

/// `v` turned to the nearest multiple of `step` degrees, keeping its
/// projection on that direction (so the end stays under the hand).
#[must_use]
pub fn snap_angle(v: Pt, step: f32) -> Pt {
  let len = v.len();
  if len < 1e-3 {
    return v;
  }
  let a = v.y.atan2(v.x);
  let s = step.to_radians();
  let snapped = (a / s).round() * s;
  let (sin, cos) = snapped.sin_cos();
  let along = v.x * cos + v.y * sin;
  Pt::new(cos * along, sin * along)
}

/// Resize `r` by its grip, honouring the modifiers: `Shift` keeps the
/// aspect ratio (corners), `Alt` resizes about the centre.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn drag_grip(r: &Rect, grip: Grip, dx: f32, dy: f32, mods: Mods) -> Rect {
  if grip == Grip::Inside {
    return r.translate(dx, dy);
  }
  if mods.alt {
    // Mirror the motion on the opposite side.
    // How far the dragged edges move outward; the opposite ones follow.
    let ex = match grip {
      Grip::W | Grip::NW | Grip::SW => -dx,
      Grip::E | Grip::NE | Grip::SE => dx,
      _ => 0.0,
    };
    let ey = match grip {
      Grip::N | Grip::NW | Grip::NE => -dy,
      Grip::S | Grip::SW | Grip::SE => dy,
      _ => 0.0,
    };
    let c = r.center();
    let (hw, hh) = ((r.w / 2.0 + ex).abs(), (r.h / 2.0 + ey).abs());
    let (hw, hh) = if mods.shift && grip.is_corner() && r.w > 0.0 && r.h > 0.0 {
      let k = (hw / (r.w / 2.0)).max(hh / (r.h / 2.0));
      (r.w / 2.0 * k, r.h / 2.0 * k)
    } else {
      (hw, hh)
    };
    return Rect::new(c.x - hw, c.y - hh, hw * 2.0, hh * 2.0);
  }
  let moved = grip.drag(r, dx, dy);
  if mods.shift && grip.is_corner() && r.w > 0.0 && r.h > 0.0 {
    let anchor = grip.anchor(r);
    let far = grip_far(&moved, anchor);
    let d = far.sub(anchor);
    let k = (d.x.abs() / r.w).max(d.y.abs() / r.h);
    let (w, h) = (r.w * k, r.h * k);
    return Rect::from_corners(
      anchor,
      Pt::new(anchor.x + w.copysign(d.x), anchor.y + h.copysign(d.y)),
    );
  }
  moved
}

/// The corner of `r` farthest from `anchor`.
fn grip_far(r: &Rect, anchor: Pt) -> Pt {
  let x = if (r.x - anchor.x).abs() > (r.right() - anchor.x).abs() {
    r.x
  } else {
    r.right()
  };
  let y = if (r.y - anchor.y).abs() > (r.bottom() - anchor.y).abs() {
    r.y
  } else {
    r.bottom()
  };
  Pt::new(x, y)
}

/// Guides a moving edge can snap to, per axis.
#[derive(Clone, Debug, Default)]
pub struct Snapper {
  xs: Vec<f32>,
  ys: Vec<f32>,
}

/// A snap that happened: the guide line to draw (axis, position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
  /// A vertical guide at x.
  X(f32),
  /// A horizontal guide at y.
  Y(f32),
}

impl Snapper {
  /// Add a rectangle's edges and centre lines.
  pub fn add_rect(&mut self, r: &Rect) {
    let c = r.center();
    self.xs.extend([r.x, c.x, r.right()]);
    self.ys.extend([r.y, c.y, r.bottom()]);
  }

  /// Add a single point (line ends, step centres).
  pub fn add_point(&mut self, p: Pt) {
    self.xs.push(p.x);
    self.ys.push(p.y);
  }

  fn nearest(list: &[f32], v: f32, tol: f32) -> Option<f32> {
    list
      .iter()
      .copied()
      .filter(|g| (g - v).abs() <= tol)
      .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
  }

  /// Snap a point (a corner being dragged): each axis independently.
  #[must_use]
  pub fn snap_point(&self, p: Pt, tol: f32) -> (Pt, Vec<Guide>) {
    let mut guides = Vec::new();
    let mut out = p;
    if let Some(x) = Self::nearest(&self.xs, p.x, tol) {
      out.x = x;
      guides.push(Guide::X(x));
    }
    if let Some(y) = Self::nearest(&self.ys, p.y, tol) {
      out.y = y;
      guides.push(Guide::Y(y));
    }
    (out, guides)
  }

  /// Snap a moving rectangle: the offset that brings its nearest edge or
  /// centre onto a guide, per axis.
  #[must_use]
  pub fn snap_rect(&self, r: &Rect, tol: f32) -> (f32, f32, Vec<Guide>) {
    let c = r.center();
    let best = |list: &[f32], vals: [f32; 3]| {
      vals
        .iter()
        .filter_map(|v| Self::nearest(list, *v, tol).map(|g| (g - v, g)))
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
    };
    let mut guides = Vec::new();
    let dx = best(&self.xs, [r.x, c.x, r.right()]).map_or(0.0, |(d, g)| {
      guides.push(Guide::X(g));
      d
    });
    let dy = best(&self.ys, [r.y, c.y, r.bottom()]).map_or(0.0, |(d, g)| {
      guides.push(Guide::Y(g));
      d
    });
    (dx, dy, guides)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const NONE: Mods = Mods {
    shift: false,
    alt: false,
    ctrl: false,
    space: false,
  };

  #[test]
  fn shift_squares_and_alt_centres_and_both_combine() {
    let a = Pt::new(100.0, 100.0);
    let c = Pt::new(130.0, 80.0);
    assert_eq!(drag_box(a, c, NONE), Rect::new(100.0, 80.0, 30.0, 20.0));
    assert_eq!(
      drag_box(
        a,
        c,
        Mods {
          shift: true,
          ..NONE
        }
      ),
      Rect::new(100.0, 70.0, 30.0, 30.0)
    );
    assert_eq!(
      drag_box(a, c, Mods { alt: true, ..NONE }),
      Rect::new(70.0, 80.0, 60.0, 40.0)
    );
    assert_eq!(
      drag_box(
        a,
        c,
        Mods {
          alt: true,
          shift: true,
          ..NONE
        }
      ),
      Rect::new(70.0, 70.0, 60.0, 60.0)
    );
  }

  #[test]
  fn lines_snap_to_fifteen_degrees_keeping_the_projection() {
    let (_, b) = drag_line(
      Pt::new(0.0, 0.0),
      Pt::new(100.0, 8.0),
      Mods {
        shift: true,
        ..NONE
      },
    );
    assert!((b.y).abs() < 1e-3 && (b.x - 100.0).abs() < 1e-3);
    let v = snap_angle(Pt::new(100.0, 95.0), 15.0);
    assert!((v.x - v.y).abs() < 1e-3, "45°");
    let (a, b) = drag_line(
      Pt::new(10.0, 10.0),
      Pt::new(20.0, 10.0),
      Mods { alt: true, ..NONE },
    );
    assert_eq!((a, b), (Pt::new(0.0, 10.0), Pt::new(20.0, 10.0)));
  }

  #[test]
  fn grips_keep_the_ratio_with_shift_and_mirror_with_alt() {
    let r = Rect::new(0.0, 0.0, 200.0, 100.0);
    let k = drag_grip(
      &r,
      Grip::SE,
      100.0,
      0.0,
      Mods {
        shift: true,
        ..NONE
      },
    );
    assert_eq!(k, Rect::new(0.0, 0.0, 300.0, 150.0));
    let m = drag_grip(&r, Grip::E, 20.0, 0.0, Mods { alt: true, ..NONE });
    assert_eq!(m, Rect::new(-20.0, 0.0, 240.0, 100.0));
    let n = drag_grip(&r, Grip::NW, 10.0, 10.0, Mods { alt: true, ..NONE });
    assert_eq!(n, Rect::new(10.0, 10.0, 180.0, 80.0));
  }

  #[test]
  fn snapping_picks_the_nearest_guide_per_axis() {
    let mut s = Snapper::default();
    s.add_rect(&Rect::new(0.0, 0.0, 100.0, 100.0));
    let (dx, dy, g) = s.snap_rect(&Rect::new(103.0, 47.0, 20.0, 10.0), 6.0);
    assert_eq!((dx, dy), (-3.0, -2.0));
    assert_eq!(g, vec![Guide::X(100.0), Guide::Y(50.0)]);
    let (p, _) = s.snap_point(Pt::new(52.0, 200.0), 6.0);
    assert_eq!(p, Pt::new(50.0, 200.0));
  }
}
