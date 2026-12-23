//! Where a clip's picture is in the frame, how large, and how much of it is
//! cut off. Kept as shares of the frame and of the picture, so that it is the
//! same in a small preview and in a large file; worked out here in points of
//! whichever frame is asked about.

/// What is cut off at each side, as shares of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Crop {
  pub left: f32,
  pub top: f32,
  pub right: f32,
  pub bottom: f32,
}

/// So much of a picture always stays, across and down.
const LEAST: f32 = 0.05;
/// The smallest and largest a picture can be made.
const SCALES: (f32, f32) = (0.03, 20.0);
/// A picture in a corner is so large, and so far from the edges.
const CORNER: (f32, f32) = (0.3, 0.03);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
  pub crop: Crop,
  /// The middle of what is seen of it, as shares of the frame.
  pub x: f32,
  pub y: f32,
  /// 1 is as large as all of it fits in the frame.
  pub scale: f32,
}

impl Default for Place {
  fn default() -> Self {
    Self {
      crop: Crop::default(),
      x: 0.5,
      y: 0.5,
      scale: 1.0,
    }
  }
}

/// A part of the frame, in its points.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
  pub x: f32,
  pub y: f32,
  pub w: f32,
  pub h: f32,
}

impl Rect {
  #[must_use]
  pub fn right(&self) -> f32 {
    self.x + self.w
  }

  #[must_use]
  pub fn bottom(&self) -> f32 {
    self.y + self.h
  }

  #[must_use]
  pub fn holds(&self, (x, y): (f32, f32)) -> bool {
    (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
  }

  /// Nothing of a frame is seen beside it.
  #[must_use]
  pub fn covers(&self, frame: (f32, f32)) -> bool {
    self.x <= 0.5
      && self.y <= 0.5
      && self.right() >= frame.0 - 0.5
      && self.bottom() >= frame.1 - 0.5
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
  Left,
  Top,
  Right,
  Bottom,
}

/// What a drag was caught by: a line down the frame, and one across.
pub type Lines = (Option<f32>, Option<f32>);

/// How large all of a picture is in a frame when it just fits.
#[must_use]
pub fn fitting(full: (u32, u32), frame: (f32, f32)) -> (f32, f32) {
  let (w, h) = (full.0.max(1) as f32, full.1.max(1) as f32);
  let scale = (frame.0 / w).min(frame.1 / h);
  (w * scale, h * scale)
}

/// The nearest of the ways to get one of `edges` onto a line of the frame:
/// its start, middle or end. Gives how far, and the line.
fn caught(edges: [f32; 3], long: f32, near: f32) -> Option<(f32, f32)> {
  let lines = [0.0, long / 2.0, long];
  edges
    .iter()
    .zip(lines)
    .map(|(e, l)| (l - e, l))
    .filter(|(by, _)| by.abs() <= near)
    .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

impl Place {
  /// Within what makes sense, whatever a file says.
  #[must_use]
  pub fn sane(self) -> Self {
    let usual = Self::default();
    let or = |v: f32, d: f32| if v.is_finite() { v } else { d };
    let share = |v: f32| or(v, 0.0).clamp(0.0, 1.0 - LEAST);
    let pair = |a: f32, b: f32| (share(a), share(b).min(1.0 - LEAST - share(a)));
    let (left, right) = pair(self.crop.left, self.crop.right);
    let (top, bottom) = pair(self.crop.top, self.crop.bottom);
    Self {
      crop: Crop {
        left,
        top,
        right,
        bottom,
      },
      x: or(self.x, usual.x).clamp(-4.0, 5.0),
      y: or(self.y, usual.y).clamp(-4.0, 5.0),
      scale: or(self.scale, usual.scale).clamp(SCALES.0, SCALES.1),
    }
  }

  /// The share of the picture that is seen, across and down.
  fn seen(&self) -> (f32, f32) {
    let c = self.crop;
    (1.0 - c.left - c.right, 1.0 - c.top - c.bottom)
  }

  /// What is seen of it. `whole` is how large all of it is at a scale of 1
  /// ([`fitting`]).
  #[must_use]
  pub fn rect(&self, whole: (f32, f32), frame: (f32, f32)) -> Rect {
    let seen = self.seen();
    let (w, h) = (whole.0 * self.scale * seen.0, whole.1 * self.scale * seen.1);
    Rect {
      x: self.x * frame.0 - w / 2.0,
      y: self.y * frame.1 - h / 2.0,
      w,
      h,
    }
  }

  /// The same picture with what is seen of it there.
  fn at(self, r: Rect, frame: (f32, f32)) -> Self {
    Self {
      x: (r.x + r.w / 2.0) / frame.0,
      y: (r.y + r.h / 2.0) / frame.1,
      ..self
    }
  }

  /// Moved by so many points. Its edges and its middle are caught by the
  /// frame's within `near`.
  #[must_use]
  pub fn moved(
    self,
    by: (f32, f32),
    whole: (f32, f32),
    frame: (f32, f32),
    near: f32,
  ) -> (Self, Lines) {
    let mut r = self.rect(whole, frame);
    (r.x, r.y) = (r.x + by.0, r.y + by.1);
    let across = caught([r.x, r.x + r.w / 2.0, r.right()], frame.0, near);
    let down = caught([r.y, r.y + r.h / 2.0, r.bottom()], frame.1, near);
    r.x += across.map_or(0.0, |(by, _)| by);
    r.y += down.map_or(0.0, |(by, _)| by);
    let lines = (across.map(|(_, l)| l), down.map(|(_, l)| l));
    (self.at(r, frame), lines)
  }

  /// Larger or smaller as the corner at the `right` and `bottom` is pulled by
  /// so many points; the corner across from it stays. It is caught by the
  /// frame's edges.
  #[must_use]
  pub fn resized(
    self,
    (right, bottom): (bool, bool),
    by: (f32, f32),
    whole: (f32, f32),
    frame: (f32, f32),
    near: f32,
  ) -> (Self, Lines) {
    let r = self.rect(whole, frame);
    // From the corner that stays to the one that is pulled.
    let way = (
      if right { r.w } else { -r.w },
      if bottom { r.h } else { -r.h },
    );
    let stays = (
      if right { r.x } else { r.right() },
      if bottom { r.y } else { r.bottom() },
    );
    let long = (way.0 * way.0 + way.1 * way.1).max(1e-6);
    let pulled = (way.0 + by.0) * way.0 + (way.1 + by.1) * way.1;
    let mut by = pulled / long;
    let mut lines = (None, None);
    let edge = |on: bool, long: f32| if on { long } else { 0.0 };
    let (to_x, to_y) = (edge(right, frame.0), edge(bottom, frame.1));
    let ways = [
      ((to_x - stays.0) / way.0, way.0, (Some(to_x), None)),
      ((to_y - stays.1) / way.1, way.1, (None, Some(to_y))),
    ];
    let close = ways
      .into_iter()
      .filter(|(to, way, _)| to.is_finite() && ((to - by) * way).abs() <= near)
      .min_by(|a, b| (a.0 - by).abs().total_cmp(&(b.0 - by).abs()));
    if let Some((to, _, line)) = close {
      by = to;
      lines = line;
    }
    let scale = (self.scale * by).clamp(SCALES.0, SCALES.1);
    let by = scale / self.scale;
    let far = (stays.0 + way.0 * by, stays.1 + way.1 * by);
    let r = Rect {
      x: stays.0.min(far.0),
      y: stays.1.min(far.1),
      w: r.w * by,
      h: r.h * by,
    };
    (Self { scale, ..self }.at(r, frame), lines)
  }

  /// More or less of a side cut off, as that side is pulled by so many
  /// points. What else is seen of it stays where it is.
  #[must_use]
  pub fn cut(self, side: Side, by: (f32, f32), whole: (f32, f32), frame: (f32, f32)) -> Self {
    let r = self.rect(whole, frame);
    let all = (whole.0 * self.scale, whole.1 * self.scale);
    let mut c = self.crop;
    let (is, other, by) = match side {
      Side::Left => (&mut c.left, c.right, by.0 / all.0),
      Side::Top => (&mut c.top, c.bottom, by.1 / all.1),
      Side::Right => (&mut c.right, c.left, -by.0 / all.0),
      Side::Bottom => (&mut c.bottom, c.top, -by.1 / all.1),
    };
    *is = (*is + by).clamp(0.0, 1.0 - LEAST - other);
    let next = Self { crop: c, ..self };
    let left = next.rect(whole, frame);
    let r = Rect {
      x: if side == Side::Left {
        r.right() - left.w
      } else {
        r.x
      },
      y: if side == Side::Top {
        r.bottom() - left.h
      } else {
        r.y
      },
      ..left
    };
    next.at(r, frame)
  }

  /// In the middle, as large as what is seen of it fits, or so large that
  /// nothing is empty.
  #[must_use]
  pub fn filling(self, all: bool, whole: (f32, f32), frame: (f32, f32)) -> Self {
    let seen = self.seen();
    let (across, down) = (frame.0 / (whole.0 * seen.0), frame.1 / (whole.1 * seen.1));
    let scale = if all {
      across.max(down)
    } else {
      across.min(down)
    };
    Self {
      x: 0.5,
      y: 0.5,
      scale,
      ..self
    }
    .sane()
  }

  /// Small, at the bottom right.
  #[must_use]
  pub fn in_corner(self, whole: (f32, f32), frame: (f32, f32)) -> Self {
    let (part, away) = CORNER;
    let fits = self.filling(false, whole, frame);
    let small = Self {
      scale: fits.scale * part,
      ..self
    };
    let r = small.rect(whole, frame);
    let away = away * frame.0.min(frame.1);
    let r = Rect {
      x: frame.0 - away - r.w,
      y: frame.1 - away - r.h,
      ..r
    };
    small.at(r, frame).sane()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const FRAME: (f32, f32) = (1600.0, 900.0);

  fn near(a: Rect, b: (f32, f32, f32, f32)) -> bool {
    [a.x - b.0, a.y - b.1, a.w - b.2, a.h - b.3]
      .iter()
      .all(|d| d.abs() < 0.1)
  }

  #[test]
  fn a_picture_fits_the_frame_until_it_is_told_otherwise() {
    let wide = fitting((3200, 1800), FRAME);
    let r = Place::default().rect(wide, FRAME);
    assert!(near(r, (0.0, 0.0, 1600.0, 900.0)) && r.covers(FRAME));
    let tall = fitting((900, 1800), FRAME);
    let r = Place::default().rect(tall, FRAME);
    assert!(near(r, (575.0, 0.0, 450.0, 900.0)) && !r.covers(FRAME));
    let filled = Place::default().filling(true, tall, FRAME);
    let r = filled.rect(tall, FRAME);
    assert!(near(r, (0.0, -1150.0, 1600.0, 3200.0)), "{r:?}");
    let small = Place::default().in_corner(wide, FRAME).rect(wide, FRAME);
    assert!(near(small, (1093.0, 603.0, 480.0, 270.0)), "{small:?}");
  }

  #[test]
  fn moving_is_caught_by_the_frames_edges_and_middle() {
    let whole = fitting((1600, 900), FRAME);
    let half = Place {
      scale: 0.5,
      ..Place::default()
    };
    let (p, lines) = half.moved((-395.0, 60.0), whole, FRAME, 8.0);
    assert!(near(p.rect(whole, FRAME), (0.0, 285.0, 800.0, 450.0)));
    assert_eq!(lines, (Some(0.0), None));
    let (p, lines) = half.moved((3.0, 230.0), whole, FRAME, 8.0);
    assert!(near(p.rect(whole, FRAME), (400.0, 450.0, 800.0, 450.0)));
    assert_eq!(lines, (Some(800.0), Some(900.0)));
    let (p, _) = half.moved((3.0, 0.0), whole, FRAME, 0.0);
    assert!(near(p.rect(whole, FRAME), (403.0, 225.0, 800.0, 450.0)));
  }

  #[test]
  fn the_corner_across_stays_when_one_is_pulled() {
    let whole = fitting((1600, 900), FRAME);
    let half = Place {
      scale: 0.5,
      ..Place::default()
    };
    // The bottom right one, out along the diagonal.
    let (p, _) = half.resized((true, true), (160.0, 90.0), whole, FRAME, 0.0);
    assert!(near(p.rect(whole, FRAME), (400.0, 225.0, 960.0, 540.0)));
    // The top left one, in.
    let (p, _) = half.resized((false, false), (160.0, 90.0), whole, FRAME, 0.0);
    assert!(near(p.rect(whole, FRAME), (560.0, 315.0, 640.0, 360.0)));
    // It meets the frame's edge.
    let (p, lines) = half.resized((true, true), (396.0, 222.0), whole, FRAME, 8.0);
    assert!((p.rect(whole, FRAME).right() - 1600.0).abs() < 0.1);
    assert_ne!(lines, (None, None));
    // Past the corner that stays: small, never inside out.
    let (p, _) = half.resized((true, true), (-3000.0, -3000.0), whole, FRAME, 0.0);
    assert!((p.scale - SCALES.0).abs() < 1e-6);
  }

  #[test]
  fn cutting_a_side_leaves_the_rest_where_it_is() {
    let whole = fitting((1600, 900), FRAME);
    let p = Place::default().cut(Side::Left, (400.0, 50.0), whole, FRAME);
    assert!((p.crop.left - 0.25).abs() < 1e-5);
    assert!(near(p.rect(whole, FRAME), (400.0, 0.0, 1200.0, 900.0)));
    let p = p.cut(Side::Bottom, (0.0, -90.0), whole, FRAME);
    assert!(near(p.rect(whole, FRAME), (400.0, 0.0, 1200.0, 810.0)));
    // Back, but no further than the picture goes.
    let p = p.cut(Side::Left, (-900.0, 0.0), whole, FRAME);
    assert!(p.crop.left.abs() < 1e-6);
    let p = p.cut(Side::Right, (-9000.0, 0.0), whole, FRAME);
    assert!((p.crop.right - (1.0 - LEAST)).abs() < 1e-5);
  }

  #[test]
  fn nonsense_from_a_file_is_made_sane() {
    let p = Place {
      crop: Crop {
        left: 0.9,
        top: f32::NAN,
        right: 0.9,
        bottom: -3.0,
      },
      x: f32::INFINITY,
      y: 0.2,
      scale: 0.0,
    }
    .sane();
    let seen = p.seen();
    assert!(seen.0 >= LEAST - 1e-5 && (seen.1 - 1.0).abs() < 1e-6);
    assert!((p.x - 0.5).abs() < 1e-6 && (p.y - 0.2).abs() < 1e-6 && p.scale > 0.0);
  }
}
