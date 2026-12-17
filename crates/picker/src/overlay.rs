//! One window over each screen. It shows the screen as it was, and the card
//! if the pointer is there.

use std::sync::Arc;

use gpui::{
  Context, Corners, CursorStyle, Entity, FocusHandle, InteractiveElement as _, IntoElement,
  KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point,
  Render, RenderImage, ScrollDelta, ScrollEvent, Styled as _, Subscription, Window, canvas, div,
};
use lithe::{Host, Motion, Pointer};
use look::{FONT, Theme};
use screen::Monitor;
use shutter_core::Pt;

use crate::app::{Phase, Picker};
use crate::lens::Lens;

pub struct Overlay {
  pub picker: Entity<Picker>,
  pub monitor: Monitor,
  pub focus: FocusHandle,
  pub m: Motion,
  ptr: Pointer,
  /// The box as it was drawn last.
  pub lens: Option<(Lens, Arc<RenderImage>)>,
  /// Which of the picks was seen here.
  seen: u32,
  _changes: Subscription,
}

impl Host for Overlay {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Overlay {
  pub fn new(picker: Entity<Picker>, monitor: Monitor, cx: &mut Context<Self>) -> Self {
    let changes = cx.observe(&picker, |_, _, cx| cx.notify());
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    Self {
      picker,
      monitor,
      focus: cx.focus_handle(),
      m,
      ptr: Pointer::default(),
      lens: None,
      seen: 0,
      _changes: changes,
    }
  }

  /// The pixel of all the screens under a point of this window.
  fn pixel(&self, at: Point<Pixels>) -> Pt {
    let Monitor { rect, scale, .. } = self.monitor;
    // A place between two pixels is a rounding error, not the one before.
    let one = |v: Pixels, long: f32| (f32::from(v) * scale + 0.01).floor().clamp(0.0, long - 1.0);
    Pt::new(rect.x + one(at.x, rect.w), rect.y + one(at.y, rect.h))
  }

  fn moved(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
    let at = self.pixel(e.position);
    self.picker.update(cx, |p, cx| p.point(at, cx));
  }

  fn pressed(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    let at = self.pixel(e.position);
    self.picker.update(cx, |p, cx| match (e.button, &p.phase) {
      (MouseButton::Left, Phase::Picking) => {
        p.point(at, cx);
        p.copy(p.choices.copied, cx);
      }
      // Beside the list: on with it, from here.
      (MouseButton::Left | MouseButton::Right, Phase::Formats) => {
        p.toggle_formats(cx);
        p.point(at, cx);
      }
      (MouseButton::Right, Phase::Picking) => {
        p.point(at, cx);
        p.toggle_formats(cx);
      }
      _ => {}
    });
  }

  fn turned(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
    let by = match e.delta {
      ScrollDelta::Lines(by) => by.y.signum() * by.y.abs().clamp(1.0, 3.0).floor(),
      ScrollDelta::Pixels(by) => f32::from(by.y) / 40.0,
    };
    self.picker.update(cx, |p, cx| p.turn(by, cx));
  }

  fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    let far = if e.keystroke.modifiers.shift {
      10.0
    } else {
      1.0
    };
    let key = e.keystroke.key.as_str();
    self.picker.update(cx, |p, cx| match key {
      "escape" => p.back(cx),
      "enter" | "c" => p.copy(p.choices.copied, cx),
      "space" | "tab" if !e.is_held => p.toggle_formats(cx),
      "left" => p.step(-far, 0.0, cx),
      "right" => p.step(far, 0.0, cx),
      "up" => p.step(0.0, -far, cx),
      "down" => p.step(0.0, far, cx),
      "+" | "=" => p.turn(1.0, cx),
      "-" => p.turn(-1.0, cx),
      _ => {}
    });
    cx.stop_propagation();
  }

  /// The screen as it was.
  fn sheet(&mut self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
    let picker = self.picker.read(cx);
    let sheets = &picker.frozen.as_ref()?.sheets;
    let sheet = sheets
      .iter()
      .find(|s| s.monitor.rect == self.monitor.rect)?;
    let image = sheet.image.clone();
    let drawn = canvas(
      |_, _, _| (),
      move |all, (), window, _| {
        // Refused only if it doesn't fit the graphics card: the screen itself
        // is behind it.
        let _ = window.paint_image(all, all, Corners::default(), image, 0, false);
      },
    );
    Some(drawn.absolute().size_full())
  }
}

impl Render for Overlay {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let t = Theme::of(window.appearance());
    let picker = self.picker.read(cx);
    let phase = picker.phase.clone();
    if self.seen != picker.count {
      self.seen = picker.count;
      picker.drawn();
      self.unfolded();
    }
    let sheet = self.sheet(cx);
    let card = self.card(&t, window, cx);
    let root = div()
      .id("overlay")
      .relative()
      .size_full()
      .overflow_hidden()
      .cursor(if phase == Phase::Picking {
        CursorStyle::Crosshair
      } else {
        CursorStyle::Arrow
      })
      .font_family(FONT)
      .text_color(t.text)
      .track_focus(&self.focus)
      .on_key_down(cx.listener(Self::key))
      .on_mouse_move(cx.listener(Self::moved))
      .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
      .on_mouse_down(MouseButton::Right, cx.listener(Self::pressed))
      .on_scroll(cx.listener(Self::turned))
      .child(lithe::press_guard(cx))
      .children(sheet)
      .children(card);
    self.m.end_frame(window);
    root
  }
}
