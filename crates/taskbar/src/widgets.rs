//! The widgets at the left of the bar. Each says itself when it is there, how
//! wide it is, and what it looks like; the rest (the ground, coming and going,
//! being tucked away) is the bar's.

use gpui::{
  AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
  ScrollEvent, StatefulInteractiveElement as _, Styled as _, div, px,
};
use lithe::{SpringCfg, hp, interactive, interactive_in, layer, mix, press_scale};
use look::Theme;

use crate::bar::View;
use crate::draw::on;
use crate::plan::BUTTON;
use crate::sky::{self, WEATHER};
use crate::state::State;
use crate::strip::PLACE;

pub struct Widget {
  /// What it goes by, and its button.
  pub id: &'static str,
  /// How wide it is now. None: it isn't there.
  wide: fn(&State, &App) -> Option<f32>,
  /// Drawn that wide, and as tall as a button. While it goes, too.
  draw: fn(&mut View, f32, &Theme, &mut Context<View>) -> Option<AnyElement>,
}

/// All there are, from the left.
const ALL: &[Widget] = &[
  Widget {
    id: WEATHER,
    wide: sky::wide,
    draw: |v, wide, t, cx| Some(sky::draw(v, wide, t, cx)),
  },
  Widget {
    id: PLAYS,
    wide: |s, _| s.playing().map(|_| 252.0),
    draw: plays,
  },
];
pub const PLAYS: &str = "widget:plays";
/// What opens all that plays.
pub const MEDIA: &str = "media";
/// How wide that is, how many it shows at most, and how far the wheel goes
/// for the next.
const DOTS: f32 = 18.0;
const MOST: usize = 4;
const NOTCH: f32 = 60.0;

/// What plays. A click brings its app forward.
fn plays(v: &mut View, wide: f32, t: &Theme, cx: &mut Context<View>) -> Option<AnyElement> {
  let now = v.state.read(cx).playing();
  let all = v.state.read(cx).media.len();
  let many = on(all > 1);
  let many = v.m.px("widget:many", many * DOTS, SpringCfg::DEFAULT);
  let strip = v.strip(PLACE, Some(PLAYS), now, wide - many, t, cx)?;
  let dots = (many > 1.0).then(|| v.dots(many / DOTS, t, cx));
  let (hover, press) = hp(v, PLAYS);
  let el = div()
    .id(PLAYS)
    .relative()
    .w(px(wide))
    .h(px(BUTTON))
    .rounded(px(9.))
    .bg(t.row.opacity((hover * 0.6 + press * 0.2).clamp(0.0, 1.0)))
    .child(v.anchors.track(PLAYS.to_string()))
    .child(v.anchors.track(MEDIA.to_string()))
    .child(strip)
    .children(dots)
    .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
      v.wheel += f32::from(e.delta.pixel_delta(px(20.)).y);
      let by = (v.wheel / NOTCH) as i32;
      if by != 0 {
        v.wheel -= by as f32 * NOTCH;
        v.spun = -by.signum() as f32;
        v.state.update(cx, |s, cx| s.turn_media(-by.signum(), cx));
      }
    }))
    .on_click(cx.listener(|v, _, _, cx| {
      v.state.update(cx, |s, cx| {
        if let Some(now) = s.playing() {
          s.bring(&now.media.source, cx);
        }
      });
    }));
  Some(interactive(PLAYS, el, cx).into_any_element())
}

impl View {
  /// One for each that plays or could: the long one is shown. The wheel goes
  /// through them, a click shows all.
  fn dots(&mut self, there: f32, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let s = self.state.read(cx);
    let shown = s.playing().map(|p| p.media.source);
    let all = s.media.iter().take(MOST);
    let all: Vec<_> = all.map(|m| (m.source.clone(), m.playing)).collect();
    let (hover, press) = hp(self, MEDIA);
    let mut dots = Vec::new();
    for (source, playing) in all {
      let is = on(shown.as_ref() == Some(&source));
      let key = lithe::Key::new("dot:").join(&source);
      let is = self.m.spring(key, is, SpringCfg::SNAPPY).clamp(0.0, 1.0);
      let rest = if playing { t.dim } else { t.faint };
      let dot = div().w(px(4.)).h(px(4.0 + 6.0 * is)).rounded_full();
      dots.push(dot.bg(mix(rest, t.accent, is)));
    }
    let dots = div()
      .flex()
      .flex_col()
      .items_center()
      .gap(px(3.))
      .children(dots);
    let button = div()
      .id(MEDIA)
      .absolute()
      .right(px(2.))
      .top(px(4.))
      .w(px(DOTS))
      .h(px(BUTTON - 8.0))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(dots).scale(press_scale(press, 0.12)).opacity(there))
      .on_click(cx.listener(|v, _, window, cx| {
        cx.stop_propagation();
        v.toggle_panel(MEDIA, window, cx);
      }));
    interactive_in(PLAYS, MEDIA, button, cx).into_any_element()
  }

  /// How wide each widget is on its way in or out, and will be.
  pub(crate) fn widgets_wide(&mut self, cx: &App) -> Vec<(f32, f32)> {
    let state = self.state.clone();
    let each = ALL.iter().map(|w| {
      let end = (w.wide)(state.read(cx), cx).unwrap_or(0.0);
      let key = lithe::Key::new(w.id).join(".wide");
      (self.m.px(key, end, SpringCfg::DEFAULT).max(0.0), end)
    });
    each.collect()
  }

  /// The widgets, each in its place from the container's left on.
  pub(crate) fn widgets(
    &mut self,
    wide: &[(f32, f32)],
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    let mut x = 0.0;
    let mut all = Vec::new();
    for (w, (now, end)) in ALL.iter().zip(wide) {
      if *now < 0.5 {
        self.full.remove(w.id);
        continue;
      }
      // Laid out as wide as it will be, or was: only its ground grows.
      let full = self.full.entry(w.id).or_insert(*end);
      if *end > 0.0 {
        *full = *end;
      }
      let full = *full;
      let there = lithe::smooth(0.35, 1.0, now / full.max(1.0));
      if let Some(el) = (w.draw)(self, full, t, cx) {
        let el = div().absolute().left(px(x)).top_0().child(el);
        let el = lithe::layer(el)
          .opacity(there)
          .offset((there - 1.0) * 12.0, 0.0);
        all.push(el.into_any_element());
      }
      x += now;
    }
    all
  }
}
