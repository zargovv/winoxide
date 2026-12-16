//! Where the parts of the bar are. All in the window's logical pixels; the
//! window is as wide as its screen and ends where that ends.

use gpui::{Bounds, Pixels, point, px, size};
use lithe::lerp;

pub const HEIGHT: f32 = 48.0;
/// Between the bar and the screen's edge.
pub const MARGIN: f32 = 6.0;
pub const PAD: f32 = 4.0;
/// A button, and how far it is to the next.
pub const BUTTON: f32 = 40.0;
pub const STEP: f32 = 44.0;
pub const RADIUS: f32 = 14.0;
/// Between the apps and the tray when they are one.
const BETWEEN: f32 = 17.0;
/// What is left when the bar is tucked away.
const HANDLE: (f32, f32) = (132.0, 4.0);
/// How far from the edge the pointer calls a tucked bar.
pub const REACH: f32 = 6.0;

/// How the bar is right now, each from 0 to 1 and on its way.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
  /// The tray is a piece of its own, in the corner.
  pub apart: f32,
  /// One piece over the whole width.
  pub stretched: f32,
  /// Only a handle is left.
  pub tucked: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
  /// The piece with the apps.
  pub main: Bounds<Pixels>,
  /// The piece with the tray. Inside `main` while they are one.
  pub tray: Bounds<Pixels>,
  pub radius: f32,
  /// How much the two are one piece: 1 one, 0 two.
  pub joined: f32,
  /// Where the first button starts.
  pub apps: f32,
  /// Where the tray's content starts.
  pub status: f32,
  /// How much of the contents there is.
  pub there: f32,
  /// How far the contents have sunk.
  pub sunk: f32,
}

fn piece(left: f32, right: f32, top: f32, bottom: f32) -> Bounds<Pixels> {
  Bounds::new(
    point(px(left), px(top)),
    size(px((right - left).max(0.0)), px((bottom - top).max(0.0))),
  )
}

/// `apps` and `status` are how wide the two contents are.
#[must_use]
pub fn plan(screen: (f32, f32), apps: f32, status: f32, shape: Shape) -> Plan {
  let (w, h) = screen;
  let stretched = shape.stretched.clamp(0.0, 1.0);
  // Stretched out, they are one piece again.
  let apart = shape.apart * (1.0 - stretched);
  let tucked = shape.tucked.clamp(0.0, 1.0);
  let (apps_w, status_w) = (apps + PAD * 2.0, status + PAD * 2.0);

  // One piece, in the middle.
  let whole = apps + BETWEEN + status + PAD * 2.0;
  let one = ((w - whole) / 2.0).max(MARGIN);
  // Two: the apps in the middle, unless the tray needs that place.
  let corner = w - MARGIN - status_w;
  let alone = ((w - apps_w) / 2.0)
    .min(corner - MARGIN - apps_w)
    .max(MARGIN);
  let left = lerp(one, alone, apart);
  let tray_left = lerp(one + whole - status_w, corner, apart);
  let joined = (1.0 - apart * 4.0).clamp(0.0, 1.0);
  let right = if joined > 0.0 {
    lerp(left + apps_w, tray_left + status_w, joined)
  } else {
    left + apps_w
  };

  let margin = lerp(MARGIN, 0.0, stretched);
  let (top, bottom) = (h - margin - HEIGHT, h - margin);
  let (left, right) = (lerp(left, 0.0, stretched), lerp(right, w, stretched));
  let tray_left = lerp(tray_left, w - MARGIN - status_w, stretched);
  let first = lerp(left + PAD, (w - apps) / 2.0, stretched);

  // Tucked, the piece is a handle at the edge, and the tray goes with it.
  let (hw, hh) = HANDLE;
  let main = piece(
    lerp(left, (w - hw) / 2.0, tucked),
    lerp(right, f32::midpoint(w, hw), tucked),
    lerp(top, h - hh, tucked),
    lerp(bottom, h, tucked),
  );
  let sunk = (HEIGHT + MARGIN) * tucked;
  Plan {
    main,
    tray: piece(tray_left, tray_left + status_w, top + sunk, bottom + sunk),
    radius: lerp(lerp(RADIUS, 0.0, stretched), hh / 2.0, tucked),
    joined,
    apps: first,
    status: tray_left + PAD,
    there: (1.0 - tucked * 2.5).clamp(0.0, 1.0),
    sunk,
  }
}

/// The closest whole pixel of the screen.
#[must_use]
pub fn whole(v: f32, scale: f32) -> f32 {
  (v * scale).round() / scale
}

impl Plan {
  fn edges(&self) -> [f32; 10] {
    let of = |b: Bounds<Pixels>| [b.left(), b.right(), b.top(), b.bottom()].map(f32::from);
    let mut all = [0.0; 10];
    all[..4].copy_from_slice(&of(self.main));
    all[4..8].copy_from_slice(&of(self.tray));
    all[8..].copy_from_slice(&[self.apps, self.status]);
    all
  }

  /// How far all of it is from whole pixels. What rests between two is
  /// blurred: centered, the bar does that half of the time.
  #[must_use]
  pub fn off(&self, scale: f32) -> [f32; 10] {
    self.edges().map(|v| whole(v, scale) - v)
  }

  #[must_use]
  pub fn moved(mut self, by: [f32; 10]) -> Self {
    let mut at = self.edges();
    for (at, by) in at.iter_mut().zip(by) {
      *at += by;
    }
    self.main = piece(at[0], at[1], at[2], at[3]);
    self.tray = piece(at[4], at[5], at[6], at[7]);
    (self.apps, self.status) = (at[8], at[9]);
    self
  }
}

/// How many buttons fit beside the tray.
#[must_use]
pub fn room(width: f32, status: f32) -> usize {
  let left = width - status - PAD * 2.0 - BETWEEN - MARGIN * 2.0;
  (left / STEP).floor().max(1.0) as usize
}

#[cfg(test)]
mod tests {
  use super::*;

  const SCREEN: (f32, f32) = (1920.0, 560.0);

  fn at(apart: f32, stretched: f32, tucked: f32) -> Plan {
    let shape = Shape {
      apart,
      stretched,
      tucked,
    };
    plan(SCREEN, 300.0, 200.0, shape)
  }

  #[test]
  fn together_it_is_one_piece_in_the_middle() {
    let p = at(0.0, 0.0, 0.0);
    let (left, right) = (f32::from(p.main.left()), f32::from(p.main.right()));
    assert!((left + right - SCREEN.0).abs() < 0.01);
    assert!((f32::from(p.tray.right()) - right).abs() < 0.01);
    assert!(p.tray.left() > px(p.apps + 300.0), "there is room between");
  }

  #[test]
  fn apart_the_apps_are_in_the_middle_and_the_tray_in_the_corner() {
    let p = at(1.0, 0.0, 0.0);
    let (left, right) = (f32::from(p.main.left()), f32::from(p.main.right()));
    assert!((left + right - SCREEN.0).abs() < 0.01);
    assert!((f32::from(p.tray.right()) - (SCREEN.0 - MARGIN)).abs() < 0.01);
    // Many apps make way for the tray instead of running into it.
    let shape = Shape {
      apart: 1.0,
      ..Shape::default()
    };
    let full = plan(SCREEN, 1600.0, 200.0, shape);
    assert!(full.main.right() < full.tray.left());
  }

  #[test]
  fn it_parts_without_a_jump() {
    let mut last = at(0.0, 0.0, 0.0);
    for i in 1..=200 {
      let now = at(i as f32 / 200.0, 0.0, 0.0);
      for (a, b) in [
        (last.main.left(), now.main.left()),
        (last.main.right(), now.main.right()),
        (last.tray.left(), now.tray.left()),
      ] {
        let moved = f32::from(a - b).abs();
        assert!(moved < 12.0, "{moved} at {i}");
      }
      last = now;
    }
  }

  #[test]
  fn stretched_it_fills_the_edge_and_tucked_it_is_a_handle() {
    for apart in [0.0, 1.0] {
      let p = at(apart, 1.0, 0.0);
      assert_eq!((p.main.left(), p.main.right()), (px(0.0), px(SCREEN.0)));
      assert_eq!((p.main.bottom(), p.radius), (px(SCREEN.1), 0.0));
      let p = at(apart, 0.0, 1.0);
      assert_eq!(p.main.size, size(px(HANDLE.0), px(HANDLE.1)));
      assert_eq!(p.main.bottom(), px(SCREEN.1));
      assert!(p.there <= 0.0 && p.tray.top() >= px(SCREEN.1));
    }
  }

  #[test]
  fn at_rest_everything_is_on_whole_pixels() {
    for scale in [1.0, 1.25, 1.5, 1.75] {
      for apart in [0.0, 1.0] {
        let shape = Shape {
          apart,
          ..Shape::default()
        };
        let p = plan(SCREEN, 311.0, 187.0, shape);
        for v in p.moved(p.off(scale)).edges() {
          let left = (v * scale).fract().abs();
          assert!(left < 0.01 || left > 0.99, "{v} at {scale}");
        }
      }
    }
  }

  #[test]
  fn there_is_room_for_at_least_one() {
    assert_eq!(room(100.0, 200.0), 1);
    assert!(room(1920.0, 250.0) > 30);
  }
}
