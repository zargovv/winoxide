//! The panel above the volume: how loud all of it is and what plays it, the
//! track, and each program.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::{icon, rolling_text};
use lithe::{
  Key, SliderStyle, SpringCfg, hp, interactive, layer, press_scale, scroll_area, slider,
};
use look::{FONT, Theme};

use crate::bar::View;
use crate::draw::{NAME, SMALL, on};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::state::ICON;
use crate::sys::{self, SYSTEM, Voice, Volume};

/// The volume of all, and a program.
const ALL: f32 = 48.0;
const VOICE: f32 = 48.0;
/// More programs than this scroll: the half one says so.
const MOST: f32 = 4.5;
/// Left of each slider, and right of it.
const FACE: f32 = 40.0;
const SAYS: f32 = 44.0;

fn percent(level: f32) -> String {
  format!("{:.0}%", level * 100.0)
}

/// How tall the programs are together, as far as they are seen.
/// Each track after the first takes the place of one.
fn tall(voices: usize, tracks: usize) -> f32 {
  let most = MOST - tracks.clamp(1, 4) as f32 + 1.0;
  (voices as f32).min(most) * VOICE
}

impl View {
  pub(crate) fn sound_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let state = self.state.read(cx);
    let (volume, mixer, many) = (state.volume, state.mixer.clone(), state.media.len());
    let mut rows = vec![row("all", ALL, self.all(volume, t, cx))];
    let device = match (&mixer.device, volume) {
      (Some(name), _) => name.clone(),
      (None, Some(_)) => String::new(),
      (None, None) => "Nothing plays sound".into(),
    };
    let device = self.line("device", device, t, cx, sys::pick_output);
    rows.push(row("device", LINE, device));
    if let Some((high, tracks)) = self.strips("track", t, cx) {
      rows.push(ruled("track", high, tracks, t));
    }
    if !mixer.voices.is_empty() {
      let h = tall(mixer.voices.len(), many);
      let voices = self.each(&mixer.voices, t, cx);
      let voices = div().w(px(INNER)).h(px(h)).child(voices);
      rows.push(ruled("voices", h, voices.into_any_element(), t));
    }
    let end = self.line("sound", "Sound settings".into(), t, cx, || {
      sys::open_page("ms-settings:sound");
    });
    rows.push(ruled("sound.end", LINE, end, t));
    rows
  }

  /// The volume of all. The wheel and the middle button do here what they do
  /// on the bar.
  fn all(&mut self, volume: Option<Volume>, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let is = volume.unwrap_or(Volume {
      level: 0.0,
      muted: true,
    });
    let sign = self.speaker("loud.sign", volume, t);
    let sign = self.face("loud:mute", sign, t, cx, |v, cx| {
      if let Some(sound) = &v.state.read(cx).sound {
        sound.mute();
      }
    });
    let level = slider(
      self,
      |v| &mut v.sliders,
      "all",
      is.level,
      style(is.muted, t),
      cx,
      |v, to, cx| {
        if let Some(sound) = &v.state.read(cx).sound {
          sound.set(to);
        }
      },
    );
    let says = self.says("all", is, NAME + 1.0, t);
    let row = div()
      .id("loud:all")
      .w(px(INNER))
      .h(px(ALL))
      .flex()
      .items_center()
      .child(sign)
      .child(div().flex_1().child(level))
      .child(says);
    Self::heeds_wheel(row, cx).into_any_element()
  }

  fn each(&mut self, voices: &[Voice], t: &Theme, cx: &Context<Self>) -> AnyElement {
    let rows: Vec<_> = voices.iter().map(|v| self.voice(v, t, cx)).collect();
    let rows = div().w(px(INNER)).flex().flex_col().children(rows);
    let (handle, rails, style) = (self.voices.clone(), self.rails.clone(), t.bars());
    scroll_area(self, "voices", &handle, &rails, &style, cx, rows)
  }

  fn voice(&mut self, voice: &Voice, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let Voice { id, volume } = voice;
    let s = self.state.read(cx);
    let known = s.known.get(s.app_of(id));
    let name = match known.map(|k| &k.name) {
      Some(name) if !name.is_empty() => name.clone(),
      _ if id == SYSTEM => "Windows' own sounds".into(),
      _ => id
        .rsplit_once('\\')
        .map_or("Another program", |(_, file)| file.trim_end_matches(".exe"))
        .to_string()
        .into(),
    };
    let picture = known.and_then(|k| k.icon.at(ICON, self.monitor.scale));
    let picture = picture.map_or_else(
      || icon("speaker", 18.0, t.dim).into_any_element(),
      |p| img(p).size(px(ICON)).into_any_element(),
    );
    let key = format!("loud:{id}");
    let heard = self.m.spring(
      Key::new(&key).join(".heard"),
      on(!volume.muted),
      SpringCfg::SNAPPY,
    );
    let picture = layer(picture).opacity(0.35 + 0.65 * heard.clamp(0.0, 1.0));
    let crossed = (heard < 0.99).then(|| {
      let cross = icon("cross", 18.0, t.text);
      let at = div().absolute().right(px(-9.)).bottom(px(-5.)).child(cross);
      layer(at).opacity(1.0 - heard.clamp(0.0, 1.0))
    });
    let face = div().relative().child(picture).children(crossed);
    let (which, hush) = (id.clone(), !volume.muted);
    let face = self.face(&key, face.into_any_element(), t, cx, move |v, cx| {
      if let Some(sound) = &v.state.read(cx).sound {
        sound.hush(&which, hush);
      }
    });
    let which = id.clone();
    let level = slider(
      self,
      |v| &mut v.sliders,
      id,
      volume.level,
      style(volume.muted, t),
      cx,
      move |v, to, cx| {
        if let Some(sound) = &v.state.read(cx).sound {
          sound.set_voice(&which, to);
        }
      },
    );
    let says = self.says(id, *volume, SMALL, t);
    let name = div().truncate().text_size(px(SMALL)).child(name);
    div()
      .flex_none()
      .w(px(INNER))
      .h(px(VOICE))
      .flex()
      .items_center()
      .child(face)
      .child(
        div()
          .flex_1()
          .min_w_0()
          .pt(px(4.))
          .line_height(px(14.))
          .child(name)
          .child(level),
      )
      .child(says)
      .into_any_element()
  }

  /// What a slider is of: a click on it silences that.
  fn face(
    &mut self,
    key: &str,
    content: AnyElement,
    t: &Theme,
    cx: &Context<Self>,
    act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
  ) -> AnyElement {
    let (hover, press) = hp(self, key);
    let button = div()
      .id(SharedString::from(key.to_string()))
      .flex_none()
      .size(px(36.))
      .mr(px(FACE - 36.0 + 4.0))
      .rounded(px(8.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(content).scale(press_scale(press, 0.1)))
      .on_click(cx.listener(move |v, _, _, cx| act(v, cx)));
    interactive(key, button, cx).into_any_element()
  }

  /// How loud, in digits: as the slider has it.
  fn says(&mut self, key: &str, is: Volume, size: f32, t: &Theme) -> AnyElement {
    let level = self.sliders.shown(key, is.level);
    let ink = if is.muted { t.faint } else { t.dim };
    let place = format!("loud:{key}:says");
    let cfg = SpringCfg::SNAPPY;
    let digits = rolling_text(self, &place, &percent(level), size, ink, FONT, cfg);
    let place = div().flex_none().w(px(SAYS)).pr(px(6.)).flex();
    place.justify_end().child(digits).into_any_element()
  }
}

fn style(muted: bool, t: &Theme) -> SliderStyle {
  let style = t.slider();
  let fill = if muted { t.faint } else { style.fill };
  SliderStyle { fill, ..style }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::panel::{INSET, RULE};
  use crate::strip::strips_tall;

  #[test]
  fn the_panel_fits_above_the_bar() {
    for tracks in 0..9 {
      let both = strips_tall(tracks) + tall(40, tracks);
      let most = INSET * 2.0 + ALL + LINE + RULE * 3.0 + both + LINE;
      assert!(most < 480.0, "{most}");
    }
    assert!(
      tall(40, 9) % VOICE > 1.0,
      "a part of one says there is more"
    );
  }
}
