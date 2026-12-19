//! The picture, and what is said where there is none.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  AnyElement, Bounds, Context, Corners, CursorStyle, InteractiveElement as _, IntoElement,
  MouseButton, MouseDownEvent, ParentElement as _, ScrollDelta, ScrollEvent, Styled as _,
  VideoFrame, Window, canvas, div, point, prelude::FluentBuilder as _, px, size,
};
use lithe::{Key, SpringCfg, layer};
use look::{Face, Tone, button};
use viewer_core::Kind;

use crate::app::{State, Viewer};
use crate::bar::{BAR, HEAD};
use crate::readout::What;
use crate::zoom::{Pair, Rect, filling, fit, place};

/// How far a file comes from its side.
const SIDE: f32 = 28.0;
/// Around the picture, in a window.
const MARGIN: f32 = 12.0;
/// What opens faster doesn't say so.
const QUICK: Duration = Duration::from_millis(500);
/// Of the picture, in a window.
const RADIUS: f32 = 6.0;
/// What a notch of the wheel does.
const NOTCH: f32 = 1.2;
/// A line of the wheel, in pixels, for wheels that give pixels.
const LINE: f32 = 40.0;

impl Viewer {
  /// The room for the picture, from the window's left top corner.
  fn room_in(&self) -> Rect {
    let frame = self.flight.frame;
    let (wide, tall) = (f32::from(frame.size.width), f32::from(frame.size.height));
    // In full screen there is nothing around it.
    let around = 1.0 - self.flight.share;
    let (margin, head, bar) = (MARGIN * around, HEAD * around, BAR * around);
    Rect {
      at: (
        f32::from(frame.origin.x) + margin,
        f32::from(frame.origin.y) + head,
      ),
      size: ((wide - 2.0 * margin).max(1.0), (tall - head - bar).max(1.0)),
    }
  }

  pub fn stage(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    let scale = window.scale_factor();
    let room = self.room_in();
    // Elements are on whole pixels; the picture is drawn at what is left.
    let whole = |v: f32| (v * scale).round() / scale;
    let corner = (whole(room.at.0), whole(room.at.1));
    let aside = (
      (room.at.0 - corner.0) * scale,
      (room.at.1 - corner.1) * scale,
    );
    let pixels = (room.size.0 * scale, room.size.1 * scale);
    self.note_room(pixels, cx);
    let full = self.screen.is_on();
    let awake = self.is_awake(full);
    let middle = point(
      px(room.at.0 + room.size.0 / 2.0),
      px(room.at.1 + room.size.1 / 2.0),
    );
    let sheets = self.drawn(scale, aside);
    let words = self.words(cx);
    let held = self.grabbed.is_some();
    let close = !self.zoom.is_fit();
    let drag = lithe::captured(
      cx,
      held,
      move |this, e, cx| {
        let Some(from) = this.grabbed else { return };
        this.grabbed = Some(e.position);
        let by = e.position - from;
        this.drag_by((f32::from(by.x) * scale, f32::from(by.y) * scale), cx);
      },
      |this, _, cx| {
        this.grabbed = None;
        cx.notify();
      },
    );
    div()
      .id("stage")
      .absolute()
      .left(px(corner.0))
      .top(px(corner.1))
      .w(px(room.size.0))
      .h(px(room.size.1))
      .overflow_hidden()
      .when(awake && close, |el| {
        el.cursor(if held {
          CursorStyle::ClosedHand
        } else {
          CursorStyle::OpenHand
        })
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
          if e.click_count == 2 {
            this.grabbed = None;
            this.toggle_full(cx);
          } else if !this.zoom.is_fit() {
            this.grabbed = Some(e.position);
            cx.notify();
          }
        }),
      )
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(|this, e: &MouseDownEvent, _, cx| this.ask(e.position, cx)),
      )
      .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
        // The wheel zooms; Shift+wheel (Windows makes it sideways) and a
        // sideways swipe go through the folder.
        let by = lines_of(e);
        let across = by.x.abs() > by.y.abs();
        if (e.modifiers.control || !across) && this.can_zoom() {
          let from = e.position - middle;
          let about = (f32::from(from.x) * scale, f32::from(from.y) * scale);
          this.zoom_by(NOTCH.powf(turn_of(e)), about, cx);
          this.read_out(What::Zoom, cx);
          return;
        }
        let lines = if across { by.x } else { by.y };
        let smooth = matches!(e.delta, ScrollDelta::Pixels(_));
        let on = this.wheel.turn(lines, smooth, Instant::now());
        if on != 0 {
          this.go(on, cx);
        }
      }))
      .child(drag)
      .children(sheets)
      .children(words)
      .into_any_element()
  }

  /// The file that is shown, and the one that goes while it comes.
  fn drawn(&mut self, scale: f32, aside: Pair) -> Vec<AnyElement> {
    let there = self.shown().is_some_and(|s| s.frame.is_some());
    // The last one stays until there is another to show, or nothing to wait for.
    let waiting = matches!(self.state, State::Opening(_)) && !there;
    let last = self.sheets.iter().rposition(|s| s.frame.is_some());
    let mut drawn = Vec::new();
    let mut gone = Vec::new();
    for i in 0..self.sheets.len() {
      let (n, side) = (self.sheets[i].n, self.sheets[i].side);
      let facts = self.sheets[i].facts;
      let current = n == self.n;
      let Some(frame) = self.sheets[i].frame.clone() else {
        if !current {
          gone.push(n);
        }
        continue;
      };
      let stays = if waiting {
        Some(i) == last
      } else {
        current && !matches!(self.state, State::Failed(_))
      };
      let key = Key::from(("sheet", u64::from(n)));
      let share = self
        .m
        .spring_from(key, 0.0, f32::from(u8::from(stays)), SpringCfg::CONTENT);
      if !stays && share < 0.01 {
        gone.push(n);
        continue;
      }
      let full_size = (facts.size.0 as f32, facts.size.1 as f32);
      let rect = if current {
        self.looked_at(n, full_size)
      } else if facts.kind == Kind::Video {
        // As large as there is room, also if it is small.
        let scale = filling(full_size, self.room);
        place(scale, (0.0, 0.0), full_size, self.room).snapped()
      } else {
        place(fit(full_size, self.room), (0.0, 0.0), full_size, self.room).snapped()
      };
      let large = self.sheets[i]
        .whole
        .clone()
        .filter(|_| !self.zoom.is_fit() && current);
      let radius = if current && !self.zoom.is_fit() {
        0.0
      } else {
        RADIUS * (1.0 - self.flight.share)
      };
      let rect = Rect {
        at: (rect.at.0 + aside.0, rect.at.1 + aside.1),
        ..rect
      };
      let picture = picture(large.unwrap_or(frame), rect, scale, radius);
      // It comes from its side, and the one before goes to the other.
      let toward = if stays {
        side
      } else {
        -self.sheets.last().map_or(0.0, |s| s.side)
      };
      let away = (1.0 - share) * SIDE * toward;
      drawn.push(
        layer(picture)
          .opacity(share.clamp(0.0, 1.0))
          .offset(away, 0.0)
          .into_any_element(),
      );
    }
    self.sheets.retain(|s| !gone.contains(&s.n));
    for n in gone {
      self.m.forget(Key::from(("sheet", u64::from(n))));
    }
    drawn
  }

  /// Where the user looks, on the way there.
  fn looked_at(&mut self, n: u32, full: Pair) -> Rect {
    let target = self.zoom.scale(full, self.room) * full.0;
    let off = self.zoom.off();
    // Turned, it is another picture.
    let key = Key::from(("look", u64::from(n))).join(if full.0 > full.1 { ":a" } else { ":b" });
    let (across, down) = (key.join(":x"), key.join(":y"));
    let spring = if self.grabbed.is_some() {
      // In the hand.
      SpringCfg::new(0.05, 1.0)
    } else {
      SpringCfg::SNAPPY
    };
    // What fits follows the window's edge at once.
    let fits = self.zoom.is_fit();
    if std::mem::replace(&mut self.fitted, fits) && fits && self.m.is_settled(key) {
      self.m.set(key, target);
    }
    let scale = self.m.px(key, target, spring) / full.0;
    let at = (
      self.m.px(across, off.0, spring),
      self.m.px(down, off.1, spring),
    );
    let rect = place(scale, at, full, self.room);
    let rests = [key, across, down]
      .into_iter()
      .all(|k| self.m.is_settled(k));
    if rests && !self.flight.flying {
      rect.snapped()
    } else {
      rect
    }
  }

  /// What is said instead of a picture.
  fn words(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
    let t = self.theme;
    let (title, failed) = match &self.state {
      State::Shown => return None,
      State::Nothing => ("Open a photo or a video from Explorer".into(), false),
      State::Failed(why) => (why.clone(), true),
      State::Opening(since) => {
        let since = *since;
        if since.elapsed() < QUICK {
          cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUICK).await;
            let _ = this.update(cx, |_, cx| cx.notify());
          })
          .detach();
          return None;
        }
        // The one before may still be seen.
        if self.sheets.iter().any(|s| s.frame.is_some()) {
          return None;
        }
        ("Opening…".into(), false)
      }
    };
    let buttons = failed.then(|| {
      let face = |glyph, label| Face {
        glyph: Some(glyph),
        label,
        tone: Tone::Quiet,
        enabled: true,
      };
      let with = button(
        self,
        &t,
        "with",
        face("open", "Open with…"),
        cx,
        |this, cx| {
          this.open_with(cx);
        },
      );
      let again = face("restart", "Try again");
      let again = button(self, &t, "again", again, cx, Self::again);
      let reveal = face("folder", "Show in Explorer");
      let reveal = button(self, &t, "reveal-failed", reveal, cx, |this, _| {
        this.reveal();
      });
      div()
        .flex()
        .gap(px(8.))
        .child(again)
        .child(with)
        .child(reveal)
    });
    Some(
      div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .child(
          div()
            .text_size(px(15.))
            .text_color(if failed { t.text } else { t.dim })
            .child(title),
        )
        .children(buttons)
        .into_any_element(),
    )
  }

  /// How close the picture is looked at: 1 when each of its pixels is one of
  /// the screen's.
  pub fn scale(&self) -> Option<f32> {
    let sheet = self.shown()?;
    sheet.frame.as_ref()?;
    Some(self.zoom.scale(self.full()?, self.room))
  }
}

/// How far the wheel was turned, in lines.
fn lines_of(e: &ScrollEvent) -> gpui::Point<f32> {
  let far = e.delta.pixel_delta(px(LINE));
  far.map(|v| f32::from(v) / LINE)
}

/// The same in notches, as far as a notch is the usual three lines.
pub fn turn_of(e: &ScrollEvent) -> f32 {
  (lines_of(e).y / 3.0).clamp(-2.0, 2.0)
}

/// A frame exactly there, in the screen's pixels: an element's place would be
/// rounded, and shake while it moves.
fn picture(frame: Arc<VideoFrame>, rect: Rect, scale: f32, radius: f32) -> impl IntoElement {
  canvas(
    |_, _, _| (),
    move |bounds, (), window, _| {
      let at = point(px(rect.at.0 / scale), px(rect.at.1 / scale));
      let there = Bounds {
        origin: bounds.origin + at,
        size: size(px(rect.size.0 / scale), px(rect.size.1 / scale)),
      };
      window.paint_video(there, Corners::all(px(radius)), frame);
    },
  )
  .absolute()
  .inset_0()
}
