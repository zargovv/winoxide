//! What plays, in one line: the cover, the track, and its buttons. The same
//! in the widget and above an app's icon.

use std::collections::HashMap;

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::icon;
use lithe::{
  Key, SpringCfg, hp, interactive, interactive_in, layer, press_scale, scroll_area, swap_style,
};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL, beside, on};
use crate::media::Ask;
use crate::panel::{INNER, Row, row};
use crate::plan::BUTTON;
use crate::state::{ICON, Playing};

/// How tall it is, its cover, and one of its buttons.
pub const STRIP: f32 = BUTTON;
const COVER: f32 = 32.0;
/// The widget's.
pub const PLACE: &str = "plays";
/// More than these scroll: the half one says so.
const MOST: f32 = 3.5;
const PRESS: f32 = 28.0;

/// How tall so many are together, as far as they are seen.
pub fn strips_tall(all: usize) -> f32 {
  (all as f32).min(MOST) * STRIP
}

/// The tracks that are drawn somewhere: the last one, and those on their way
/// out.
#[derive(Default)]
pub struct Said(HashMap<String, Vec<(u64, Playing)>>);

/// What starts it, which becomes what pauses it.
fn toggle(playing: f32, t: &Theme) -> gpui::Div {
  let glyph = |name: &str, there: f32| {
    let glyph = icon(name, 18.0, t.text);
    let glyph = layer(glyph).opacity(there).scale(0.6 + 0.4 * there);
    div().absolute().inset_0().child(glyph)
  };
  div()
    .relative()
    .size(px(18.))
    .child(glyph("play", 1.0 - playing))
    .child(glyph("pause", playing))
}

/// A button as far as it is there, with the room it takes. One that goes is
/// not clicked.
fn arriving(button: impl IntoElement, (there, can): (f32, bool)) -> gpui::Div {
  let at = div()
    .absolute()
    .top_0()
    .left(px(PRESS * (there - 1.0) / 2.0))
    .child(button);
  let el = layer(at).opacity(there).scale(0.6 + 0.4 * there);
  let cover = (!can).then(|| div().absolute().inset_0().block_mouse_except_scroll());
  let cell = div().relative().flex_none().h(px(PRESS));
  cell.w(px(PRESS * there)).child(el).children(cover)
}

impl View {
  /// `now` in `place`, or what was there last, if there is nothing now.
  /// `around` is the key of what it lies in, if that takes clicks itself.
  pub(crate) fn strip(
    &mut self,
    place: &str,
    around: Option<&str>,
    now: Option<Playing>,
    wide: f32,
    t: &Theme,
    cx: &Context<Self>,
  ) -> Option<AnyElement> {
    let key = Key::new(place);
    let mut tracks = self.said.0.remove(place).unwrap_or_default();
    if let Some(now) = now {
      let id = now.media.track();
      tracks.retain(|(i, _)| *i != id);
      tracks.push((id, now));
    }
    let (id, now) = tracks.last().cloned()?;
    let layers = self.m.swap(key.join(".track"), id);
    tracks.retain(|(i, _)| layers.iter().any(|l| l.id == *i));
    let reduced = self.m.reduced();
    if place == PLACE && layers.len() == 1 {
      self.spun = 0.0;
    }
    // Turned by the wheel, they go by like pages.
    let way = self.spun * 14.0 * on(place == PLACE && !reduced);
    let drawn = layers.into_iter().filter_map(|l| {
      let (_, playing) = tracks.iter().find(|(i, _)| *i == l.id)?;
      let style = swap_style(l, reduced);
      let el = div().absolute().inset_0().child(self.track(playing, t, cx));
      let off = way * (1.0 - l.presence) * if l.current { 1.0 } else { -1.0 };
      let el = layer(el).opacity(style.opacity).blur(style.blur * 0.4);
      let el = el.offset(0.0, off);
      Some(el.into_any_element())
    });
    let drawn: Vec<_> = drawn.collect();
    self.said.0.insert(place.into(), tracks);

    let can = now.media.can;
    let each = [
      (Ask::Previous, "previous", can.previous),
      (Ask::Toggle, "toggle", can.toggle),
      (Ask::Next, "next", can.next),
    ];
    let playing = self.m.spring(
      key.join(".playing"),
      on(now.media.playing),
      SpringCfg::SNAPPY,
    );
    let playing = playing.clamp(0.0, 1.0);
    let mut buttons = Vec::new();
    for (ask, name, can) in each {
      let key = format!("{place}:{name}");
      // Another track may take other buttons: they make way for each other.
      let there = Key::new(&key).join(".there");
      let there = self.m.spring(there, on(can), SpringCfg::DEFAULT);
      if !can && there < 0.005 {
        continue;
      }
      let there = there.clamp(0.0, 1.0);
      let (hover, press) = hp(self, &key);
      let face = if ask == Ask::Toggle {
        toggle(playing, t)
      } else {
        div().child(icon(name, 16.0, t.text))
      };
      let source = now.media.source.clone();
      let button = div()
        .id(SharedString::from(key.clone()))
        .flex_none()
        .size(px(PRESS))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
        .child(layer(face).scale(press_scale(press, 0.12)))
        .on_click(cx.listener(move |v, _, _, cx| {
          cx.stop_propagation();
          v.state.update(cx, |s, cx| s.ask_player(&source, ask, cx));
        }));
      let button = match around {
        Some(around) => interactive_in(around, &key, button, cx),
        None => interactive(&key, button, cx),
      };
      buttons.push(arriving(button, (there, can)));
    }
    let el = div()
      .w(px(wide))
      .h(px(STRIP))
      .pl(px((STRIP - COVER) / 2.0))
      .pr(px(4.))
      .flex()
      .items_center()
      .gap(px(4.))
      .child(
        div()
          .relative()
          .flex_1()
          .min_w_0()
          .h(px(STRIP))
          .children(drawn),
      )
      .child(div().flex_none().flex().children(buttons));
    Some(el.into_any_element())
  }

  /// All there is, one under the other, and how tall that is. More than fit
  /// scroll. A click on one brings its app forward.
  pub(crate) fn strips(
    &mut self,
    place: &str,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Option<(f32, AnyElement)> {
    let all = self.state.read(cx).sources();
    let high = strips_tall(all.len());
    let mut rows = Vec::new();
    for one in all {
      let source = one.media.source.clone();
      let key = format!("{place}:{source}");
      let Some(strip) = self.strip(&key, Some(&key), Some(one), INNER, t, cx) else {
        continue;
      };
      let (hover, press) = hp(self, &key);
      let row = div()
        .id(SharedString::from(key.clone()))
        .flex_none()
        .w(px(INNER))
        .h(px(STRIP))
        .rounded(px(9.))
        .bg(t.row.opacity((hover * 0.6 + press * 0.2).clamp(0.0, 1.0)))
        .child(strip)
        .on_click(cx.listener(move |v, _, _, cx| {
          v.set_panel(None, cx);
          v.state.update(cx, |s, cx| s.bring(&source, cx));
        }));
      rows.push(interactive(&key, row, cx));
    }
    if rows.is_empty() {
      return None;
    }
    let rows = div().w(px(INNER)).flex().flex_col().children(rows);
    let (handle, rails, style) = (self.strips.clone(), self.rails.clone(), beside(t));
    let place = format!("{place}.all");
    let rows = scroll_area(self, &place, &handle, &rails, &style, cx, rows);
    let rows = div().w(px(INNER)).h(px(high)).child(rows);
    Some((high, rows.into_any_element()))
  }

  /// The panel above the widget.
  pub(crate) fn media_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    if let Some((high, all)) = self.strips("media", t, cx) {
      return vec![row("media", high, all)];
    }
    let none = div().h(px(STRIP)).flex().items_center().justify_center();
    let none = none.text_color(t.dim).child("Nothing plays");
    vec![row("media", STRIP, none.into_any_element())]
  }

  /// The cover and the words of one track.
  fn track(&self, playing: &Playing, t: &Theme, cx: &Context<Self>) -> gpui::Div {
    let cover = playing.picture.clone().map_or_else(
      || {
        let none = div().size(px(COVER)).rounded(px(6.)).bg(t.row).flex();
        let none = none.items_center().justify_center();
        none.child(icon("music", 18.0, t.dim)).into_any_element()
      },
      |p| {
        img(p)
          .size(px(COVER))
          .rounded(px(6.))
          .flex_none()
          .into_any_element()
      },
    );
    // With several, it says whose this is.
    let known = playing.app.as_ref();
    let known = known.and_then(|app| self.state.read(cx).known.get(app));
    let badge = known.and_then(|k| k.icon.at(ICON, self.monitor.scale));
    let badge = badge.map(|p| {
      let at = div().absolute().right(px(-4.)).bottom(px(-3.));
      at.child(img(p).size(px(16.)))
    });
    let media = &playing.media;
    let line = |words: &str| div().truncate().child(words.to_string());
    let mut words = div()
      .flex_1()
      .min_w_0()
      .line_height(px(15.))
      .child(line(&media.title).text_size(px(NAME)).text_color(t.text));
    if !media.artist.is_empty() {
      words = words.child(line(&media.artist).text_size(px(SMALL)).text_color(t.dim));
    }
    div()
      .size_full()
      .flex()
      .items_center()
      .gap(px(8.))
      .child(div().relative().flex_none().child(cover).children(badge))
      .child(words)
  }
}
