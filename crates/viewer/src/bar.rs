//! What is around the picture: its name above, and below what can be done with
//! it. In full screen both lie over the picture, and go when the hand rests.

use std::time::Instant;

use gpui::{
  AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, ScrollEvent,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, div,
  prelude::FluentBuilder as _, px,
};
use lithe::slider::{Sliders, slider};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon, rolling_text};
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale};
use look::{FONT, Theme};
use viewer_core::Kind;

use crate::app::{LOUDER, Viewer, file_name};
use crate::stage::turn_of;
use crate::zoom::STEP;

pub const HEAD: f32 = 44.0;
pub const BAR: f32 = 60.0;
/// In full screen.
const WIDEST: f32 = 860.0;
const VOLUME: f32 = 84.0;

type Act = fn(&mut Viewer, &mut Window, &mut Context<Viewer>);

/// A button: its glyph, and whether it does something, or is on.
#[derive(Clone, Copy)]
struct Knob {
  glyph: &'static str,
  enabled: bool,
  on: bool,
}

const fn knob(glyph: &'static str) -> Knob {
  Knob {
    glyph,
    enabled: true,
    on: false,
  }
}

/// How long one of the two ways to lay out the controls is seen on the way to
/// full screen.
const HANDS_OVER: f32 = 0.4;

impl Viewer {
  /// Whether the controls are those of full screen. On the way there those of
  /// the window go first, and back they come last.
  fn is_large(&self) -> bool {
    self.flight.share > 0.5
  }

  /// How much of either is there.
  fn there(&self) -> f32 {
    let share = self.flight.share;
    let far: f32 = if self.is_large() { 1.0 - share } else { share };
    (1.0 - far / HANDS_OVER).clamp(0.0, 1.0)
  }

  /// What is over a picture in full screen is always on black.
  pub fn ink(&self) -> Theme {
    if self.is_large() {
      Theme::of(gpui::WindowAppearance::Dark)
    } else {
      self.theme
    }
  }

  fn knob(
    &mut self,
    t: &Theme,
    key: &'static str,
    face: Knob,
    cx: &Context<Self>,
    act: Act,
  ) -> AnyElement {
    let (hover, press) = if face.enabled {
      hp(self, key)
    } else {
      (0.0, 0.0)
    };
    let ink = if !face.enabled {
      t.faint.opacity(0.5)
    } else if face.on {
      t.accent
    } else {
      mix(t.dim, t.text, hover)
    };
    let ink = self.m.color(key, ink, SpringCfg::SNAPPY);
    let el = div()
      .id(key)
      .flex_none()
      .size(px(34.))
      .rounded(px(8.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover))
      .child(icon(face.glyph, 18.0, ink));
    let el = if face.enabled {
      let heard = cx.listener(move |this, _, window, cx| act(this, window, cx));
      interactive(key, el, cx).on_click(heard)
    } else {
      el
    };
    layer(el).scale(press_scale(press, 0.08)).into_any_element()
  }

  /// The name, and which one of the folder it is.
  pub fn head(&mut self, window: &Window, cx: &Context<Self>) -> AnyElement {
    let t = self.ink();
    let full = self.is_large();
    let frame = self.flight.frame;
    let seen = self.seen(full) * self.there();
    let captions = (cfg!(target_os = "windows") && !full).then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
    let name = self.path.as_deref().map(file_name);
    let told = self
      .notice
      .as_ref()
      // In full screen it is said on the picture.
      .filter(|(_, until)| !full && *until > Instant::now());
    let beside: Option<SharedString> = if let Some((text, _)) = told {
      Some(text.clone())
    } else {
      let count = self.folder.files.len();
      let place = self.path.as_deref().and_then(|p| self.folder.place(p));
      let place = place.filter(|_| count > 1);
      place.map(|i| format!("{} of {count}", i + 1).into())
    };
    let el = div()
      .absolute()
      .top(frame.top())
      .left(frame.left())
      .w(frame.size.width)
      .h(px(HEAD))
      .when(!full, |el| {
        el.child(
          div()
            .absolute()
            .inset_0()
            .window_control_area(WindowControlArea::Drag),
        )
      })
      .child(
        div()
          .absolute()
          .left(px(16.))
          .right(px(if full { 16. } else { caption_width() + 12. }))
          .top_0()
          .bottom_0()
          .flex()
          .items_center()
          .gap(px(10.))
          .child(
            div()
              .min_w_0()
              .truncate()
              .text_color(t.text)
              .child(name.unwrap_or_else(|| "Viewer".into())),
          )
          .children(beside.map(|b| div().flex_none().text_color(t.faint).child(b))),
      )
      .children(captions);
    if full {
      let el = el.bg(gpui::linear_gradient(
        180.0,
        gpui::linear_color_stop(gpui::black().opacity(0.6), 0.0),
        gpui::linear_color_stop(gpui::black().opacity(0.0), 1.0),
      ));
      return layer(el).opacity(seen).into_any_element();
    }
    layer(el).opacity(seen).into_any_element()
  }

  /// How much of what is over the picture is seen.
  fn seen(&mut self, full: bool) -> f32 {
    let awake = f32::from(u8::from(self.is_awake(full)));
    let seen = self.m.spring("awake", awake, SpringCfg::DEFAULT);
    seen.clamp(0.0, 1.0)
  }

  pub fn bar(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.ink();
    let full = self.is_large();
    let frame = self.flight.frame;
    let seen = self.seen(full) * self.there();
    let video = self.is_video();
    let wide = f32::from(frame.size.width);
    let row = div()
      .id("bar")
      .occlude()
      .h(px(48.))
      .px(px(8.))
      .flex()
      .items_center()
      .gap(px(2.));
    let before = Knob {
      enabled: self.can_go(-1),
      ..knob("previous")
    };
    let after = Knob {
      enabled: self.can_go(1),
      ..knob("next")
    };
    let mut row = row.child(self.knob(&t, "before", before, cx, |this, _, cx| this.go(-1, cx)));
    if video {
      let glyph = if self.clock.playing { "pause" } else { "play" };
      row = row.child(self.knob(&t, "toggle", knob(glyph), cx, |this, _, cx| {
        this.toggle_play(cx);
      }));
    }
    row = row.child(self.knob(&t, "after", after, cx, |this, _, cx| this.go(1, cx)));
    row = if video {
      self.film(&t, row, cx)
    } else {
      self.photo(&t, row, cx)
    };
    let there = Knob {
      enabled: self.path.is_some(),
      ..knob("folder")
    };
    let gone = Knob {
      glyph: "trash",
      ..there
    };
    let screen = knob(if full { "window-again" } else { "full" });
    row = row
      .child(self.knob(&t, "reveal", there, cx, |this, _, _| this.reveal()))
      .child(self.knob(&t, "recycle", gone, cx, |this, _, cx| this.recycle(cx)))
      .child(self.knob(&t, "screen", screen, cx, |this, _, cx| {
        this.toggle_full(cx);
      }));
    if !full {
      let top = frame.bottom() - px(BAR - (BAR - 48.0) / 2.0);
      return div()
        .absolute()
        .left(frame.left() + px(4.))
        .top(top)
        .w(frame.size.width - px(8.))
        .when(seen > 0.02, |el| el.child(layer(row).opacity(seen)))
        .into_any_element();
    }
    let held = (wide - 48.0).min(WIDEST);
    let body = row
      .w(px(held))
      .rounded(px(14.))
      .bg(t.raised.opacity(0.94))
      .shadow(vec![look::shadow(t.shadow, 1.0)]);
    let body = layer(body).opacity(seen).offset(0.0, (1.0 - seen) * 10.0);
    div()
      .absolute()
      .left(frame.left() + px(((wide - held) / 2.0).round()))
      .top(frame.bottom() - px(24. + 48.))
      // Gone, it is not in the way of the picture.
      .when(seen > 0.02, |el| el.child(body))
      .into_any_element()
  }

  /// Of a video: the time, and the sound.
  fn film(
    &mut self,
    t: &Theme,
    row: gpui::Stateful<gpui::Div>,
    cx: &Context<Self>,
  ) -> gpui::Stateful<gpui::Div> {
    let length = self.length();
    let at = self.dragged.unwrap_or(self.clock.at);
    let share = if length > 0.0 {
      (at / length) as f32
    } else {
      0.0
    };
    let long = length >= 3600.0;
    let now = rolling_text(
      self,
      "time",
      &clock(at, long),
      12.0,
      t.text,
      FONT,
      SpringCfg::SNAPPY,
    );
    let line = slider(
      self,
      sliders,
      "seek",
      share,
      t.slider(),
      cx,
      |this, share, cx| {
        let to = f64::from(share) * this.length();
        this.dragged = Some(to);
        this.seek(to, false, cx);
      },
    );
    let quiet = self.sound.muted || self.sound.volume <= 0.0;
    let sound = self.speaker(t, cx);
    let shown = if quiet { 0.0 } else { self.sound.volume };
    let volume = slider(
      self,
      sliders,
      "volume",
      shown,
      t.slider(),
      cx,
      Self::set_volume,
    );
    // The wheel over either makes it louder.
    let sound = div()
      .id("sound")
      .flex()
      .flex_none()
      .items_center()
      .child(sound)
      .child(div().flex_none().w(px(VOLUME)).mr(px(8.)).child(volume))
      .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
        this.set_volume(this.sound.volume + turn_of(e) * LOUDER, cx);
        cx.stop_propagation();
      }));
    // That there is more of it than is seen is said, with the way back.
    let close = self.scale().filter(|_| !self.zoom.is_fit());
    let close = close.map(|scale| self.closeness(t, scale, cx));
    let again = Knob {
      on: self.repeat,
      ..knob("repeat")
    };
    let again = self.knob(t, "again", again, cx, |this, _, cx| this.toggle_repeat(cx));
    row
      .child(div().flex_none().ml(px(10.)).child(now))
      .child(div().flex_1().min_w_0().mx(px(12.)).child(line))
      .child(
        div()
          .flex_none()
          .mr(px(8.))
          .text_size(px(12.))
          .text_color(t.dim)
          .child(clock(length, long)),
      )
      .children(close)
      .child(sound)
      .child(again)
  }

  /// How close it is looked at, which a click changes.
  fn closeness(&mut self, t: &Theme, scale: f32, cx: &Context<Self>) -> AnyElement {
    let share = format!("{}%", (scale * 100.0).round());
    let share = rolling_text(self, "share", &share, 12.0, t.text, FONT, SpringCfg::SNAPPY);
    let (hover, _) = hp(self, "fit");
    let fit = div()
      .id("fit")
      .flex_none()
      .w(px(56.))
      .h(px(30.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover))
      .child(share);
    let heard = cx.listener(|this, _, _, cx| this.zoom_toggle(cx));
    interactive("fit", fit, cx)
      .on_click(heard)
      .into_any_element()
  }

  /// A speaker with as many waves as it is loud, or crossed out.
  pub fn sounding(&mut self, ink: Hsla) -> AnyElement {
    let volume = self.sound.volume;
    let quiet = self.sound.muted || volume <= 0.0;
    let parts = [
      ("wave", !quiet),
      ("wave-far", !quiet && volume > 0.5),
      ("cross", quiet),
    ];
    let waves = parts.map(|(glyph, on)| {
      let on = f32::from(u8::from(on));
      let seen = self.m.spring(glyph, on, SpringCfg::SNAPPY).clamp(0.0, 1.0);
      let part = icon(glyph, 18.0, ink.opacity(seen));
      div().absolute().inset_0().child(part)
    });
    div()
      .relative()
      .flex_none()
      .size(px(18.))
      .child(icon("speaker", 18.0, ink))
      .children(waves)
      .into_any_element()
  }

  fn speaker(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let (hover, press) = hp(self, "mute");
    let sounding = self.sounding(mix(t.dim, t.text, hover));
    let el = div()
      .id("mute")
      .flex_none()
      .size(px(34.))
      .rounded(px(8.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover))
      .child(sounding);
    let heard = cx.listener(|this, _, _, cx| this.toggle_mute(cx));
    layer(interactive("mute", el, cx).on_click(heard))
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  /// Of a photo: how close it is looked at.
  fn photo(
    &mut self,
    t: &Theme,
    row: gpui::Stateful<gpui::Div>,
    cx: &Context<Self>,
  ) -> gpui::Stateful<gpui::Div> {
    let scale = self.scale();
    let facts = self.shown().map(|s| s.facts);
    let about = facts.filter(|_| scale.is_some()).map(|f| {
      let (wide, tall) = f.size;
      format!("{wide} × {tall}")
    });
    let row = row.child(
      div()
        .flex_1()
        .min_w_0()
        .ml(px(10.))
        .truncate()
        .text_size(px(12.))
        .text_color(t.dim)
        .children(about),
    );
    let Some(scale) = scale else { return row };
    let farther = Knob {
      enabled: !self.zoom.is_fit(),
      ..knob("farther")
    };
    let farther = self.knob(t, "farther", farther, cx, |this, _, cx| {
      this.zoom_by(1.0 / STEP, (0.0, 0.0), cx);
    });
    let closer = self.knob(t, "closer", knob("closer"), cx, |this, _, cx| {
      this.zoom_by(STEP, (0.0, 0.0), cx);
    });
    let fit = self.closeness(t, scale, cx);
    let still = facts.is_some_and(|f| f.kind == Kind::Photo);
    let rotate = still.then(|| {
      self.knob(t, "rotate", knob("rotate"), cx, |this, _, cx| {
        this.rotate(cx);
      })
    });
    row
      .child(farther)
      .child(fit)
      .child(closer)
      .child(div().w(px(10.)))
      .children(rotate)
  }
}

fn sliders(this: &mut Viewer) -> &mut Sliders {
  &mut this.sliders
}

/// A time as it is read, with hours if the whole has any.
pub fn clock(seconds: f64, long: bool) -> String {
  let all = seconds.max(0.0) as u64;
  let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
  if long {
    format!("{hours}:{minutes:02}:{seconds:02}")
  } else {
    format!("{}:{seconds:02}", all / 60)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn times_are_read_as_usual() {
    assert_eq!(clock(0.0, false), "0:00");
    assert_eq!(clock(75.9, false), "1:15");
    assert_eq!(clock(75.0, true), "0:01:15");
    assert_eq!(clock(7384.0, true), "2:03:04");
    assert_eq!(clock(-1.0, false), "0:00");
  }
}
