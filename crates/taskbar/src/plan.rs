//! Where the parts of the bar are. All in the window's logical pixels; the
//! window is as wide as its screen and ends where that ends.

use gpui::{Bounds, Pixels, point, px, size};
use lithe::{lerp, smooth};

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
/// What is left of the apps when the bar is tucked away, and how wide that is
/// for the pieces beside them.
const HANDLE: (f32, f32) = (132.0, 4.0);
const SMALL_HANDLE: f32 = 56.0;
/// The apps take no more of the screen than this, however many there are.
const MOST: f32 = 0.5;
/// How far from the edge the pointer calls a tucked bar.
pub const REACH: f32 = 6.0;
/// And where the pointer isn't stopped there, as another screen goes on below.
pub const REACH_BELOW: f32 = 24.0;

/// How the bar is right now, each from 0 to 1 and on its way.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
  /// The tray is a piece of its own, in the corner.
  pub apart: f32,
  /// Down on the screen's edge, over the whole width.
  pub stretched: f32,
  /// Only a handle is left of each piece.
  pub tucked: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
  /// The piece with the apps.
  pub main: Bounds<Pixels>,
  /// The piece with the tray. Inside `main` while they are one.
  pub tray: Bounds<Pixels>,
  pub radius: f32,
  /// How much the tray has a ground of its own: 0 while they are one.
  pub own: f32,
  /// How much there is of the line between the two.
  pub line: f32,
  /// The piece with the widgets, in the other corner, and how much there is
  /// of its ground.
  pub widget: Bounds<Pixels>,
  pub beside: f32,
  /// Where the pieces start when they aren't tucked.
  pub top: f32,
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

/// How the bar settles, from how stretched it is: first down onto the screen's
/// edge, and from there its ground flows out along it.
fn settled(stretched: f32) -> (f32, f32) {
  (
    smooth(0.0, 0.45, stretched),
    smooth(0.15, 1.0, stretched.min(1.0)),
  )
}

/// How wide the contents are.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wide {
  pub apps: f32,
  pub status: f32,
  /// 0 if there are no widgets.
  pub widgets: f32,
}

impl Wide {
  /// How much there is of the widgets' piece, and what it takes from the
  /// screen's side.
  fn beside(self) -> (f32, f32) {
    let there = smooth(0.0, 60.0, self.widgets);
    (there, (self.widgets + PAD * 2.0 + MARGIN) * there)
  }
}

#[must_use]
pub fn plan(screen: (f32, f32), wide: Wide, shape: Shape) -> Plan {
  let (w, h) = screen;
  let Wide { apps, status, .. } = wide;
  let (beside, taken) = wide.beside();
  let first = MARGIN + taken;
  let (down, flow) = settled(shape.stretched);
  let tucked = shape.tucked.clamp(0.0, 1.0);
  let (apps_w, status_w) = (apps + PAD * 2.0, status + PAD * 2.0);

  // One piece, in the middle.
  let whole = apps + BETWEEN + status + PAD * 2.0;
  let one = ((w - whole) / 2.0).max(first);
  // Two: the apps in the middle, unless the tray needs that place.
  let corner = w - MARGIN - status_w;
  let alone = ((w - apps_w) / 2.0)
    .min(corner - MARGIN - apps_w)
    .max(first);
  // On the stretched bar all is where it is when they are two: then nothing
  // on it moves while the ground does.
  let placed = shape.apart + (1.0 - shape.apart) * flow;
  let left = lerp(one, alone, placed);
  let tray_left = lerp(one + whole - status_w, corner, placed);
  let joined = (1.0 - shape.apart * 4.0).clamp(0.0, 1.0);
  let right = if joined > 0.0 {
    lerp(left + apps_w, tray_left + status_w, joined)
  } else {
    left + apps_w
  };
  let (start, tray_right) = (left + PAD, tray_left + status_w);

  // The piece keeps its corners. They go off the screen, the lower ones as it
  // settles, the others as it reaches the sides.
  let left = lerp(left, -RADIUS, flow);
  let right = lerp(right, w + RADIUS, flow);
  let top = h - HEIGHT - lerp(MARGIN, 0.0, down);
  let bottom = h + lerp(-MARGIN, RADIUS, down);
  // The ground flows over the tray's. Once it is past that, it is no longer
  // needed.
  let under = |past: f32| (past / (MARGIN + RADIUS)).clamp(0.0, 1.0);

  // Tucked, each piece is a handle at the edge, in the middle of where it
  // was. The apps' is always in the screen's.
  let (hw, hh) = HANDLE;
  let tuck = |left: f32, right: f32, middle: f32, wide: f32| {
    piece(
      lerp(left, middle - wide / 2.0, tucked),
      lerp(right, middle + wide / 2.0, tucked),
      lerp(top, h - hh, tucked),
      lerp(bottom, h, tucked),
    )
  };
  let (aside, aside_right) = (MARGIN, MARGIN + wide.widgets + PAD * 2.0);
  let middle = f32::midpoint;
  let small = SMALL_HANDLE;
  Plan {
    main: tuck(left, right, w / 2.0, hw),
    tray: tuck(tray_left, tray_right, middle(tray_left, tray_right), small),
    own: (1.0 - joined) * (1.0 - under(right - tray_right)),
    widget: tuck(aside, aside_right, middle(aside, aside_right), small),
    beside: beside * (1.0 - under(aside - left)),
    top,
    radius: lerp(RADIUS, hh / 2.0, tucked),
    line: joined * (1.0 - flow),
    apps: start,
    status: tray_left + PAD,
    there: (1.0 - tucked * 2.5).clamp(0.0, 1.0),
    sunk: (HEIGHT + MARGIN) * tucked,
  }
}

/// The closest whole pixel of the screen.
#[must_use]
pub fn whole(v: f32, scale: f32) -> f32 {
  (v * scale).round() / scale
}

/// How many places there are in a [`Plan`].
pub const EDGES: usize = 15;

impl Plan {
  fn edges(&self) -> [f32; EDGES] {
    let of = |b: Bounds<Pixels>| [b.left(), b.right(), b.top(), b.bottom()].map(f32::from);
    let mut all = [0.0; EDGES];
    all[..4].copy_from_slice(&of(self.main));
    all[4..8].copy_from_slice(&of(self.tray));
    all[8..12].copy_from_slice(&of(self.widget));
    all[12..].copy_from_slice(&[self.apps, self.status, self.top]);
    all
  }

  /// How far all of it is from whole pixels. What rests between two is
  /// blurred: centered, the bar does that half of the time.
  #[must_use]
  pub fn off(&self, scale: f32) -> [f32; EDGES] {
    self.edges().map(|v| whole(v, scale) - v)
  }

  #[must_use]
  pub fn moved(mut self, by: [f32; EDGES]) -> Self {
    let mut at = self.edges();
    for (at, by) in at.iter_mut().zip(by) {
      *at += by;
    }
    self.main = piece(at[0], at[1], at[2], at[3]);
    self.tray = piece(at[4], at[5], at[6], at[7]);
    self.widget = piece(at[8], at[9], at[10], at[11]);
    (self.apps, self.status, self.top) = (at[12], at[13], at[14]);
    self
  }
}

/// How wide the apps may get beside Start: what fits between the other two,
/// and not all of a wide screen. Beyond that they scroll, and half an icon
/// shows that there are more.
#[must_use]
pub fn view(width: f32, wide: Wide, apps: usize) -> f32 {
  let (_, beside) = wide.beside();
  let left = width - wide.status - PAD * 2.0 - BETWEEN - MARGIN * 2.0 - beside;
  let fit = (left.min(width * MOST) / STEP).floor() - 1.0;
  let fit = fit.max(2.0);
  if apps as f32 <= fit {
    fit * STEP
  } else {
    (fit - 0.5) * STEP
  }
}

/// How far to scroll so that a button is seen, and some of the next one.
#[must_use]
pub fn reveal(scroll: f32, at: usize, view: f32) -> f32 {
  let from = at as f32 * STEP;
  let (least, most) = (from + STEP * 1.5 - view, from - STEP * 0.5);
  scroll.max(least).min(most)
}

/// Whether the pointer goes on to another screen through the bottom edge of
/// this one, somewhere between `left` and `right`. All in physical pixels.
#[must_use]
pub fn goes_on(
  screen: Bounds<f32>,
  (left, right): (f32, f32),
  mut others: impl Iterator<Item = Bounds<f32>>,
) -> bool {
  others.any(|o| {
    let touches = (o.top() - screen.bottom()).abs() < 1.5;
    touches && o.left() < right && o.right() > left
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  const SCREEN: (f32, f32) = (1920.0, 560.0);

  const WIDE: Wide = Wide {
    apps: 300.0,
    status: 200.0,
    widgets: 0.0,
  };

  fn at(apart: f32, stretched: f32, tucked: f32) -> Plan {
    let shape = Shape {
      apart,
      stretched,
      tucked,
    };
    plan(SCREEN, WIDE, shape)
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
    let many = Wide {
      apps: 1600.0,
      ..WIDE
    };
    let full = plan(SCREEN, many, shape);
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
      // Its corners are off the screen, so it needs no others.
      assert!(p.main.left() <= px(-RADIUS) && p.main.right() >= px(SCREEN.0 + RADIUS));
      assert!(p.main.bottom() >= px(SCREEN.1 + RADIUS));
      assert_eq!(p.main.top(), px(SCREEN.1 - HEIGHT));
      assert!((p.radius - RADIUS).abs() < 0.01 && p.own < 0.01);
      let p = at(apart, 0.0, 1.0);
      assert_eq!(p.main.size, size(px(HANDLE.0), px(HANDLE.1)));
      assert_eq!(p.main.bottom(), px(SCREEN.1));
      assert!(p.there <= 0.0);
    }
  }

  #[test]
  fn tucked_each_piece_has_a_handle_of_its_own() {
    let shape = Shape {
      apart: 1.0,
      tucked: 1.0,
      ..Shape::default()
    };
    let wide = Wide {
      widgets: 250.0,
      ..WIDE
    };
    let p = plan(SCREEN, wide, shape);
    let out = plan(
      SCREEN,
      wide,
      Shape {
        tucked: 0.0,
        ..shape
      },
    );
    for (handle, there, was) in [(p.tray, p.own, out.tray), (p.widget, p.beside, out.widget)] {
      assert!(there > 0.99);
      assert_eq!(handle.size, size(px(SMALL_HANDLE), px(HANDLE.1)));
      assert_eq!(handle.bottom(), px(SCREEN.1));
      assert!((handle.center().x - was.center().x).abs() < px(0.01));
    }
    assert!(at(0.0, 0.0, 1.0).own < 0.01, "as one piece, they share it");
    assert!(
      p.beside > 0.0 && at(1.0, 0.0, 1.0).beside < 0.01,
      "no widget, no handle"
    );
  }

  #[test]
  fn widgets_have_the_left_corner_and_the_apps_make_way() {
    let wide = |apps| Wide {
      apps,
      widgets: 250.0,
      ..WIDE
    };
    for apart in [0.0, 1.0] {
      let shape = Shape {
        apart,
        ..Shape::default()
      };
      let few = plan(SCREEN, wide(300.0), shape);
      assert_eq!(few.widget.left(), px(MARGIN));
      let without = plan(SCREEN, WIDE, shape);
      assert!(
        (few.main.left() - without.main.left()).abs() < px(0.01),
        "they stay in the middle"
      );
      let many = plan(SCREEN, wide(1400.0), shape);
      assert!(many.main.left() >= many.widget.right());
      let shape = Shape {
        stretched: 1.0,
        ..shape
      };
      let flat = plan(SCREEN, wide(300.0), shape);
      assert!(flat.beside < 0.01 && flat.widget.left() == px(MARGIN));
    }
  }

  #[test]
  fn what_is_on_a_parted_bar_stays_while_it_stretches() {
    let rest = at(1.0, 0.0, 0.0);
    let mut last = rest;
    for i in 1..=100 {
      let now = at(1.0, i as f32 / 100.0, 0.0);
      assert!((now.apps - rest.apps).abs() < 0.01 && (now.status - rest.status).abs() < 0.01);
      // The ground only ever grows, and the tray has its own until then.
      assert!(now.main.left() <= last.main.left() && now.main.right() >= last.main.right());
      assert!(now.own > 0.99 || now.main.right() > now.tray.right());
      last = now;
    }
    // It is down before it has gone far.
    let half = at(1.0, 0.45, 0.0);
    assert_eq!(half.main.top(), px(SCREEN.1 - HEIGHT));
    assert!(half.main.left() > px(SCREEN.0 / 4.0));
  }

  #[test]
  fn one_piece_parts_its_contents_one_way_only() {
    let mut last = at(0.0, 0.0, 0.0);
    for i in 1..=100 {
      let now = at(0.0, i as f32 / 100.0, 0.0);
      assert!(now.apps >= last.apps - 0.01 && now.status >= last.status - 0.01);
      assert!(now.own < 0.01, "there is one ground all the way");
      last = now;
    }
    assert!((last.apps - at(1.0, 0.0, 0.0).apps).abs() < 0.01);
  }

  #[test]
  fn at_rest_everything_is_on_whole_pixels() {
    for scale in [1.0, 1.25, 1.5, 1.75] {
      for apart in [0.0, 1.0] {
        let shape = Shape {
          apart,
          ..Shape::default()
        };
        let wide = Wide {
          apps: 311.0,
          status: 187.0,
          widgets: 251.0,
        };
        let p = plan(SCREEN, wide, shape);
        for v in p.moved(p.off(scale)).edges() {
          let left = (v * scale).fract().abs();
          assert!(left < 0.01 || left > 0.99, "{v} at {scale}");
        }
      }
    }
  }

  #[test]
  fn many_apps_get_a_part_of_the_screen_and_scroll_there() {
    assert!(view(100.0, WIDE, 5) >= STEP, "there is always some");
    let few = view(1920.0, WIDE, 3);
    assert!((STEP * 15.0..=960.0).contains(&few));
    let many = view(1920.0, WIDE, 80);
    assert!(
      (many - few + STEP / 2.0).abs() < 0.01,
      "half of one is seen"
    );
    // Beside wide neighbors it is less.
    let full = Wide {
      status: 700.0,
      widgets: 500.0,
      ..WIDE
    };
    assert!(view(1920.0, full, 80) < many);
  }

  #[test]
  fn a_button_scrolls_into_view_and_no_further() {
    let view = STEP * 10.5;
    assert!((reveal(0.0, 3, view)).abs() < 0.01, "it is seen already");
    let to = reveal(0.0, 20, view);
    assert!((to - (STEP * 21.5 - view)).abs() < 0.01);
    assert!((reveal(to, 20, view) - to).abs() < 0.01);
    assert!((reveal(to, 2, view) - STEP * 1.5).abs() < 0.01);
  }

  #[test]
  fn the_pointer_goes_on_where_a_screen_is_right_below() {
    let at = |x: f32, y: f32| Bounds::new(point(x, y), size(1920.0, 1080.0));
    let upper = at(0.0, 0.0);
    let middle = (900.0, 1020.0);
    let on = |other| goes_on(upper, middle, [upper, other].into_iter());
    assert!(on(at(0.0, 1080.0)), "right below");
    assert!(on(at(-1000.0, 1080.0)), "below half of it");
    assert!(!on(at(-1100.0, 1080.0)), "below, but not there");
    assert!(!on(at(1920.0, 0.0)), "beside");
    assert!(!on(at(0.0, -1080.0)), "above");
  }
}
