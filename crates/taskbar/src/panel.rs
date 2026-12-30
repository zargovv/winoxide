//! The panels above the bar: what is in which, where they are, and how they
//! come and go. What is in them is made of columns of rows: [`crate::links`],
//! [`crate::mixer`], [`crate::sky`] and [`crate::day`].

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
  Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale};
use look::{MenuHost as _, Theme};

use crate::bar::{GAP, START, View};
use crate::draw::{NAME, on, placed};
use crate::plan::{MARGIN, Plan, whole};
use crate::sky::WEATHER;
use crate::widgets::MEDIA;

pub const WIDE: f32 = 324.0;
pub const INSET: f32 = 8.0;
pub const INNER: f32 = WIDE - INSET * 2.0;
/// A line that is a button, and what sets a row apart from the one above.
pub const LINE: f32 = 34.0;
pub const RULE: f32 = 11.0;

/// The buttons of the bar that open one.
pub const BUTTONS: [&str; 7] = [START, WEATHER, MEDIA, "net", "sound", "battery", "clock"];
/// Every row there is, by its key.
const ROWS: [&str; 32] = [
  "find",
  "apps",
  "pinned",
  "cells",
  "start.end",
  "media",
  "notes",
  "list",
  "notes.end",
  "all",
  "device",
  "track",
  "voices",
  "sound.end",
  "net",
  "tiles",
  "mode",
  "links.end",
  "battery",
  "power.end",
  "day",
  "month",
  "grid",
  "notices",
  "day.end",
  "sky.place",
  "sky.now",
  "sky.hours",
  "sky.days",
  "sky.find",
  "sky.hits",
  "sky.end",
];

/// Which panels are one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Together {
  /// Each button has its own.
  #[default]
  Each,
  /// What is connected, the sound and the battery share one, as Windows has
  /// it.
  Quick,
  All,
}

impl Together {
  pub const ALL: [Self; 3] = [Self::Each, Self::Quick, Self::All];

  pub fn at(at: usize) -> Self {
    Self::ALL.get(at).copied().unwrap_or_default()
  }

  pub fn id(self) -> &'static str {
    match self {
      Self::Each => "each",
      Self::Quick => "quick",
      Self::All => "all",
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Self::Each => "A panel of its own",
      Self::Quick => "One for network, sound and battery",
      Self::All => "One for everything",
    }
  }

  /// What a button opens, from the left.
  fn columns(self, button: &str) -> &'static [Column] {
    match (self, button) {
      (_, START) => &[Column::Apps, Column::Pinned],
      (_, MEDIA) => &[Column::Media],
      (_, WEATHER) => &[Column::Weather],
      (Self::All, _) => &[Column::Links, Column::Sound, Column::Notes, Column::Day],
      (_, "clock") => &[Column::Notes, Column::Day],
      (Self::Quick, _) => &[Column::Links, Column::Sound],
      (Self::Each, "sound") => &[Column::Sound],
      (Self::Each, "battery") => &[Column::Power],
      (Self::Each, _) => &[Column::Links],
    }
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
  Apps,
  Pinned,
  Links,
  Power,
  Sound,
  Media,
  Notes,
  Day,
  Weather,
}

/// A part of a column. The last one is at the panel's end, whatever is beside
/// it.
pub struct Row {
  pub key: &'static str,
  pub h: f32,
  pub el: AnyElement,
}

pub fn row(key: &'static str, h: f32, el: AnyElement) -> Row {
  Row { key, h, el }
}

/// A row set apart from what is above it.
pub fn ruled(key: &'static str, h: f32, el: AnyElement, t: &Theme) -> Row {
  let rule = div().h(px(1.)).bg(t.line).mx(px(-INSET));
  let el = div()
    .child(div().h(px(RULE)).pt(px((RULE - 1.0) / 2.0)).child(rule))
    .child(el);
  row(key, RULE + h, el.into_any_element())
}

impl View {
  /// What a button opens here: not more side by side than fit the screen.
  fn columns(&self, button: &str, cx: &Context<Self>) -> &'static [Column] {
    let all = self.state.read(cx).together.columns(button);
    let room = f32::from(self.monitor.logical().size.width) - MARGIN * 2.0;
    if all.len() as f32 * WIDE > room {
      Together::Each.columns(button)
    } else {
      all
    }
  }

  /// Power has a place beside the network if it has no button.
  fn powered(&self, columns: &[Column], cx: &Context<Self>) -> bool {
    columns.len() > 1 || self.state.read(cx).now.battery.is_none()
  }

  pub(crate) fn set_panel(&mut self, to: Option<&'static str>, cx: &mut Context<Self>) {
    if self.panel == to {
      return;
    }
    self.panel = to;
    self.search.rest();
    let columns = to.map_or(&[][..], |b| self.columns(b, cx));
    let sound = columns.contains(&Column::Sound);
    let links = columns.contains(&Column::Links) || columns.contains(&Column::Power);
    if columns.contains(&Column::Day) {
      self.month = 0;
    }
    if links {
      self.devices = false;
    }
    let notes = columns.contains(&Column::Notes);
    if notes {
      self.opened.clear();
      self.noted.set_offset(gpui::Point::default());
    }
    let screen = self.monitor.index;
    self.state.update(cx, |s, _| {
      s.show_mixer(screen, sound);
      s.show_links(screen, links);
      s.show_notes(screen, notes);
    });
    cx.notify();
  }

  /// A click on one of the [`BUTTONS`]. One that would open what is open
  /// closes it.
  pub(crate) fn toggle_panel(
    &mut self,
    button: &'static str,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let wanted = self.columns(button, cx);
    let same = self.panel.is_some_and(|b| self.columns(b, cx) == wanted);
    if same {
      self.set_panel(None, cx);
      self.give_back(cx);
    } else {
      self.set_panel(Some(button), cx);
      self.pop = false;
      self.menus().shut();
      self.listen(window, cx);
    }
  }

  /// The panels as far as they are there, and where they are. One goes while
  /// the next comes.
  pub(crate) fn panels(
    &mut self,
    p: &Plan,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Vec<(AnyElement, Bounds<Pixels>)> {
    if self.panel.is_none() {
      self.panel_at = None;
    }
    // The one that is open is in front.
    let mut all = BUTTONS;
    all.sort_by_key(|b| self.panel == Some(*b));
    let each = all.into_iter().filter_map(|b| self.one(b, p, t, cx));
    let each = each.collect();
    self.listed_notes.settle();
    each
  }

  fn one(
    &mut self,
    button: &'static str,
    p: &Plan,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    let open = self.panel == Some(button);
    let spring = if open {
      SpringCfg::DEFAULT
    } else {
      SpringCfg::SNAPPY
    };
    let key = Key::new("panel:").join(button);
    // It is forgotten once it is gone, and comes from nothing again.
    let there = self.m.spring_from(key, 0.0, on(open), spring);
    let columns = self.columns(button, cx);
    // What is in it is in the one that is open now.
    let taken = self.panel.is_some_and(|b| {
      let other = self.columns(b, cx);
      !open && columns.iter().any(|c| other.contains(c))
    });
    if !open && (there < 0.005 || taken) {
      self.m.forget(key);
      self.m.forget(key.join(".h"));
      for row in ROWS {
        self.m.forget(key.join(".y:").join(row));
        self.m.forget(key.join(".came:").join(row));
      }
      return None;
    }
    let beside = self.anchors.get(button)?;

    let powered = self.powered(columns, cx);
    let mut made = Vec::new();
    for column in columns {
      made.push(match column {
        Column::Apps => self.app_rows(t, cx),
        Column::Pinned => self.pinned_rows(t, cx),
        Column::Links => self.links_rows(powered, t, cx),
        Column::Power => self.power_rows(t, cx),
        Column::Sound => self.sound_rows(t, cx),
        Column::Media => self.media_rows(t, cx),
        Column::Notes => self.note_rows(t, cx),
        Column::Day => self.day_rows(t, cx),
        Column::Weather => self.weather_rows(t, cx),
      });
    }
    let tall = made
      .iter()
      .map(|rows| rows.iter().map(|r| r.h).sum::<f32>());
    let tall = tall.fold(0.0, f32::max) + INSET * 2.0;
    let wide = columns.len() as f32 * WIDE;
    let full = self.above(key, p, beside, (wide, tall));
    if open {
      self.panel_at = Some(full);
    }

    let scale = self.monitor.scale;
    let corner = full.origin.map(f32::from);
    let mut inside = Vec::new();
    for (n, rows) in made.into_iter().enumerate() {
      let x = corner.x + n as f32 * WIDE;
      if n > 0 {
        let rule = div().w(px(1.)).h(full.size.height).bg(t.line);
        inside.push(placed(x, corner.y, scale, rule));
      }
      let last = rows.len().saturating_sub(1);
      let mut down = INSET;
      for (i, Row { key: name, h, el }) in rows.into_iter().enumerate() {
        let end = if i == last { tall - INSET - h } else { down };
        let y = self
          .m
          .px(key.join(".y:").join(name), end, SpringCfg::DEFAULT);
        down += h;
        // One after another, from the bar up.
        let wait = 0.02 * (4usize.saturating_sub(i) as f32) * on(open);
        let came = key.join(".came:").join(name);
        let came = self
          .m
          .delayed_from(came, 0.0, on(open), SpringCfg::SNAPPY, wait);
        let el = layer(div().w(px(INNER)).child(el))
          .opacity(came.clamp(0.0, 1.0))
          .offset(0.0, (1.0 - came) * 6.0);
        inside.push(placed(x + INSET, corner.y + y, scale, el));
      }
    }
    Some(self.surface((full, beside), (there, open), inside, t, cx))
  }

  /// A panel this large above the bar, over the middle of what opened it.
  fn above(
    &mut self,
    key: Key,
    p: &Plan,
    beside: Bounds<Pixels>,
    (wide, tall): (f32, f32),
  ) -> Bounds<Pixels> {
    let scale = self.monitor.scale;
    let key = key.join(".h");
    let h = self.m.px(key, tall, SpringCfg::DEFAULT);
    let screen = f32::from(self.monitor.logical().size.width);
    let left = f32::from(beside.center().x) - wide / 2.0;
    let left = left.clamp(MARGIN, (screen - wide - MARGIN).max(MARGIN));
    let top = f32::from(p.main.top()) - GAP - MARGIN - h;
    let top = if self.m.is_settled(key) {
      whole(top, scale)
    } else {
      top
    };
    Bounds::new(
      point(px(whole(left, scale)), px(top)),
      size(px(wide), px(h)),
    )
  }

  /// A line that leads to a place of Windows' own.
  pub(crate) fn line(
    &mut self,
    name: &str,
    words: String,
    t: &Theme,
    cx: &Context<Self>,
    to: fn(),
  ) -> AnyElement {
    let key = format!("line:{name}");
    let (hover, press) = hp(self, &key);
    let content = div()
      .size_full()
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(8.))
      .text_size(px(NAME))
      .text_color(mix(t.dim, t.text, hover))
      .child(div().flex_1().min_w_0().truncate().child(words))
      .child(icon("chevron", 12.0, mix(t.dim, t.text, hover)));
    let line = div()
      .id(SharedString::from(key.clone()))
      .w(px(INNER))
      .h(px(LINE))
      .rounded(px(7.))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(move |v, _, _, cx| v.leave_for(to, cx)));
    interactive(&key, line, cx).into_any_element()
  }

  /// Closes the panel and opens something of Windows' own.
  pub(crate) fn leave_for(&mut self, to: impl FnOnce() + Send + 'static, cx: &mut Context<Self>) {
    self.set_panel(None, cx);
    Self::aside(cx, to);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_button_opens_what_it_is_about() {
    for together in Together::ALL {
      let opens = |b| together.columns(b);
      assert!(opens("sound").contains(&Column::Sound));
      assert!(opens("net").contains(&Column::Links));
      assert!(opens("clock").contains(&Column::Day));
      let about = |c: &Column| matches!(c, Column::Power | Column::Links);
      assert!(opens("battery").iter().any(about));
      assert_eq!(Together::at(together as usize), together);
    }
    assert_eq!(
      Together::Quick.columns("net"),
      Together::Quick.columns("sound")
    );
    assert_ne!(
      Together::Quick.columns("net"),
      Together::Quick.columns("clock")
    );
  }
}
