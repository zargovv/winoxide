//! What is seen of a recording ([`crate::film`]): the bar, and the line around
//! what is recorded.

use std::path::Path;

use gpui::{
  AnyElement, Bounds, Context, Entity, Hsla, InteractiveElement, IntoElement, MouseButton,
  ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
  Window, canvas, div, fill, point, px, quad, size,
};
use lithe::{Anchors, Host, Motion, Pointer, SpringCfg, hp, interactive, mix, press_scale};
use shutter_core::{Pt, Rect};

use crate::film::{Film, State};
use crate::i18n::tr;
use crate::platform::{self, Monitor};
use crate::theme::{MONO_FONT, Theme, UI_FONT, filming, float_shadow};

/// The bar's height, and how much of its window is around it: for the shadow,
/// and for what a button does.
const TALL: f32 = 44.0;
const ROOM: f32 = 36.0;
/// No face of the bar is wider.
const WIDEST: f32 = 460.0;
const BTN: f32 = 32.0;
/// From what is recorded to the bar.
const GAP: f32 = 12.0;
/// The line around what is recorded.
const LINE: f32 = 2.0;

pub struct Place {
  pub window: Rect,
  /// The bar is under what is recorded, and what is said under the bar.
  pub below: bool,
}

/// Where the bar goes, in the desktop's pixels: under what is recorded, over
/// it, or, if it takes the whole screen, inside at the bottom.
#[must_use]
pub fn place(part: Rect, monitor: &Monitor) -> Place {
  let s = monitor.scale;
  let (tall, gap, room) = (TALL * s, GAP * s, ROOM * s);
  let work = monitor.work;
  let under = part.bottom() + gap;
  let over = part.y - gap - tall;
  let (y, below) = if under + tall + room <= work.bottom() {
    (under, true)
  } else if over - room >= work.y {
    (over, false)
  } else {
    (part.bottom().min(work.bottom()) - 2.0 * gap - tall, false)
  };
  let wide = (WIDEST + 2.0 * ROOM) * s;
  let x = part.center().x - wide / 2.0;
  let most = (work.right() - wide).max(work.x);
  Place {
    window: Rect::new(x.clamp(work.x, most), y - room, wide, tall + 2.0 * room).round(),
    below,
  }
}

/// The window for the line around `part`. None if all of it would be off the
/// screen.
#[must_use]
pub fn around(part: Rect, monitor: &Monitor) -> Option<Rect> {
  let by = (LINE * monitor.scale).ceil() + 1.0;
  let grown = Rect::new(
    part.x - by,
    part.y - by,
    part.w + 2.0 * by,
    part.h + 2.0 * by,
  );
  let seen = grown.intersect(&monitor.rect)?;
  (seen != part).then_some(seen)
}

/// `0:07`, `12:30`, `1:02:03`.
#[must_use]
pub fn clock(us: i64) -> String {
  let all = us / 1_000_000;
  let (h, m, s) = (all / 3600, all / 60 % 60, all % 60);
  if h > 0 {
    format!("{h}:{m:02}:{s:02}")
  } else {
    format!("{m}:{s:02}")
  }
}

/// What the bar is now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
  Live,
  Finishes,
  Kept,
  Failed,
}

impl Face {
  fn of(state: &State) -> Self {
    match state {
      State::Begins | State::Rolls | State::Paused => Self::Live,
      State::Finishes => Self::Finishes,
      State::Kept(_) => Self::Kept,
      State::Failed(_) => Self::Failed,
    }
  }

  const ALL: [Self; 4] = [Self::Live, Self::Finishes, Self::Kept, Self::Failed];
}

pub struct Bar {
  film: Entity<Film>,
  monitor: Monitor,
  /// Where its window is.
  at: Rect,
  below: bool,
  m: Motion,
  ptr: Pointer,
  anchors: Anchors,
  region: lithe::platform::InputRegion,
  /// Windows' number for its window.
  id: Option<isize>,
  /// It is dragged: where the pointer and the window were.
  drag: Option<(Pt, Rect)>,
  _film: Subscription,
}

impl Host for Bar {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Bar {
  pub fn new(
    film: Entity<Film>,
    monitor: Monitor,
    at: Rect,
    below: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("SHUTTER_REDUCED_MOTION"));
    Self {
      _film: cx.observe(&film, |_, _, cx| cx.notify()),
      film,
      monitor,
      at,
      below,
      m,
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      region: lithe::platform::InputRegion::default(),
      id: None,
      drag: None,
    }
  }

  /// Follows the pointer, on its screen.
  fn drag_to(&mut self, cx: &mut Context<Self>) {
    let (Some((from, was)), Some(id)) = (self.drag, self.id) else {
      return;
    };
    let now = platform::cursor_pos();
    let (work, room) = (self.monitor.rect, ROOM * self.monitor.scale);
    let place = |v: f32, least: f32, most: f32| v.clamp(least, most.max(least));
    let x = was.x + now.x - from.x;
    let y = was.y + now.y - from.y;
    self.at.x = place(x, work.x - room, work.right() - was.w + room).round();
    self.at.y = place(y, work.y - room, work.bottom() - was.h + room).round();
    let to = Pt::new(self.at.x, self.at.y);
    // Outside this update: Windows tells the window at once.
    cx.spawn(async move |_, _| platform::shift(id, to)).detach();
  }

  fn button(
    &mut self,
    key: &'static str,
    icon: &str,
    color: Option<Hsla>,
    t: &Theme,
    cx: &mut Context<Self>,
    act: fn(&mut Film, &mut Context<Film>),
  ) -> AnyElement {
    let (hover, press) = hp(self, key);
    let film = self.film.clone();
    let color = color.unwrap_or_else(|| mix(t.text_dim, t.text, hover));
    let body = div()
      .id(key)
      .size(px(BTN))
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .rounded(px(8.))
      .bg(Hsla {
        a: t.hover.a * hover,
        ..t.hover
      })
      .child(lithe::widgets::icon(icon, 18.0, color))
      .on_click(move |_, _, cx| film.update(cx, act));
    lithe::layer(interactive(key, body, cx))
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  /// Stop is what the bar is for.
  fn stop(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let key = "stop";
    let (hover, press) = hp(self, key);
    let film = self.film.clone();
    let lit = Hsla {
      l: (t.accent.l + 0.06).min(1.0),
      ..t.accent
    };
    let body = div()
      .id(key)
      .size(px(BTN))
      .flex_none()
      .flex()
      .items_center()
      .justify_center()
      .rounded(px(8.))
      .bg(mix(t.accent, lit, hover))
      .child(lithe::widgets::icon("stop", 18.0, t.on_accent))
      .on_click(move |_, _, cx| film.update(cx, Film::stop));
    lithe::layer(interactive(key, body, cx))
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  /// The light and the time: also what it is dragged by.
  fn time(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let film = self.film.read(cx);
    let (long, rolls) = (clock(film.long), film.state == State::Rolls);
    let ready = film.state != State::Begins;
    let on = self
      .m
      .spring("light", f32::from(u8::from(rolls)), SpringCfg::DEFAULT);
    let light = Hsla {
      a: 0.25 + 0.75 * on,
      ..t.accent
    };
    let text = if ready { t.text } else { t.text_dim };
    div()
      .id("time")
      .h_full()
      .flex()
      .items_center()
      .gap(px(9.))
      .pl(px(6.))
      .pr(px(8.))
      .child(
        div()
          .size(px(10.))
          .flex_none()
          .rounded_full()
          .border_2()
          .border_color(t.accent)
          .bg(light),
      )
      .child(
        div()
          .min_w(px(38.))
          .font_family(MONO_FONT)
          .text_size(px(14.))
          .text_color(text)
          .child(long),
      )
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(|b, _, _, _| b.drag = Some((platform::cursor_pos(), b.at))),
      )
      .into_any_element()
  }

  fn live(&mut self, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
    let film = self.film.read(cx);
    let (sound, microphone) = (film.sound, film.microphone);
    let paused = film.state == State::Paused;
    let off = Hsla {
      a: 0.55,
      ..t.text_dim
    };
    let heard = if sound { "heard" } else { "unheard" };
    let voice = if microphone {
      "microphone"
    } else {
      "nomicrophone"
    };
    let go = if paused { "record" } else { "pause" };
    let shade = |on: bool| Some(if on { t.text } else { off });
    div()
      .child(self.time(t, cx))
      .child(self.button("sound", heard, shade(sound), t, cx, Film::turn_sound))
      .child(self.button(
        "voice",
        voice,
        shade(microphone),
        t,
        cx,
        Film::turn_microphone,
      ))
      .child(
        div()
          .mx(px(4.))
          .w(px(1.))
          .h(px(18.))
          .flex_none()
          .bg(t.hairline),
      )
      .child(self.button("pause", go, paused.then_some(t.accent), t, cx, Film::pause))
      .child(self.stop(t, cx))
  }

  fn face(&mut self, face: Face, t: &Theme, cx: &mut Context<Self>) -> gpui::Div {
    let words = |text: String, color: Hsla| {
      div()
        .px(px(8.))
        .text_size(px(13.))
        .text_color(color)
        .whitespace_nowrap()
        .child(text)
    };
    let film = self.film.read(cx);
    let (state, long) = (film.state.clone(), film.long);
    let row = match face {
      Face::Live => self.live(t, cx),
      Face::Finishes => div().child(words(tr().finishes.into(), t.text_dim)),
      Face::Kept => {
        let bytes = if let State::Kept(bytes) = state {
          bytes
        } else {
          0
        };
        let said = crate::i18n::recorded(&clock(long), bytes);
        div()
          .child(words(said, t.text))
          .child(self.button("play", "play", None, t, cx, |f, cx| {
            f.lead(platform::view, cx);
          }))
          .child(self.button("edit", "edit", None, t, cx, |f, cx| {
            f.lead(platform::edit, cx);
          }))
          .child(self.button("show", "folder", None, t, cx, |f, cx| {
            f.lead(|path: &Path| platform::reveal(path), cx);
          }))
          .child(self.button("close", "close", None, t, cx, Film::leave))
      }
      Face::Failed => {
        let why = if let State::Failed(why) = state {
          why
        } else {
          String::new()
        };
        let said = format!("{}: {why}", tr().not_recorded);
        div()
          .child(words(said, t.text).max_w(px(WIDEST - 60.)).truncate())
          .child(self.button("close", "close", None, t, cx, Film::leave))
      }
    };
    row
      .h(px(TALL))
      .px(px(6.))
      .flex()
      .flex_none()
      .items_center()
      .gap(px(2.))
  }

  /// What the button under the pointer does, or what is wrong.
  fn said(&self, cx: &Context<Self>) -> Option<SharedString> {
    let film = self.film.read(cx);
    if let Some(why) = &film.deaf {
      return Some(why.clone().into());
    }
    let text = match self.ptr.hovered.as_ref()?.as_ref() {
      "sound" if film.sound => tr().sound_on,
      "sound" => tr().sound_off,
      "voice" if film.microphone => tr().microphone_on,
      "voice" => tr().microphone_off,
      "pause" if film.state == State::Paused => tr().go_on,
      "pause" => tr().pause,
      "stop" => tr().stop,
      "play" => tr().play,
      "edit" => tr().edit,
      "show" => tr().show_file,
      "close" => tr().close,
      _ => return None,
    };
    Some(text.into())
  }

  fn caption(&mut self, t: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
    let said = self.said(cx);
    let shown = f32::from(u8::from(said.is_some()));
    let shown = self.m.spring("said", shown, SpringCfg::SNAPPY);
    let said = said?;
    let top = if self.below {
      ROOM + TALL + 6.0
    } else {
      ROOM - 28.0
    };
    let label = div()
      .px_2()
      .h(px(22.))
      .flex()
      .items_center()
      .rounded(px(7.))
      .bg(Hsla {
        a: 0.95,
        ..t.raised
      })
      .max_w(px(WIDEST))
      .text_size(px(11.5))
      .text_color(t.text)
      .child(div().truncate().child(said));
    let row = div()
      .absolute()
      .top(px(top))
      .left_0()
      .w_full()
      .flex()
      .justify_center()
      .child(label);
    Some(lithe::layer(row).opacity(shown).into_any_element())
  }
}

impl Render for Bar {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    self.id = platform::window_id(window);
    let t = filming();
    let film = self.film.read(cx);
    let (now, there) = (Face::of(&film.state), film.open);
    let open = self
      .m
      .spring_from("open", 0.0, f32::from(u8::from(there)), SpringCfg::DEFAULT);
    let key = |face: Face| format!("face:{}", face as u8);
    let wide = self.anchors.get(&key(now)).map(|b| f32::from(b.size.width));
    // It is as wide as what it says, once that is known.
    let to = wide.unwrap_or(self.m.value("wide").unwrap_or(240.0));
    let wide = self.m.spring_from("wide", to, to, SpringCfg::DEFAULT);
    let all = f32::from(window.viewport_size().width);
    let body = Bounds::new(
      point(px((all - wide) / 2.0), px(ROOM)),
      size(px(wide), px(TALL)),
    );
    let mut inside = div()
      .id("bar")
      .absolute()
      .left(px(body.origin.x.as_f32().floor()))
      .top(px(ROOM))
      .w(px(wide.ceil() + 1.0))
      .h(px(TALL))
      .overflow_hidden()
      .occlude()
      .on_hover(cx.listener(|b, on: &bool, _, cx| {
        b.film.update(cx, |f, _| f.held = *on);
      }));
    for layer in self.m.swap("face", now as u64) {
      let face = Face::ALL[layer.id as usize % Face::ALL.len()];
      let style = lithe::swap_style(layer, self.m.reduced());
      let mut row = self.face(face, &t, cx);
      if layer.current {
        row = row.child(self.anchors.track(key(face)));
      }
      let row = div()
        .absolute()
        .top_0()
        .left_0()
        .w(px(wide.ceil() + 1.0))
        .flex()
        .justify_center()
        .child(row.relative());
      inside = inside.child(
        lithe::layer(row)
          .opacity(style.opacity)
          .blur(style.blur)
          .offset(body.origin.x.as_f32().fract(), style.dy),
      );
    }
    let caption = self.caption(&t, cx);
    let (region, dragged) = (body, self.drag.is_some());
    self.region.set(&[region], px(ROOM), window, cx);
    self.m.end_frame(window);
    let whole = div()
      .size_full()
      .relative()
      .child(surface(body, &t))
      .child(inside)
      .children(caption);
    div()
      .size_full()
      .font_family(UI_FONT)
      .child(lithe::press_guard(cx))
      .child(lithe::captured(
        cx,
        dragged,
        |b: &mut Self, _, cx| b.drag_to(cx),
        |b: &mut Self, _, _| b.drag = None,
      ))
      .child(
        lithe::layer(whole)
          .scale(0.92 + 0.08 * open)
          .opacity(open.clamp(0.0, 1.0)),
      )
  }
}

/// The bar's body, painted at its exact size.
fn surface(at: Bounds<Pixels>, t: &Theme) -> impl IntoElement + use<> {
  let t = *t;
  canvas(
    |_, _, _| {},
    move |all, (), window, _| {
      let at = Bounds::new(all.origin + at.origin, at.size);
      let round = gpui::Corners::all(px(12.));
      window.paint_drop_shadows(at, round, &float_shadow(1.0));
      window.paint_quad(quad(
        at,
        round,
        Hsla {
          a: 0.97,
          ..t.raised
        },
        px(1.),
        t.hairline,
        gpui::BorderStyle::Solid,
      ));
    },
  )
  .absolute()
  .inset_0()
  .size_full()
}

/// The line around what is recorded. The pointer goes through it.
pub struct Edge {
  film: Entity<Film>,
  /// What is recorded, in the window's own pixels.
  within: Rect,
  scale: f32,
  m: Motion,
  _film: Subscription,
}

impl Edge {
  pub fn new(film: Entity<Film>, within: Rect, scale: f32, cx: &mut Context<Self>) -> Self {
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("SHUTTER_REDUCED_MOTION"));
    Self {
      _film: cx.observe(&film, |_, _, cx| cx.notify()),
      film,
      within,
      scale,
      m,
    }
  }
}

impl Render for Edge {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let film = self.film.read(cx);
    let (edged, rolls) = (film.is_edged(), film.state == State::Rolls);
    let shown = self
      .m
      .spring_from("shown", 0.0, f32::from(u8::from(edged)), SpringCfg::DEFAULT);
    let on = self
      .m
      .spring("on", f32::from(u8::from(rolls)), SpringCfg::DEFAULT);
    self.m.end_frame(window);
    let theme = filming();
    let color = Hsla {
      a: (0.45 + 0.55 * on) * shown.clamp(0.0, 1.0),
      ..mix(theme.text_dim, theme.accent, on)
    };
    let (within, scale) = (self.within, self.scale);
    canvas(
      |_, _, _| {},
      move |all, (), window, _| {
        let line = LINE;
        let [x, y, w, h] = [within.x, within.y, within.w, within.h].map(|v| v / scale);
        let sides = [
          (x - line, y - line, w + 2.0 * line, line),
          (x - line, y + h, w + 2.0 * line, line),
          (x - line, y, line, h),
          (x + w, y, line, h),
        ];
        for (x, y, w, h) in sides {
          let side = Bounds::new(all.origin + point(px(x), px(y)), size(px(w), px(h)));
          window.paint_quad(fill(side, color));
        }
      },
    )
    .size_full()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn monitor(scale: f32) -> Monitor {
    Monitor {
      index: 0,
      rect: Rect::new(0.0, 0.0, 1920.0, 1080.0),
      work: Rect::new(0.0, 0.0, 1920.0, 1040.0),
      scale,
      primary: true,
    }
  }

  #[test]
  fn the_bar_goes_where_there_is_room() {
    let m = monitor(1.0);
    let under = place(Rect::new(600.0, 200.0, 600.0, 400.0), &m);
    assert!(under.below);
    assert!(under.window.y + ROOM >= 600.0 + GAP);
    let over = place(Rect::new(600.0, 500.0, 600.0, 530.0), &m);
    assert!(!over.below);
    assert!(over.window.bottom() - ROOM <= 500.0 - GAP);
    let whole = place(m.rect, &m).window;
    assert!(whole.bottom() - ROOM < 1040.0 && whole.y > 900.0);
    // Never off the screen's sides.
    let corner = place(Rect::new(0.0, 100.0, 80.0, 80.0), &m);
    assert!(corner.window.x >= 0.0);
  }

  #[test]
  fn a_whole_screen_has_no_line_around_it() {
    let m = monitor(1.5);
    assert_eq!(around(m.rect, &m), None);
    let half = around(Rect::new(0.0, 0.0, 960.0, 1080.0), &m);
    assert_eq!(half, Some(Rect::new(0.0, 0.0, 964.0, 1080.0)));
  }

  #[test]
  fn time_is_said_in_hours_only_when_there_are_any() {
    assert_eq!(clock(7_900_000), "0:07");
    assert_eq!(clock(750_000_000), "12:30");
    assert_eq!(clock(3_723_000_000), "1:02:03");
  }
}
