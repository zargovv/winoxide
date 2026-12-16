//! Auto-measure: from a point, walk left, right, up and down until the
//! colour changes, and report where. Spacing between UI elements is read
//! straight off the frozen screen.

use crate::geom::Pt;
use crate::pixels::{Pixels, get};

/// How far each ray went before the colour changed (capture px, edge
/// positions): left x, right x, top y, bottom y.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rays {
  pub left: f32,
  pub right: f32,
  pub top: f32,
  pub bottom: f32,
}

impl Rays {
  #[must_use]
  pub fn width(&self) -> f32 {
    self.right - self.left
  }

  #[must_use]
  pub fn height(&self) -> f32 {
    self.bottom - self.top
  }
}

/// Channels may differ by this much and still be "the same colour".
pub const TOLERANCE: u8 = 14;

/// Cast rays from `p` (rounded down to its pixel). A ray stops at the first
/// pixel that differs from the start pixel by more than `tol` on any
/// channel, or at the edge of the screen it started on.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn rays(src: &dyn Pixels, p: Pt, tol: u8) -> Option<Rays> {
  let planes = src.planes();
  let (x0, y0) = (p.x.floor() as i32, p.y.floor() as i32);
  let start = get(&planes, x0, y0)?;
  let same = |x: i32, y: i32| {
    get(&planes, x, y).is_some_and(|c| (0..3).all(|i| c[i].abs_diff(start[i]) <= tol))
  };
  let walk = |dx: i32, dy: i32| {
    let (mut x, mut y) = (x0, y0);
    // Bounded: no screen is wider than this.
    for _ in 0..32_768 {
      if !same(x + dx, y + dy) {
        break;
      }
      x += dx;
      y += dy;
    }
    (x, y)
  };
  let (l, _) = walk(-1, 0);
  let (r, _) = walk(1, 0);
  let (_, t) = walk(0, -1);
  let (_, b) = walk(0, 1);
  Some(Rays {
    left: l as f32,
    right: (r + 1) as f32,
    top: t as f32,
    bottom: (b + 1) as f32,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::geom::Rect;
  use crate::pixels::OwnedPlane;

  #[test]
  fn rays_stop_at_colour_edges_and_screen_edges() {
    // A 30×20 screen: white, with a dark box at x 10..20, y 5..15.
    let (w, h) = (30u32, 20u32);
    let mut bgra = Vec::new();
    for y in 0..h {
      for x in 0..w {
        let dark = (10..20).contains(&x) && (5..15).contains(&y);
        let v = if dark { 30 } else { 250 };
        bgra.extend_from_slice(&[v, v, v, 255]);
      }
    }
    let s = vec![OwnedPlane {
      rect: Rect::new(0.0, 0.0, w as f32, h as f32),
      width: w,
      height: h,
      bgra,
    }];
    let r = rays(&s, Pt::new(12.5, 7.5), TOLERANCE).expect("on screen");
    assert_eq!(
      r,
      Rays {
        left: 10.0,
        right: 20.0,
        top: 5.0,
        bottom: 15.0
      }
    );
    let r = rays(&s, Pt::new(2.0, 2.0), TOLERANCE).expect("on screen");
    assert_eq!((r.left, r.right, r.top, r.bottom), (0.0, 30.0, 0.0, 20.0));
    assert_eq!(r.width(), 30.0);
  }
}
