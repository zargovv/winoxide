//! In full screen the controls are out of sight. What a key changes there is
//! said for a moment on the picture.

use std::time::{Duration, Instant};

use gpui::{
  AnyElement, Bounds, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _,
  canvas, div, fill, px, size,
};
use lithe::widgets::{icon, rolling_text};
use lithe::{Key, SpringCfg, layer};
use look::{FONT, Theme};

use crate::app::Viewer;
use crate::bar::{HEAD, clock};

const LASTS: Duration = Duration::from_millis(1200);
/// Words take longer to read.
const READS: Duration = Duration::from_millis(3000);
const HIGH: f32 = 44.0;
const LEVEL: (f32, f32) = (110.0, 4.0);

/// What was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
  Sound,
  Play,
  Time,
  Repeat,
  Zoom,
  Note,
}

const ALL: [What; 6] = [
  What::Sound,
  What::Play,
  What::Time,
  What::Repeat,
  What::Zoom,
  What::Note,
];

#[derive(Default)]
pub struct Readout {
  now: Option<(What, Instant)>,
  /// How far it was skipped in one go, in seconds.
  skipped: f64,
  pub note: SharedString,
}

impl Readout {
  fn shown(&self, now: Instant) -> Option<What> {
    let (what, until) = self.now?;
    (until > now).then_some(what)
  }

  /// Skips in the same direction add up while they are read.
  fn skip(&mut self, by: f64, now: Instant) {
    let goes_on = self.shown(now) == Some(What::Time) && self.skipped * by > 0.0;
    self.skipped = if goes_on { self.skipped + by } else { by };
  }
}

impl Viewer {
  /// Says what was changed, where nothing else does.
  pub fn read_out(&mut self, what: What, cx: &mut Context<Self>) {
    if !self.screen.is_on() {
      return;
    }
    let lasts = if what == What::Note { READS } else { LASTS };
    self.readout.now = Some((what, Instant::now() + lasts));
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(lasts).await;
      let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
    cx.notify();
  }

  pub fn read_skip(&mut self, by: f64, cx: &mut Context<Self>) {
    self.readout.skip(by, Instant::now());
    self.read_out(What::Time, cx);
  }

  /// One over the other: one thing that was changed fades into the next.
  pub fn readouts(&mut self) -> Vec<AnyElement> {
    let t = Theme::of(gpui::WindowAppearance::Dark);
    let now = self.readout.shown(Instant::now());
    let now = now.filter(|_| self.screen.is_on());
    let frame = self.flight.frame;
    let mut out = Vec::new();
    for (i, what) in (0_u64..).zip(ALL) {
      let key = Key::from(("readout", i));
      let on = f32::from(u8::from(now == Some(what)));
      let seen = self.m.spring(key, on, SpringCfg::SNAPPY).clamp(0.0, 1.0);
      if seen < 0.02 {
        continue;
      }
      let body = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(HIGH))
        .max_w(px(560.))
        .px(px(16.))
        .rounded(px(14.))
        .bg(t.raised.opacity(0.94))
        .shadow(vec![look::shadow(t.shadow, 1.0)])
        .text_size(px(15.))
        .text_color(t.text)
        .children(self.said(what, &t));
      let there = seen * self.flight.share.clamp(0.0, 1.0);
      let body = layer(body).opacity(there).offset(0.0, (seen - 1.0) * 8.0);
      out.push(
        div()
          .absolute()
          .left(frame.left())
          .top(frame.top() + px(HEAD + 16.0))
          .w(frame.size.width)
          .flex()
          .justify_center()
          .child(body)
          .into_any_element(),
      );
    }
    out
  }

  fn said(&mut self, what: What, t: &Theme) -> Vec<AnyElement> {
    let glyph = |name| icon(name, 18.0, t.text).into_any_element();
    let words = |text: &'static str| div().child(text).into_any_element();
    match what {
      What::Sound => {
        let volume = if self.sound.muted {
          0.0
        } else {
          self.sound.volume
        };
        let text = if self.sound.muted {
          "Muted".into()
        } else {
          format!("{}%", (volume * 100.0).round())
        };
        let level = self
          .m
          .spring("readout:level", volume, SpringCfg::SNAPPY)
          .clamp(0.0, 1.0);
        vec![
          self.sounding(t.text),
          line(level, t).into_any_element(),
          div()
            .w(px(46.))
            .child(self.rolls("readout:sound", &text, t))
            .into_any_element(),
        ]
      }
      What::Play if self.clock.playing => vec![glyph("play"), words("Playing")],
      What::Play => vec![glyph("pause"), words("Paused")],
      What::Repeat if self.repeat => vec![glyph("repeat"), words("Repeats")],
      What::Repeat => vec![glyph("repeat"), words("Plays once")],
      What::Time => {
        let (at, length, by) = (self.clock.at, self.length(), self.readout.skipped);
        let long = length >= 3600.0;
        let time = self.rolls("readout:time", &clock(at, long), t);
        let of = div()
          .text_color(t.dim)
          .child(format!("of {}", clock(length, long)));
        let mut all = vec![time, of.into_any_element()];
        if by.abs() > 0.0 {
          let by = format!("{}{} s", if by < 0.0 { "−" } else { "+" }, by.abs());
          all.insert(0, self.rolls("readout:by", &by, t));
        }
        all
      }
      What::Zoom => {
        let share = (self.scale().unwrap_or(1.0) * 100.0).round();
        let closer = if self.zoom.is_fit() {
          "farther"
        } else {
          "closer"
        };
        let share = self.rolls("readout:zoom", &format!("{share}%"), t);
        vec![glyph(closer), share]
      }
      What::Note => vec![
        div()
          .min_w_0()
          .truncate()
          .child(self.readout.note.clone())
          .into_any_element(),
      ],
    }
  }

  fn rolls(&mut self, key: &'static str, text: &str, t: &Theme) -> AnyElement {
    rolling_text(self, key, text, 15.0, t.text, FONT, SpringCfg::SNAPPY).into_any_element()
  }
}

/// How loud it is, as a line that is so far full.
fn line(level: f32, t: &Theme) -> impl gpui::IntoElement + use<> {
  let (under, over) = (t.text.opacity(0.22), t.accent);
  canvas(
    |_, _, _| (),
    move |bounds, (), window, _| {
      let round = px(LEVEL.1 / 2.0);
      window.paint_quad(fill(bounds, under).corner_radii(round));
      let wide = px((LEVEL.0 * level).max(LEVEL.1));
      if level > 0.001 {
        let part = Bounds::new(bounds.origin, size(wide, bounds.size.height));
        window.paint_quad(fill(part, over).corner_radii(round));
      }
    },
  )
  .flex_none()
  .w(px(LEVEL.0))
  .h(px(LEVEL.1))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn skips_add_up_while_they_are_read() {
    let (mut r, t) = (Readout::default(), Instant::now());
    let skip = |r: &mut Readout, by: f64, ms: u64| {
      let now = t + Duration::from_millis(ms);
      r.skip(by, now);
      r.now = Some((What::Time, now + LASTS));
      r.skipped as i32
    };
    assert_eq!(skip(&mut r, 5.0, 0), 5);
    assert_eq!(skip(&mut r, 5.0, 300), 10);
    assert_eq!(skip(&mut r, -5.0, 600), -5, "the other way");
    assert_eq!(skip(&mut r, -5.0, 5000), -5, "long after");
  }
}
