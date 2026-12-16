//! Selecting by drawing a box over the rows, from where nothing is pressed on.

use std::ops::Range;
use std::time::Instant;

use files_core::selection::Selection;
use gpui::{
  AnyElement, Context, IntoElement, Modifiers, ParentElement as _, Pixels, Point, Styled as _, div,
  px,
};
use lithe::{Key, SpringCfg, layer};

use crate::app::{Explorer, Press, names};
use crate::list::{ROW, TOP};

/// Less than this is still a click.
const SLACK: f32 = 4.0;

/// A box being drawn, or fading away once let go of.
pub struct Sweep {
  /// Where it began, in the list's own coordinates: that end stays with the
  /// rows when they scroll.
  from: Point<Pixels>,
  /// Where the pointer is in the window.
  at: Point<Pixels>,
  /// The end that follows the pointer, as last seen.
  to: Point<Pixels>,
  before: Selection,
  flip: bool,
  /// What it covered when it was last looked at.
  lines: Option<Range<usize>>,
  moved: bool,
  pub held: bool,
  ticked: Instant,
}

/// The lines between two heights of the list.
fn lines(a: f32, b: f32, count: usize) -> Range<usize> {
  let (top, bottom) = (a.min(b) - TOP, a.max(b) - TOP);
  let last = ((bottom / ROW).ceil().max(0.0) as usize).min(count);
  ((top / ROW).floor().max(0.0) as usize).min(last)..last
}

/// How fast the list runs while the pointer is this far beyond its edge, in
/// px a second.
fn pace(beyond: f32) -> f32 {
  (beyond * 14.0).clamp(-2600.0, 2600.0)
}

impl Explorer {
  /// A press where a box can begin. `before` is what stays selected.
  pub fn begin_sweep(&mut self, at: Point<Pixels>, before: Selection, keys: Modifiers) {
    let from = self.in_list(at);
    self.sweep = Some(Sweep {
      from,
      at,
      to: from,
      before,
      flip: keys.control,
      lines: None,
      moved: false,
      held: true,
      ticked: Instant::now(),
    });
  }

  /// Hears the pointer while a box is drawn, wherever it goes.
  pub fn sweep_input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
    lithe::captured(
      cx,
      self.sweeping(),
      |this, e, cx| {
        if e.dragging() {
          this.sweep_to(e.position, cx);
        } else {
          this.end_sweep(cx);
        }
      },
      |this, _, cx| {
        if this.end_sweep(cx) {
          this.press = Press::Boxed;
        }
      },
    )
  }

  pub fn sweeping(&self) -> bool {
    self.sweep.as_ref().is_some_and(|s| s.held)
  }

  fn in_list(&self, at: Point<Pixels>) -> Point<Pixels> {
    at - self.list.bounds().origin - self.list.offset()
  }

  pub fn sweep_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let to = self.in_list(at);
    if let Some(s) = self.sweep.as_mut().filter(|s| s.held) {
      let way = to - s.from;
      if !s.moved {
        s.moved = f32::from(way.x).hypot(f32::from(way.y)) > SLACK;
        s.ticked = Instant::now();
      }
      s.at = at;
      cx.notify();
    }
  }

  /// Let go of: what it covers stays selected. Whether there was a box.
  pub fn end_sweep(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(s) = self.sweep.as_mut().filter(|s| s.held) else {
      return false;
    };
    s.held = false;
    let drew = s.moved;
    if !drew {
      self.sweep = None;
    }
    cx.notify();
    drew
  }

  /// Escape: as if it had never been drawn.
  pub fn undo_sweep(&mut self) -> bool {
    let Some(s) = self.sweep.as_mut().filter(|s| s.held && s.moved) else {
      return false;
    };
    s.held = false;
    self.picked = s.before.clone();
    self.refresh_paths();
    true
  }

  /// One frame of it: the list runs while the pointer is beyond its edge, the
  /// selection follows, and the box is drawn.
  pub fn swept(&mut self) -> Option<AnyElement> {
    let shown_key = Key::new("sweep");
    let t = self.theme;
    let mut s = self.sweep.take()?;
    if !s.moved {
      self.sweep = Some(s);
      return None;
    }
    if s.held {
      let view = self.list.bounds();
      let now = Instant::now();
      let dt = (now - s.ticked).as_secs_f32().min(1.0 / 30.0);
      s.ticked = now;
      let beyond =
        f32::from((s.at.y - view.bottom()).max(px(0.)) + (s.at.y - view.origin.y).min(px(0.)));
      let offset = self.list.offset();
      let most = f32::from(self.list.max_offset().y).max(0.0);
      let next = (f32::from(offset.y) - pace(beyond) * dt).clamp(-most, 0.0);
      if (next - f32::from(offset.y)).abs() > 0.01 {
        self.list.set_offset(gpui::point(offset.x, px(next)));
        self.m.request_frame();
      }
      let edge = px(1.);
      let wide = view.size.width;
      let tall = view.size.height.max(px(most) + view.size.height);
      let to = self.in_list(s.at);
      s.to = gpui::point(
        to.x.clamp(edge, (wide - edge).max(edge)),
        to.y.clamp(edge, (tall - edge).max(edge)),
      );
      let (a, b) = (f32::from(s.from.y), f32::from(s.to.y));
      let over = lines(a, b, self.shown.len());
      if s.lines.as_ref() != Some(&over) {
        let entries = self.entries.clone();
        let order = names(&entries, &self.shown);
        self
          .picked
          .sweep(&order, &s.before, over.clone(), s.flip, b >= a);
        self.refresh_paths();
        s.lines = Some(over);
      }
    }
    let shown = self.m.spring_from(
      shown_key,
      0.0,
      f32::from(u8::from(s.held)),
      SpringCfg::SNAPPY,
    );
    if !s.held && shown < 0.01 {
      self.m.forget(shown_key);
      return None;
    }
    let (from, to) = (s.from, s.to);
    self.sweep = Some(s);
    Some(
      layer(
        div()
          .absolute()
          .left(from.x.min(to.x))
          .top(from.y.min(to.y))
          .w((from.x - to.x).abs())
          .h((from.y - to.y).abs())
          .child(
            div()
              .size_full()
              .rounded(px(3.))
              .bg(t.accent.opacity(0.14))
              .border_1()
              .border_color(t.accent.opacity(0.7)),
          ),
      )
      .opacity(shown.clamp(0.0, 1.0))
      .into_any_element(),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_box_covers_every_line_it_touches() {
    assert_eq!(lines(TOP + 1.0, TOP + ROW * 2.0 + 1.0, 10), 0..3);
    assert_eq!(lines(TOP + ROW * 3.5, TOP + ROW * 1.5, 10), 1..4);
    assert_eq!(lines(0.0, 1.0, 10), 0..0, "above the first");
    assert_eq!(lines(TOP + ROW * 12.0, TOP + ROW * 8.5, 10), 8..10);
    assert_eq!(lines(TOP + ROW * 20.0, TOP + ROW * 30.0, 10), 10..10);
  }

  #[test]
  fn the_list_runs_the_way_the_pointer_left_it() {
    assert!(pace(0.0).abs() < 0.1);
    assert!(pace(30.0) > 0.0 && pace(-30.0) < 0.0);
    assert!((pace(9000.0) - 2600.0).abs() < 0.1);
  }
}
