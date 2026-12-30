//! The weather on the bar, and above it the hours and days to come. Another
//! place is typed where the name of this one is.

use std::time::Duration;

use gpui::{
  AnyElement, App, AppContext as _, Context, Entity, Focusable as _, Hsla, InteractiveElement as _,
  IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
  Task, Window, div, linear_color_stop, linear_gradient, px, rgb,
};
use lithe::text_field::{Down, TextField, TextFieldEvent, Up};
use lithe::widgets::{icon, rolling_text};
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale};
use look::{FONT, Theme};

use crate::bar::View;
use crate::draw::{NAME, SMALL};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::plan::BUTTON;
use crate::state::State;
use crate::sys;
use crate::weather::{self, Day, HITS, HOURS, Hour, Place, Report, Sky, degrees, look_up};

/// The widget, and what opens the panel.
pub const WEATHER: &str = "widget:weather";
const NOWHERE: &str = "Set your place";
const NOW: f32 = 64.0;
const HOURLY: f32 = 76.0;
const DAILY: f32 = 30.0;
const FIELD: f32 = 42.0;
const HIT: f32 = 40.0;
/// One stops typing for so long before it is looked up.
const PAUSE: Duration = Duration::from_millis(300);
/// Who the weather is from: they ask to be named.
const FROM: &str = "Weather data by Open-Meteo.com";

/// What is typed to find a place, and what that finds.
pub struct Places {
  field: Entity<TextField>,
  /// The user looks for another place than the one there is.
  choosing: bool,
  hits: Vec<Place>,
  at: usize,
  /// What there is to say instead of them.
  says: &'static str,
  asking: Task<()>,
}

const HINT: &str = "What you type goes to Open-Meteo.com, and nothing else about you.";

impl Places {
  pub fn new(window: &mut Window, cx: &mut Context<View>) -> Self {
    let style = Theme::of(window.appearance()).search();
    let field = cx.new(|cx| TextField::new(style, window, cx).placeholder("City or postcode"));
    cx.subscribe_in(&field, window, |v, _, event, window, cx| match event {
      TextFieldEvent::Changed => v.look_for_place(cx),
      TextFieldEvent::Submitted => v.take_place(v.places.at, window, cx),
    })
    .detach();
    Self {
      field,
      choosing: false,
      hits: Vec::new(),
      at: 0,
      says: HINT,
      asking: Task::ready(()),
    }
  }

  /// For a test: as if it was typed.
  pub fn field(&self) -> &Entity<TextField> {
    &self.field
  }
}

/// Which of the colors a part of a picture has.
#[derive(Clone, Copy)]
enum Ink {
  Sun,
  Moon,
  Cloud,
  Water,
  Air,
}

impl Ink {
  fn of(self, t: &Theme) -> Hsla {
    let pick = |dark: u32, light: u32| rgb(if t.is_dark() { dark } else { light }).into();
    match self {
      Self::Sun => pick(0x00FF_C857, 0x00D9_8A00),
      Self::Moon => pick(0x00B9_C4E6, 0x0062_709E),
      Self::Cloud => t.text,
      Self::Water => t.accent,
      Self::Air => t.dim,
    }
  }
}

/// The parts of the picture for a sky, one over the other.
fn picture(sky: Sky, day: bool) -> &'static [(&'static str, Ink)] {
  const HIGH: (&str, Ink) = ("cloud-high", Ink::Cloud);
  match (sky, day) {
    (Sky::Clear, true) => &[("sun", Ink::Sun)],
    (Sky::Clear, false) => &[("night", Ink::Moon)],
    (Sky::Partly, true) => &[("sun-behind", Ink::Sun), ("cloud-low", Ink::Cloud)],
    (Sky::Partly, false) => &[("moon-behind", Ink::Moon), ("cloud-low", Ink::Cloud)],
    (Sky::Cloudy, _) => &[("cloud", Ink::Cloud)],
    (Sky::Fog, _) => &[HIGH, ("mist", Ink::Air)],
    (Sky::Rain, _) => &[HIGH, ("drops", Ink::Water)],
    (Sky::Snow, _) => &[HIGH, ("flakes", Ink::Cloud)],
    (Sky::Storm, _) => &[HIGH, ("bolt", Ink::Sun)],
  }
}

fn drawn(code: u32, day: bool, side: f32, t: &Theme) -> AnyElement {
  let (sky, _) = weather::sky(code);
  let parts = picture(sky, day).iter().map(|(name, ink)| {
    let part = icon(name, side, ink.of(t));
    div().absolute().inset_0().child(part)
  });
  let all = div().relative().flex_none().size(px(side)).children(parts);
  all.into_any_element()
}

/// Cold to warm.
fn tint(celsius: f32, t: &Theme) -> Hsla {
  mix(t.accent, Ink::Sun.of(t), weather::warmth(celsius))
}

/// How wide the widget is. A digit is as wide as any other.
pub fn wide(s: &State, _: &App) -> Option<f32> {
  let w = &s.weather;
  let letters = |n: usize| 48.0 + 8.0 * n as f32;
  match (w.on, &w.place, w.report()) {
    (false, ..) => None,
    (_, None, _) => Some(128.0),
    (_, _, Some(r)) => Some(letters(degrees(r.warm, w.fahrenheit()).chars().count())),
    // Before the first answer there is nothing to say yet.
    (_, _, None) => w.fails().then(|| letters(1)),
  }
}

pub fn draw(v: &mut View, wide: f32, t: &Theme, cx: &mut Context<View>) -> AnyElement {
  let w = &v.state.read(cx).weather;
  let now = w.report().map(|r| (r.code, r.day, r.warm));
  let (placed, fahrenheit) = (w.place.is_some(), w.fahrenheit());
  let glow = v.lit(WEATHER, t, cx);
  let (_, press) = hp(v, WEATHER);
  let content = div().flex().items_center().gap(px(8.));
  let content = match now {
    _ if !placed => content
      .child(icon("place", 18.0, t.dim))
      .child(div().text_size(px(NAME)).child(NOWHERE)),
    Some((code, day, warm)) => {
      let warm = degrees(warm, fahrenheit);
      let cfg = SpringCfg::DEFAULT;
      let warm = rolling_text(v, "weather:warm", &warm, NAME + 1.0, t.text, FONT, cfg);
      content.child(drawn(code, day, 20.0, t)).child(warm)
    }
    None => content
      .child(icon("cloud", 20.0, t.faint))
      .child(div().text_color(t.dim).child("–")),
  };
  let el = div()
    .id(WEATHER)
    .w(px(wide))
    .h(px(BUTTON))
    .rounded(px(9.))
    .flex()
    .items_center()
    .justify_center()
    .bg(glow)
    .child(v.anchors.track(WEATHER.to_string()))
    .child(layer(content).scale(press_scale(press, 0.06)))
    .on_click(cx.listener(|v, _, window, cx| v.toggle_weather(window, cx)));
  interactive(WEATHER, el, cx).into_any_element()
}

/// What the pointer on it says.
pub fn words(s: &State) -> String {
  let w = &s.weather;
  let Some(place) = &w.place else {
    return "Weather: choose a place".into();
  };
  match w.report() {
    Some(r) => format!("{}  ·  {}", place.name, weather::sky(r.code).1),
    None => format!("{}  ·  no answer from Open-Meteo.com", place.name),
  }
}

impl View {
  pub(crate) fn toggle_weather(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.toggle_panel(WEATHER, window, cx);
    if self.panel == Some(WEATHER) {
      self.places.choosing = false;
      if self.state.read(cx).weather.place.is_none() {
        self.choose_place(window, cx);
      }
    }
  }

  fn choose_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let style = Theme::of(window.appearance()).search();
    let p = &mut self.places;
    (p.choosing, p.at, p.says) = (true, 0, HINT);
    p.hits.clear();
    p.asking = Task::ready(());
    p.field.update(cx, |f, cx| {
      f.set_style(style, cx);
      f.set_text("", cx);
      window.focus(&f.focus_handle(cx), cx);
    });
    cx.notify();
  }

  /// Looks up what is typed, once that stays for a moment. What was found
  /// for less of it stays until there is an answer.
  fn look_for_place(&mut self, cx: &mut Context<Self>) {
    let typed = self.places.field.read(cx).text().to_string();
    let Some(answer) = look_up(&typed) else {
      let p = &mut self.places;
      (p.at, p.says, p.asking) = (0, HINT, Task::ready(()));
      p.hits.clear();
      return cx.notify();
    };
    self.places.asking = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PAUSE).await;
      let found = answer.await;
      this
        .update(cx, |v, cx| {
          let p = &mut v.places;
          p.at = 0;
          (p.hits, p.says) = match found {
            Ok(hits) => (hits, "No place is called that."),
            Err(e) => {
              eprintln!("taskbar: no places: {e}");
              (
                Vec::new(),
                "Open-Meteo.com doesn't answer. Is there a network?",
              )
            }
          };
          cx.notify();
        })
        .ok();
    });
  }

  pub(crate) fn take_place(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    let Some(place) = self.places.hits.get(at).cloned() else {
      return;
    };
    self.places.choosing = false;
    window.focus(&self.focus, cx);
    self.state.update(cx, |s, cx| s.settle(place, cx));
    cx.notify();
  }

  fn step_place(&mut self, by: i32, cx: &mut Context<Self>) {
    let last = self.places.hits.len().saturating_sub(1);
    let at = self.places.at.saturating_add_signed(by as isize);
    self.places.at = at.min(last);
    cx.notify();
  }

  pub(crate) fn weather_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let w = &self.state.read(cx).weather;
    let (report, fahrenheit) = (w.report().cloned(), w.fahrenheit());
    let place = w.place.clone().filter(|_| !self.places.choosing);
    let Some(place) = place else {
      return self.place_rows(t, cx);
    };
    let mut rows = vec![row("sky.place", LINE, self.place_row(&place, t, cx))];
    if let Some(r) = report {
      rows.push(row("sky.now", NOW, now_row(&r, fahrenheit, t)));
      rows.push(ruled(
        "sky.hours",
        HOURLY,
        hours(&r.hours, fahrenheit, t),
        t,
      ));
      let (names, _) = sys::week();
      let span = r.span();
      let each = r.days.iter().enumerate().map(|(i, d)| {
        let name = match i {
          0 => "Today".into(),
          _ => names.get(d.weekday).cloned().unwrap_or_default(),
        };
        day(name, *d, span, fahrenheit, t)
      });
      let all = div().children(each).into_any_element();
      let tall = DAILY * r.days.len() as f32;
      rows.push(ruled("sky.days", tall, all, t));
    } else {
      let says = if self.state.read(cx).weather.fails() {
        "Open-Meteo.com doesn't answer. It is asked again soon."
      } else {
        "Asking Open-Meteo.com…"
      };
      rows.push(row("sky.now", NOW, said(says, NOW, t)));
    }
    rows.push(ruled("sky.end", LINE, self.source(t, cx), t));
    rows
  }

  fn source(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    self.line("weather", FROM.into(), t, cx, || {
      sys::open_page("https://open-meteo.com/");
    })
  }

  /// Its name, which leads to others.
  fn place_row(&mut self, place: &Place, t: &Theme, cx: &Context<Self>) -> AnyElement {
    const KEY: &str = "weather:place";
    let (hover, press) = hp(self, KEY);
    let ink = mix(t.dim, t.text, hover);
    let region = div().flex_1().min_w_0().truncate().text_color(t.dim);
    let content = div()
      .size_full()
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(8.))
      .child(icon("place", 16.0, ink))
      .child(div().text_size(px(NAME + 1.0)).child(place.name.clone()))
      .child(region.child(place.region.clone()))
      .child(div().text_color(ink).child("Change"));
    let line = div()
      .id(KEY)
      .w(px(INNER))
      .h(px(LINE))
      .rounded(px(7.))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(|v, _, window, cx| v.choose_place(window, cx)));
    interactive(KEY, line, cx).into_any_element()
  }

  fn place_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let field = div()
      .h(px(FIELD - 8.0))
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(8.))
      .rounded(px(9.))
      .bg(t.field)
      .capture_action(cx.listener(|v, _: &Up, _, cx| {
        cx.stop_propagation();
        v.step_place(-1, cx);
      }))
      .capture_action(cx.listener(|v, _: &Down, _, cx| {
        cx.stop_propagation();
        v.step_place(1, cx);
      }))
      .child(icon("search", 16.0, t.dim))
      .child(div().flex_1().min_w_0().child(self.places.field.clone()));
    let hits = self.places.hits.clone();
    // As tall whatever is found: nothing moves under the pointer.
    let tall = HIT * HITS as f32;
    let list = if hits.is_empty() {
      said(self.places.says, tall, t)
    } else {
      let hits = hits.iter().enumerate().map(|(i, p)| self.hit(i, p, t, cx));
      div().children(hits.collect::<Vec<_>>()).into_any_element()
    };
    vec![
      row("sky.find", FIELD, field.into_any_element()),
      row("sky.hits", tall, list),
      ruled("sky.end", LINE, self.source(t, cx), t),
    ]
  }

  fn hit(&mut self, i: usize, place: &Place, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let key = format!("weather:hit:{i}");
    let (hover, press) = hp(self, &key);
    let ground = if i == self.places.at {
      t.selected
    } else {
      t.row.opacity(hover.clamp(0.0, 1.0))
    };
    let region = div().truncate().text_color(t.dim);
    let content = div()
      .size_full()
      .px(px(10.))
      .flex()
      .flex_col()
      .justify_center()
      .line_height(px(15.))
      .child(
        div()
          .truncate()
          .text_size(px(NAME))
          .child(place.name.clone()),
      )
      .children((!place.region.is_empty()).then(|| region.child(place.region.clone())));
    let line = div()
      .id(SharedString::from(key.clone()))
      .w(px(INNER))
      .h(px(HIT))
      .rounded(px(7.))
      .bg(ground)
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(move |v, _, window, cx| v.take_place(i, window, cx)));
    interactive(&key, line, cx).into_any_element()
  }
}

/// Words where there would be something else.
fn said(words: &'static str, tall: f32, t: &Theme) -> AnyElement {
  let words = div().w(px(INNER - 48.0)).text_center().child(words);
  div()
    .h(px(tall))
    .w(px(INNER))
    .flex()
    .items_center()
    .justify_center()
    .text_size(px(NAME))
    .text_color(t.dim)
    .child(words)
    .into_any_element()
}

fn now_row(r: &Report, fahrenheit: bool, t: &Theme) -> AnyElement {
  let more = format!(
    "Feels like {} · Wind {}",
    degrees(r.feels, fahrenheit),
    weather::wind(r.wind, fahrenheit)
  );
  let words = div()
    .flex_1()
    .min_w_0()
    .line_height(px(18.))
    .child(
      div()
        .text_size(px(NAME + 1.0))
        .child(weather::sky(r.code).1),
    )
    .child(div().truncate().text_color(t.dim).child(more));
  div()
    .h(px(NOW))
    .px(px(10.))
    .flex()
    .items_center()
    .gap(px(10.))
    .child(drawn(r.code, r.day, 36.0, t))
    .child(
      div()
        .text_size(px(28.))
        .line_height(px(40.))
        .child(degrees(r.warm, fahrenheit)),
    )
    .child(words)
    .into_any_element()
}

fn hours(all: &[Hour], fahrenheit: bool, t: &Theme) -> AnyElement {
  let each = all.iter().map(|h| {
    div()
      .flex_none()
      .w(px(INNER / HOURS as f32))
      .h(px(HOURLY))
      .flex()
      .flex_col()
      .items_center()
      .justify_center()
      .gap(px(5.))
      .child(div().text_color(t.dim).child(sys::hour(h.of_day)))
      .child(drawn(h.code, h.day, 20.0, t))
      .child(div().text_size(px(NAME)).child(degrees(h.warm, fahrenheit)))
  });
  div().flex().children(each).into_any_element()
}

/// A day, and where its temperatures are among those of all.
fn day(name: String, d: Day, span: (f32, f32), fahrenheit: bool, t: &Theme) -> AnyElement {
  const BAR: f32 = 84.0;
  let whole = (span.1 - span.0).max(1.0);
  let at = |v: f32| ((v - span.0) / whole).clamp(0.0, 1.0) * BAR;
  let (from, to) = (at(d.least), at(d.most));
  let ground = linear_gradient(
    90.0,
    linear_color_stop(tint(d.least, t), 0.0),
    linear_color_stop(tint(d.most, t), 1.0),
  );
  let part = div().absolute().left(px(from.min(BAR - 4.0)));
  let part = part.w(px((to - from).max(4.0))).h(px(4.));
  let bar = div()
    .relative()
    .flex_none()
    .w(px(BAR))
    .h(px(4.))
    .rounded_full()
    .bg(t.line)
    .child(part.rounded_full().bg(ground));
  let end = |w: f32| div().flex_none().w(px(w)).flex().justify_end();
  // What is unlikely isn't worth a number.
  let wet = (d.wet >= 20).then(|| format!("{}%", d.wet));
  div()
    .h(px(DAILY))
    .px(px(10.))
    .flex()
    .items_center()
    .text_size(px(NAME))
    .child(div().flex_none().w(px(48.)).truncate().child(name))
    .child(drawn(d.code, true, 18.0, t))
    .child(
      end(40.0)
        .text_size(px(SMALL))
        .text_color(t.accent)
        .children(wet),
    )
    .child(
      end(40.0)
        .text_color(t.dim)
        .child(degrees(d.least, fahrenheit)),
    )
    .child(div().flex_none().px(px(9.)).child(bar))
    .child(div().flex_1())
    .child(end(36.0).child(degrees(d.most, fahrenheit)))
    .into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::panel::{INSET, RULE};
  use crate::weather::DAYS;

  #[test]
  fn it_fits_above_the_bar() {
    let all = LINE * 2.0 + NOW + HOURLY + DAILY * DAYS as f32 + RULE * 3.0 + INSET * 2.0;
    assert!(all < 480.0, "{all}");
    let places = FIELD + HIT * HITS as f32 + LINE + RULE + INSET * 2.0;
    assert!(places < all, "{places}");
  }

  #[test]
  fn each_picture_is_there() {
    for code in 0..100 {
      for day in [true, false] {
        for (name, _) in picture(weather::sky(code).0, day) {
          let file = format!("{name}.svg");
          let mut all = crate::ICONS.iter();
          assert!(all.any(|(n, _)| *n == file), "{file} for {code}");
        }
      }
    }
  }
}
