//! The widgets at the left of the bar. Each says itself when it is there, how
//! wide it is, and what it looks like; the rest (the ground, coming and going,
//! being tucked away) is the bar's.

use gpui::{
  AnyElement, App, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
  StatefulInteractiveElement as _, Styled as _, div, px,
};
use lithe::{SpringCfg, hp, interactive};
use look::Theme;

use crate::bar::View;
use crate::plan::BUTTON;
use crate::state::State;

pub struct Widget {
  /// What it goes by, and its button.
  pub id: &'static str,
  /// How wide it is now. None: it isn't there.
  wide: fn(&State, &App) -> Option<f32>,
  /// Drawn that wide, and as tall as a button. While it goes, too.
  draw: fn(&mut View, f32, &Theme, &mut Context<View>) -> Option<AnyElement>,
}

/// All there are, from the left.
const ALL: &[Widget] = &[Widget {
  id: PLAYS,
  wide: |s, _| s.playing().map(|_| 252.0),
  draw: plays,
}];
pub const PLAYS: &str = "widget:plays";

/// What plays. A click brings its app forward.
fn plays(v: &mut View, wide: f32, t: &Theme, cx: &mut Context<View>) -> Option<AnyElement> {
  let now = v.state.read(cx).playing();
  let strip = v.strip("plays", Some(PLAYS), now, wide, t, cx)?;
  let (hover, press) = hp(v, PLAYS);
  let el = div()
    .id(PLAYS)
    .relative()
    .w(px(wide))
    .h(px(BUTTON))
    .rounded(px(9.))
    .bg(t.row.opacity((hover * 0.6 + press * 0.2).clamp(0.0, 1.0)))
    .child(v.anchors.track(PLAYS.to_string()))
    .child(strip)
    .on_click(cx.listener(|v, _, _, cx| v.state.update(cx, State::bring_playing)));
  Some(interactive(PLAYS, el, cx).into_any_element())
}

impl View {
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
      let full = *self
        .full
        .entry(w.id)
        .and_modify(|f| *f = end.max(*f))
        .or_insert(*end);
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
