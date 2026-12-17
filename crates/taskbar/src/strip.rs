//! What plays, in one line: the cover, the track, and its buttons. The same
//! in the widget and above an app's icon.

use std::collections::HashMap;

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, interactive_in, layer, press_scale, swap_style};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL, on};
use crate::media::Ask;
use crate::plan::BUTTON;
use crate::state::Playing;

/// How tall it is, its cover, and one of its buttons.
pub const STRIP: f32 = BUTTON;
const COVER: f32 = 32.0;
const PRESS: f32 = 28.0;

/// The tracks that are drawn somewhere: the last one, and those on their way
/// out.
#[derive(Default)]
pub struct Said(HashMap<String, Vec<(u64, Playing)>>);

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
    let drawn = layers.into_iter().filter_map(|l| {
      let (_, playing) = tracks.iter().find(|(i, _)| *i == l.id)?;
      let style = swap_style(l, reduced);
      let el = div().absolute().inset_0().child(track(playing, t));
      let el = layer(el).opacity(style.opacity).blur(style.blur * 0.4);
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
      if !can {
        continue;
      }
      let key = format!("{place}:{name}");
      let (hover, press) = hp(self, &key);
      let face = if ask == Ask::Toggle {
        // One becomes the other.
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
          if let Some(player) = &v.state.read(cx).player {
            player.ask(&source, ask);
          }
        }));
      buttons.push(match around {
        Some(around) => interactive_in(around, &key, button, cx),
        None => interactive(&key, button, cx),
      });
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
}

/// The cover and the words of one track.
fn track(playing: &Playing, t: &Theme) -> gpui::Div {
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
    .child(div().flex_none().child(cover))
    .child(words)
}
