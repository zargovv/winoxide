//! What the PC is connected with, as tiles, and how it spends its power. What
//! has no official switch leads to where Windows has it.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, px,
};
use lithe::widgets::icon;
use lithe::{Key, SegmentedStyle, SpringCfg, hp, interactive, layer, mix, press_scale, segmented};
use look::Theme;

use crate::bar::View;
use crate::draw::{NAME, SMALL, on};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::sys::{self, Battery, Links, Mode, Net, Panel, Radio};

/// The network, or the battery, in two lines.
const HEAD: f32 = 52.0;
const TILE: f32 = 56.0;
const BETWEEN: f32 = 6.0;
/// What is below them.
const AFTER: f32 = 4.0;
const ACROSS: usize = 3;
const MODE: f32 = 64.0;

/// What a tile does.
#[derive(Clone, Copy)]
enum Does {
  /// Switches it. Beside that it leads to a page of Windows' settings.
  Turn(Radio, &'static str),
  Page(&'static str),
  Press(Panel),
}

struct Tile {
  key: &'static str,
  label: String,
  does: Does,
  on: bool,
}

/// Those there are: without its radio, a switch would do nothing.
fn tiles(links: &Links) -> Vec<Tile> {
  let tile = |key, label: &str, does| Tile {
    key,
    label: label.into(),
    does,
    on: false,
  };
  let mut all = Vec::new();
  if let Some(on) = links.wifi {
    let does = Does::Turn(Radio::Wifi, "ms-availablenetworks:");
    all.push(Tile {
      on,
      ..tile("wifi", "Wi-Fi", does)
    });
  }
  if let Some(on) = links.bluetooth {
    let label = match links.devices.as_slice() {
      [only] if on => only.as_str(),
      [_, ..] if on => &format!("{} devices", links.devices.len()),
      _ => "Bluetooth",
    };
    let does = Does::Turn(Radio::Bluetooth, "ms-settings:bluetooth");
    all.push(Tile {
      on,
      ..tile("bluetooth", label, does)
    });
  }
  let page = Does::Page;
  all.extend([
    tile(
      "airplane",
      "Airplane mode",
      page("ms-settings:network-airplanemode"),
    ),
    tile("night", "Night light", page("ms-settings:nightlight")),
    tile("access", "Accessibility", page("ms-settings:easeofaccess")),
    tile("nearby", "Nearby sharing", page("ms-settings:crossdevice")),
    tile("captions", "Live captions", Does::Press(Panel::Captions)),
    tile("cast", "Cast", Does::Press(Panel::Cast)),
    tile("project", "Project", Does::Press(Panel::Project)),
  ]);
  all
}

/// How wide each is.
fn wide() -> f32 {
  (INNER - BETWEEN * (ACROSS - 1) as f32) / ACROSS as f32
}

fn tall(tiles: usize) -> f32 {
  let rows = tiles.div_ceil(ACROSS) as f32;
  rows * TILE + (rows - 1.0).max(0.0) * BETWEEN + AFTER
}

/// "2 h 10 min".
fn lasts(minutes: u32) -> String {
  match (minutes / 60, minutes % 60) {
    (0, m) => format!("{m} min"),
    (h, 0) => format!("{h} h"),
    (h, m) => format!("{h} h {m} min"),
  }
}

fn says(battery: Battery) -> String {
  let state = match battery {
    Battery {
      plugged: true,
      percent: 100,
      ..
    } => "Full".into(),
    Battery { plugged: true, .. } => "Plugged in".into(),
    Battery {
      minutes: Some(left),
      ..
    } => format!("About {} left", lasts(left)),
    _ => "On battery".into(),
  };
  if battery.saves {
    format!("{state}, saving energy")
  } else {
    state
  }
}

impl View {
  pub(crate) fn links_rows(
    &mut self,
    powered: bool,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Vec<Row> {
    let s = self.state.read(cx);
    let (net, links) = (s.net, s.links.clone());
    let words = match net {
      Net { there: false, .. } => "Not connected",
      Net {
        internet: false, ..
      } => "No internet",
      _ => "Connected",
    };
    let glyph = match net {
      Net {
        there, internet, ..
      } if !there || !internet => "offline",
      Net { wifi: true, .. } => "wifi",
      _ => "wired",
    };
    let name = match links.network.clone().filter(|_| net.there) {
      Some(name) => name,
      None if net.there => "Network".into(),
      None => "No network".into(),
    };
    let to: fn() = if links.wifi.is_some() {
      || sys::open_page("ms-availablenetworks:")
    } else {
      || sys::open_page("ms-settings:network-status")
    };
    let picture = icon(glyph, 20.0, t.text).into_any_element();
    let mut rows = vec![row(
      "net",
      HEAD,
      self.head("net", picture, name, words.into(), to, t, cx),
    )];
    let all = tiles(&links);
    let high = tall(all.len());
    let each = all.into_iter().enumerate().map(|(i, one)| {
      let tile = self.tile(one, t, cx);
      let (along, down) = ((i % ACROSS) as f32, (i / ACROSS) as f32);
      let place = div().absolute().left(px(along * (wide() + BETWEEN)));
      place.top(px(down * (TILE + BETWEEN))).child(tile)
    });
    let each: Vec<_> = each.collect();
    let grid = div().relative().h(px(high)).children(each);
    rows.push(row("tiles", high, grid.into_any_element()));
    if powered && let Some(mode) = links.mode {
      rows.push(ruled("mode", MODE, self.mode(mode, t, cx), t));
    }
    let end = self.line("links", "Windows' quick settings".into(), t, cx, || {
      sys::open_panel(Panel::QuickSettings);
    });
    rows.push(ruled("links.end", LINE, end, t));
    rows
  }

  pub(crate) fn power_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let s = self.state.read(cx);
    let (battery, mode) = (s.now.battery, s.links.mode);
    let mut rows = Vec::new();
    let to = || sys::open_page("ms-settings:powersleep");
    if let Some(battery) = battery {
      let percent = format!("{}%", battery.percent);
      let picture = icon("battery", 20.0, t.text).into_any_element();
      let head = self.head("battery", picture, percent, says(battery), to, t, cx);
      rows.push(row("battery", HEAD, head));
    }
    if let Some(mode) = mode {
      rows.push(ruled("mode", MODE, self.mode(mode, t, cx), t));
    }
    let end = self.line("power", "Power settings".into(), t, cx, to);
    rows.push(ruled("power.end", LINE, end, t));
    rows
  }

  /// What it is about, and how it is. A click has more of it.
  #[expect(clippy::too_many_arguments, reason = "two lines and a picture")]
  fn head(
    &mut self,
    key: &str,
    picture: AnyElement,
    name: String,
    words: String,
    to: fn(),
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let key = format!("head:{key}");
    let (hover, press) = hp(self, &key);
    let lines = div()
      .flex_1()
      .min_w_0()
      .child(
        div()
          .truncate()
          .text_size(px(NAME + 1.0))
          .line_height(px(18.))
          .child(name),
      )
      .child(
        div()
          .truncate()
          .line_height(px(16.))
          .text_color(t.dim)
          .child(words),
      );
    let content = div()
      .size_full()
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(12.))
      .child(picture)
      .child(lines)
      .child(icon("chevron", 12.0, mix(t.dim, t.text, hover)));
    let head = div()
      .id(SharedString::from(key.clone()))
      .w(px(INNER))
      .h(px(HEAD - 6.0))
      .rounded(px(8.))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(move |v, _, _, cx| v.leave_for(to, cx)));
    interactive(&key, head, cx).into_any_element()
  }

  /// One that is switched is lit while it is on; a chevron leads away.
  fn tile(&mut self, tile: Tile, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let Tile {
      key: name,
      label,
      does,
      on: is,
    } = tile;
    let key = format!("tile:{name}");
    let (hover, press) = hp(self, &key);
    let lit = self
      .m
      .spring(Key::new(&key).join(".lit"), on(is), SpringCfg::SNAPPY)
      .clamp(0.0, 1.0);
    let ink = mix(t.text, t.on_accent(), lit);
    let rests = mix(t.field, t.row, hover.clamp(0.0, 1.0));
    let words = div()
      .w_full()
      .px(px(6.))
      .text_center()
      .truncate()
      .text_size(px(11.))
      .line_height(px(14.))
      .child(label);
    let content = div()
      .size_full()
      .flex()
      .flex_col()
      .items_center()
      .justify_center()
      .gap(px(5.))
      .text_color(ink)
      .child(icon(name, 18.0, ink))
      .child(words);
    let body = div()
      .id(SharedString::from(key.clone()))
      .size_full()
      .rounded(px(8.))
      .bg(mix(rests, t.accent.opacity(1.0 - 0.1 * hover), lit))
      .child(layer(content).scale(press_scale(press, 0.06)))
      .on_click(cx.listener(move |v, _, _, cx| match does {
        Does::Turn(radio, _) => v.state.update(cx, |s, cx| s.turn(radio, cx)),
        Does::Page(page) => v.leave_for(move || sys::open_page(page), cx),
        Does::Press(panel) => v.leave_for(move || sys::open_panel(panel), cx),
      }));
    let body = interactive(&key, body, cx);
    let leads = match does {
      Does::Turn(_, page) => self.leads(name, page, ink, cx),
      _ => div()
        .absolute()
        .top(px(6.))
        .right(px(6.))
        .child(icon("chevron", 9.0, t.faint))
        .into_any_element(),
    };
    div()
      .relative()
      .flex_none()
      .w(px(wide()))
      .h(px(TILE))
      .child(body)
      .child(leads)
      .into_any_element()
  }

  /// The corner of a switch that leads to all there is about it.
  fn leads(
    &mut self,
    name: &str,
    page: &'static str,
    ink: gpui::Hsla,
    cx: &Context<Self>,
  ) -> AnyElement {
    let key = format!("leads:{name}");
    let (hover, press) = hp(self, &key);
    let sign = layer(icon("chevron", 10.0, ink)).scale(press_scale(press, 0.12));
    let corner = div()
      .id(SharedString::from(key.clone()))
      .absolute()
      .top_0()
      .right_0()
      .size(px(24.))
      .rounded(px(8.))
      .flex()
      .items_center()
      .justify_center()
      .bg(ink.opacity(0.18 * hover.clamp(0.0, 1.0)))
      .occlude()
      .child(sign)
      .on_click(cx.listener(move |v, _, _, cx| {
        v.leave_for(move || sys::open_page(page), cx);
      }));
    interactive(&key, corner, cx).into_any_element()
  }

  fn mode(&mut self, now: Mode, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let switch = segmented(
      self,
      "mode",
      &["Efficiency", "Balanced", "Performance"],
      now as usize,
      &SegmentedStyle {
        behind: t.raised,
        track: t.field,
        indicator: t.raised,
        indicator_shadow: Vec::new(),
        text: t.dim,
        text_selected: t.text,
        width: INNER - 8.0,
        height: 30.0,
        radius: 8.0,
        inset: 2.0,
        font_size: SMALL,
      },
      cx,
      |v, at, cx| {
        if let Some(mode) = Mode::ALL.get(at) {
          v.state.update(cx, |s, cx| s.run_at(*mode, cx));
        }
      },
    );
    div()
      .px(px(4.))
      .child(
        div()
          .px(px(6.))
          .pb(px(6.))
          .line_height(px(18.))
          .text_color(t.dim)
          .child("Power mode"),
      )
      .child(switch)
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::panel::{INSET, RULE};

  #[test]
  fn only_radios_that_are_there_have_a_switch() {
    let keys = |links: &Links| tiles(links).iter().map(|t| t.key).collect::<Vec<_>>();
    assert!(!keys(&Links::default()).contains(&"wifi"));
    let mut links = Links {
      bluetooth: Some(true),
      devices: vec!["Headphones".into()],
      ..Links::default()
    };
    assert_eq!(keys(&links)[0], "bluetooth");
    assert_eq!(tiles(&links)[0].label, "Headphones");
    links.devices.push("Mouse".into());
    assert_eq!(tiles(&links)[0].label, "2 devices");
    links.bluetooth = Some(false);
    assert_eq!(tiles(&links)[0].label, "Bluetooth");
  }

  #[test]
  fn the_battery_says_how_it_is() {
    let battery = |plugged, minutes| Battery {
      percent: 60,
      plugged,
      minutes,
      saves: false,
    };
    assert_eq!(says(battery(false, Some(130))), "About 2 h 10 min left");
    assert_eq!(says(battery(false, Some(60))), "About 1 h left");
    assert_eq!(says(battery(false, None)), "On battery");
    assert_eq!(says(battery(true, None)), "Plugged in");
  }

  #[test]
  fn all_tiles_fit_above_the_bar() {
    let most = INSET * 2.0 + HEAD + tall(9) + RULE + MODE + RULE + LINE;
    assert!(most < 480.0, "{most}");
  }
}
