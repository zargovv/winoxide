//! Geometry in capture space: physical pixels of the virtual desktop (the
//! origin is the primary monitor's top-left; other monitors may sit at
//! negative coordinates).

use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

/// A point in capture space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pt {
  pub x: f32,
  pub y: f32,
}

impl Sub for Pt {
  type Output = Pt;

  fn sub(self, o: Pt) -> Pt {
    Pt::new(self.x - o.x, self.y - o.y)
  }
}

impl Add for Pt {
  type Output = Pt;

  fn add(self, o: Pt) -> Pt {
    Pt::new(self.x + o.x, self.y + o.y)
  }
}

impl Pt {
  #[must_use]
  pub const fn new(x: f32, y: f32) -> Self {
    Self { x, y }
  }

  #[must_use]
  pub fn scale(self, k: f32) -> Pt {
    Pt::new(self.x * k, self.y * k)
  }

  #[must_use]
  pub fn len(self) -> f32 {
    self.x.hypot(self.y)
  }

  #[must_use]
  pub fn dist(self, o: Pt) -> f32 {
    self.sub(o).len()
  }

  /// Angle in degrees, 0 = right, counter-clockwise positive (screen y down).
  #[must_use]
  pub fn angle_deg(self) -> f32 {
    (-self.y).atan2(self.x).to_degrees()
  }
}

/// An axis-aligned rectangle in capture space. Width and height are kept
/// non-negative by the constructors; `from_corners` normalises.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
  pub x: f32,
  pub y: f32,
  pub w: f32,
  pub h: f32,
}

impl Rect {
  #[must_use]
  pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
    Self { x, y, w, h }
  }

  /// The rectangle spanned by two corners, in any order.
  #[must_use]
  pub fn from_corners(a: Pt, b: Pt) -> Self {
    Self {
      x: a.x.min(b.x),
      y: a.y.min(b.y),
      w: (a.x - b.x).abs(),
      h: (a.y - b.y).abs(),
    }
  }

  #[must_use]
  pub fn right(&self) -> f32 {
    self.x + self.w
  }

  #[must_use]
  pub fn bottom(&self) -> f32 {
    self.y + self.h
  }

  #[must_use]
  pub fn center(&self) -> Pt {
    Pt::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
  }

  #[must_use]
  pub fn origin(&self) -> Pt {
    Pt::new(self.x, self.y)
  }

  #[must_use]
  pub fn area(&self) -> f32 {
    self.w * self.h
  }

  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.w < 1.0 || self.h < 1.0
  }

  #[must_use]
  pub fn contains(&self, p: Pt) -> bool {
    p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
  }

  /// Whether `o` lies entirely inside (edges may touch).
  #[must_use]
  pub fn contains_rect(&self, o: &Rect) -> bool {
    o.x >= self.x - 0.5
      && o.y >= self.y - 0.5
      && o.right() <= self.right() + 0.5
      && o.bottom() <= self.bottom() + 0.5
  }

  #[must_use]
  #[expect(
    clippy::many_single_char_names,
    reason = "geometry reads best as x, y, w, h"
  )]
  pub fn intersect(&self, o: &Rect) -> Option<Rect> {
    let x = self.x.max(o.x);
    let y = self.y.max(o.y);
    let r = self.right().min(o.right());
    let b = self.bottom().min(o.bottom());
    (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
  }

  #[must_use]
  pub fn union(&self, o: &Rect) -> Rect {
    let x = self.x.min(o.x);
    let y = self.y.min(o.y);
    Rect::new(
      x,
      y,
      self.right().max(o.right()) - x,
      self.bottom().max(o.bottom()) - y,
    )
  }

  /// Moved to lie within `room`; where it is larger than that, cut off.
  #[must_use]
  pub fn held_in(&self, room: &Rect) -> Rect {
    let (w, h) = (self.w.min(room.w), self.h.min(room.h));
    let x = self.x.min(room.right() - w).max(room.x);
    let y = self.y.min(room.bottom() - h).max(room.y);
    Rect::new(x, y, w, h)
  }

  #[must_use]
  pub fn inset(&self, d: f32) -> Rect {
    Rect::new(
      self.x + d,
      self.y + d,
      (self.w - 2.0 * d).max(0.0),
      (self.h - 2.0 * d).max(0.0),
    )
  }

  #[must_use]
  pub fn translate(&self, dx: f32, dy: f32) -> Rect {
    Rect::new(self.x + dx, self.y + dy, self.w, self.h)
  }

  /// Snapped outward to whole pixels (what a capture of it contains).
  #[must_use]
  pub fn round_out(&self) -> Rect {
    let x = self.x.floor();
    let y = self.y.floor();
    Rect::new(x, y, self.right().ceil() - x, self.bottom().ceil() - y)
  }

  /// Snapped to the nearest whole pixels.
  #[must_use]
  pub fn round(&self) -> Rect {
    let x = self.x.round();
    let y = self.y.round();
    Rect::new(x, y, self.right().round() - x, self.bottom().round() - y)
  }

  /// Moved (not resized) so that it lies inside `bounds` where it fits.
  #[must_use]
  pub fn clamp_into(&self, bounds: &Rect) -> Rect {
    let x = self
      .x
      .clamp(bounds.x, (bounds.right() - self.w).max(bounds.x));
    let y = self
      .y
      .clamp(bounds.y, (bounds.bottom() - self.h).max(bounds.y));
    Rect::new(x, y, self.w, self.h)
  }

  /// Nearly the same rectangle (each edge within `tol`).
  #[must_use]
  pub fn near(&self, o: &Rect, tol: f32) -> bool {
    (self.x - o.x).abs() <= tol
      && (self.y - o.y).abs() <= tol
      && (self.right() - o.right()).abs() <= tol
      && (self.bottom() - o.bottom()).abs() <= tol
  }
}

/// One of the eight resize handles of a rectangle, or its inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grip {
  N,
  S,
  E,
  W,
  NE,
  NW,
  SE,
  SW,
  Inside,
}

impl Grip {
  /// The grip of `r` under `p`, with `tol` capture px of reach around edges.
  /// Corners win over edges; small rectangles keep a usable inside.
  #[must_use]
  pub fn at(r: &Rect, p: Pt, tol: f32) -> Option<Grip> {
    let outer = Rect::new(r.x - tol, r.y - tol, r.w + 2.0 * tol, r.h + 2.0 * tol);
    if !outer.contains(p) {
      return None;
    }
    // Outside, edges reach `tol`; inside, the reach shrinks on small frames
    // so the inside stays grabbable.
    let t = tol.min(r.w / 4.0).min(r.h / 4.0).max(2.0);
    let near_l = p.x <= r.x + t;
    let near_r = p.x >= r.right() - t;
    let near_t = p.y <= r.y + t;
    let near_b = p.y >= r.bottom() - t;
    Some(match (near_l, near_r, near_t, near_b) {
      (true, _, true, _) => Grip::NW,
      (_, true, true, _) => Grip::NE,
      (true, _, _, true) => Grip::SW,
      (_, true, _, true) => Grip::SE,
      (true, ..) => Grip::W,
      (_, true, ..) => Grip::E,
      (_, _, true, _) => Grip::N,
      (_, _, _, true) => Grip::S,
      _ if r.contains(p) => Grip::Inside,
      _ => return None,
    })
  }

  /// `r` with this grip dragged by `(dx, dy)`. Edges may cross: the result
  /// is normalised, so dragging a left edge past the right one flips it.
  #[must_use]
  pub fn drag(self, r: &Rect, dx: f32, dy: f32) -> Rect {
    let (mut l, mut t, mut rr, mut b) = (r.x, r.y, r.right(), r.bottom());
    match self {
      Grip::Inside => return r.translate(dx, dy),
      Grip::N => t += dy,
      Grip::S => b += dy,
      Grip::W => l += dx,
      Grip::E => rr += dx,
      Grip::NW => {
        l += dx;
        t += dy;
      }
      Grip::NE => {
        rr += dx;
        t += dy;
      }
      Grip::SW => {
        l += dx;
        b += dy;
      }
      Grip::SE => {
        rr += dx;
        b += dy;
      }
    }
    Rect::from_corners(Pt::new(l, t), Pt::new(rr, b))
  }

  /// The fixed corner opposite to this grip (for constrained resizing).
  #[must_use]
  pub fn anchor(self, r: &Rect) -> Pt {
    match self {
      Grip::NW => Pt::new(r.right(), r.bottom()),
      Grip::NE => Pt::new(r.x, r.bottom()),
      Grip::SW => Pt::new(r.right(), r.y),
      Grip::SE | Grip::Inside => Pt::new(r.x, r.y),
      Grip::N => Pt::new(r.center().x, r.bottom()),
      Grip::S => Pt::new(r.center().x, r.y),
      Grip::W => Pt::new(r.right(), r.center().y),
      Grip::E => Pt::new(r.x, r.center().y),
    }
  }

  #[must_use]
  pub fn is_corner(self) -> bool {
    matches!(self, Grip::NE | Grip::NW | Grip::SE | Grip::SW)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn corners_normalise_and_round_out_covers_partial_pixels() {
    let r = Rect::from_corners(Pt::new(10.5, 20.0), Pt::new(2.2, 4.0));
    assert_eq!(r, Rect::new(2.2, 4.0, 8.3, 16.0));
    let o = r.round_out();
    assert_eq!(o, Rect::new(2.0, 4.0, 9.0, 16.0));
  }

  #[test]
  fn grips_prefer_corners_and_flip_when_crossed() {
    let r = Rect::new(100.0, 100.0, 200.0, 100.0);
    assert_eq!(Grip::at(&r, Pt::new(101.0, 102.0), 8.0), Some(Grip::NW));
    assert_eq!(Grip::at(&r, Pt::new(200.0, 99.0), 8.0), Some(Grip::N));
    assert_eq!(Grip::at(&r, Pt::new(200.0, 150.0), 8.0), Some(Grip::Inside));
    assert_eq!(Grip::at(&r, Pt::new(50.0, 150.0), 8.0), None);
    let flipped = Grip::W.drag(&r, 260.0, 0.0);
    assert_eq!(flipped, Rect::new(300.0, 100.0, 60.0, 100.0));
  }

  #[test]
  fn clamping_keeps_size_and_intersection_is_exact() {
    let b = Rect::new(0.0, 0.0, 100.0, 100.0);
    assert_eq!(
      Rect::new(90.0, -5.0, 20.0, 20.0).clamp_into(&b),
      Rect::new(80.0, 0.0, 20.0, 20.0)
    );
    assert_eq!(
      b.intersect(&Rect::new(50.0, 50.0, 100.0, 100.0)),
      Some(Rect::new(50.0, 50.0, 50.0, 50.0))
    );
    assert_eq!(b.intersect(&Rect::new(100.0, 0.0, 5.0, 5.0)), None);
  }
}
