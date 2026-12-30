//! How a bar looks: its pieces, what is on them, the tray's popup, and the
//! names of things.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use gpui::{
  AnyElement, Bounds, ClickEvent, Context, Corners, Div, Hsla, InteractiveElement as _,
  IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point,
  Render, RenderImage, ScrollEvent, SharedString, Stateful, StatefulInteractiveElement as _,
  Styled as _, TextRun, Transformation, Window, canvas, div, fill, img, point, px, radians, size,
};
use lithe::expansion::{Body, paint, zoom};
use lithe::platform::elsewhere::Elsewhere;
use lithe::widgets::icon;
use lithe::{
  Emerge, Key, ScrollbarStyle, SpringCfg, hp, interactive, layer, mix, press_scale, swap_style,
};
use look::{FONT, MenuHost as _, Theme};

use crate::bar::{GAP, ROOM, START, View, cut};
use crate::drag::{CELL, Held, ICON_STEP, INSET};
use crate::mica::GRAIN;
use crate::model::{Entry, Shown, maximized};
use crate::notice::{Notice, Press};
use crate::panel::BUTTONS;
use crate::plan::{
  BUTTON, EDGES, HEIGHT, MARGIN, PAD, Plan, REACH, REACH_BELOW, STEP, Shape, Wide, goes_on, plan,
  reveal, view, whole,
};
use crate::sky::WEATHER;
use crate::state::{ICON, When};
use crate::sys::{Battery, Layout, Net, Volume};
use crate::told::{Progress, Stand};
use crate::widgets::{MEDIA, PLAYS};

/// How the bar settles on the edge. It is the widest thing on the screen, so
/// it is slow, and it comes to a stop at the sides without swinging past them.
const SETTLE: SpringCfg = SpringCfg::new(0.55, 1.0);
/// How an icon swings after its window went down to it or came up from it,
/// and how hard it is pushed, in px a second: some 5 px far.
const SWING: SpringCfg = SpringCfg::new(0.36, 0.48);
const SWINGS: &str = ".swing";
const PUSH: f32 = 175.0;
/// How an icon steps forward as its window gets the focus, and the one before
/// steps back: some 8 % larger, and half of that smaller.
const NOD: SpringCfg = SpringCfg::new(0.42, 0.6);
/// On an app that asks for the user.
const DOT: f32 = 8.0;
/// The picture an app has on its icon.
const BADGE: f32 = 15.0;
const NODS: &str = ".nod";
const FORWARD: f32 = 2.4;
const BACK: f32 = -1.2;
/// How long the pointer rests on something before that is named, and how
/// long the name stays after it: long enough to get to the next one.
const REST: f32 = 0.35;
const STAYS: f32 = 0.14;
const TIP: f32 = 28.0;
const TIP_PAD: f32 = 10.0;
/// A notch of the wheel over the volume.
const NOTCH: f32 = 0.02;
/// The words on the tray's side, and in a name.
pub(crate) const SMALL: f32 = 11.5;
pub(crate) const NAME: f32 = 12.0;
const LETTERS: usize = 90;
/// The popup without an icon.
const NOTHING: (f32, f32) = (164.0, 44.0);
const COLUMNS: usize = 5;

/// The name of what the pointer is on.
#[derive(Default)]
pub struct Tip {
  /// What it is about, and where: its middle, and the name's lower edge.
  about: Option<(SharedString, f32, f32)>,
  /// The words that are seen, with how wide they are: the last ones while
  /// they give way to the next.
  words: Vec<(u64, SharedString, f32)>,
  /// Counts how often it came.
  times: u64,
}

/// A tray icon whose program took it away.
pub struct Ghost {
  id: u64,
  at: Point<f32>,
  side: f32,
  picture: Arc<RenderImage>,
  there: bool,
}

/// Puts an element where it is to the fraction of a pixel: its box is on
/// whole ones of the screen, and the rest is composited.
/// Scrollbars in the panel's own margin, off the buttons in its rows.
pub(crate) fn beside(t: &Theme) -> ScrollbarStyle {
  ScrollbarStyle {
    thickness: 3.0,
    thickness_hover: 5.0,
    thickness_active: 6.0,
    inset: 2.0,
    outside: Some(0.0),
    ..t.bars()
  }
}

pub(crate) fn placed(x: f32, y: f32, scale: f32, el: impl IntoElement) -> AnyElement {
  let down = |v: f32| (v * scale + 0.02).floor() / scale;
  let rest = |v: f32| {
    let rest = v - down(v);
    if rest * scale < 0.03 { 0.0 } else { rest }
  };
  layer(
    div()
      .absolute()
      .left(px(down(x)))
      .top(px(down(y)))
      .child(el),
  )
  .offset(rest(x), rest(y))
  .into_any_element()
}

/// A piece of the bar's material, or of the plain color where there is none.
#[derive(Clone)]
pub(crate) struct Piece {
  pub(crate) at: Bounds<Pixels>,
  pub(crate) radius: f32,
  pub(crate) plain: Hsla,
  /// The material, and where all of it would be.
  pub(crate) mica: Option<(Arc<RenderImage>, Bounds<Pixels>)>,
  /// Over the material.
  pub(crate) cover: Hsla,
  pub(crate) edge: Hsla,
  pub(crate) shadow: gpui::BoxShadow,
}

impl Piece {
  pub(crate) fn paint(self) -> AnyElement {
    canvas(
      |_, _, _| {},
      move |_, (), window, _| {
        let radii = Corners::all(px(self.radius));
        window.paint_drop_shadows(self.at, radii, &[self.shadow]);
        window.paint_quad(fill(self.at, self.plain).corner_radii(radii));
        if let Some((mica, all)) = self.mica {
          let _ = window.paint_image(self.at, all, radii, mica, 0, false);
        }
        window.paint_quad(
          fill(self.at, self.cover)
            .corner_radii(radii)
            .border_widths(px(1.))
            .border_color(self.edge),
        );
      },
    )
    .absolute()
    .inset_0()
    .into_any_element()
  }
}

/// Where the apps are seen, while there are too many for all of them.
struct Seen {
  from: f32,
  to: f32,
  /// Where what cuts them off starts. 0: nothing does.
  clip: f32,
}

impl Seen {
  /// How much of something is inside.
  fn part(&self, x: f32, wide: f32) -> f32 {
    if self.clip < 1.0 {
      return 1.0;
    }
    let inside = (x + wide).min(self.to) - x.max(self.from);
    (inside / wide.max(1.0)).clamp(0.0, 1.0)
  }
}

/// How wide a line of text is.
pub(crate) fn wide(text: &str, at: f32, window: &Window) -> f32 {
  let run = TextRun {
    len: text.len(),
    font: gpui::font(FONT),
    ..TextRun::default()
  };
  let line = window
    .text_system()
    .shape_line(text.to_string().into(), px(at), &[run], None);
  f32::from(line.width).ceil()
}

pub(crate) fn on(b: bool) -> f32 {
  f32::from(u8::from(b))
}

/// The parts of the tray's side, and how wide each is.
const PARTS: [&str; 7] = [
  "tray", "icons", "typing", "net", "sound", "battery", "clock",
];
/// How wide a part with nothing but a sign is.
const SIGN: f32 = 32.0;

impl View {
  fn parts(&self, window: &Window, cx: &Context<Self>) -> [f32; PARTS.len()] {
    let s = self.state.read(cx);
    let (bar, _) = s.icons();
    let battery = s.now.battery.map(battery);
    let typing = s.layouts.now();
    let clock = wide(&s.now.time, SMALL, window).max(wide(&s.now.date, SMALL, window));
    let all = [
      28.0,
      bar.len() as f32 * ICON_STEP,
      typing.map_or(0.0, |l| wide(&l.short, SMALL, window) + 16.0),
      on(cfg!(target_os = "windows")) * SIGN,
      on(s.volume.is_some()) * SIGN,
      battery.map_or(0.0, |b| wide(&b, SMALL, window) + 35.0),
      clock + 16.0,
    ];
    all.map(|w| (w * self.monitor.scale).ceil() / self.monitor.scale)
  }

  /// A button of the bar: as tall as the bar and down to the screen's edge,
  /// and next to its neighbors, so that the pointer is always on one. What is
  /// seen of it is smaller.
  fn button(
    &mut self,
    key: &str,
    (reach, seen): (f32, f32),
    lit: Hsla,
    content: impl IntoElement,
    cx: &Context<Self>,
  ) -> Stateful<Div> {
    let (_, press) = hp(self, key);
    let hit = div()
      .id(SharedString::from(key.to_string()))
      .relative()
      .w(px(reach))
      .h(px(HEIGHT + MARGIN))
      .child(
        div()
          .absolute()
          .top(px(PAD))
          .left(px((reach - seen) / 2.0))
          .w(px(seen))
          .h(px(BUTTON))
          .rounded(px(9.))
          .bg(lit)
          .flex()
          .items_center()
          .justify_center()
          .child(self.anchors.track(key.to_string()))
          .child(layer(content).scale(press_scale(press, 0.1))),
      );
    interactive(key, hit, cx)
  }

  pub(crate) fn lit(&mut self, key: &str, t: &Theme, cx: &Context<Self>) -> Hsla {
    let (hover, _) = hp(self, key);
    // Lit, too, while what came from it is open.
    let menu = key == START && self.asked.as_deref() == Some(key) && self.state.read(cx).seen.ours;
    let open = key == "tray" && self.pop || self.panel == Some(key) || menu;
    let held = Key::new(key).join(".held");
    let held = self.m.spring(held, on(open), SpringCfg::SNAPPY);
    t.row.opacity(hover.max(held).clamp(0.0, 1.0) * 0.8)
  }

  /// The icon of an app, with what is to be seen about it.
  fn app_face(
    &mut self,
    entry: &Entry,
    name: Key,
    front: f32,
    t: &Theme,
    cx: &Context<Self>,
  ) -> Div {
    let wants = name.join(".wants");
    let wants = self.m.spring(wants, on(entry.wants), SpringCfg::PLAYFUL);
    // How much of it is at work, as a mark under it.
    let mark = match (entry.here.len(), entry.elsewhere.is_empty()) {
      (0, true) => 0.0,
      (0, false) => 4.0,
      (1, _) if entry.front => 16.0,
      (1, _) => 6.0,
      (_, _) if entry.front => 20.0,
      _ => 12.0,
    };
    let (told, badge) = self.state.read(cx).told(entry);
    let mark = if told.is_some() { ICON } else { mark };
    let mark = self.m.px(name.join(".mark"), mark, SpringCfg::DEFAULT);
    let mark = mark.max(0.0);
    let (works, done, its) = self.works(name, told, t);
    let badge = self.badge(&entry.app, name, badge);
    let scale = self.monitor.scale;
    let picture = self.state.read(cx).known.get(&entry.app);
    let picture = picture.and_then(|k| k.icon.at(ICON, scale));
    // Down with a window that is minimized, up with one that comes back.
    let swing = self.m.px(name.join(SWINGS), 0.0, SWING);
    let picture = div().size(px(ICON)).child(picture.map_or_else(
      || icon("program", ICON, t.dim).into_any_element(),
      |i| img(i).size(px(ICON)).into_any_element(),
    ));
    let nod = self.m.spring(name.join(NODS), 0.0, NOD);
    let picture = layer(picture)
      .offset(0.0, swing)
      .scale(1.0 - swing * 0.008 + nod);
    // It asks for the user with a dot, and is never lit for that: that is how
    // the window in front looks.
    let dot = (wants > 0.01).then(|| {
      let dot = div().absolute().top(px(5.)).right(px(5.));
      let dot = dot.size(px(DOT)).rounded_full().bg(t.calls);
      layer(dot).scale(wants.max(0.0)).offset(0.0, swing)
    });
    // As long as it is at something, the mark fills up with that.
    let line = |part: f32, fill: Hsla| {
      let line = paint(
        move |laid| {
          let from = laid.center().x - px(mark / 2.0);
          let wide = px((mark * part).max(mark.min(3.0)));
          Bounds::new(point(from, laid.bottom() - px(4.)), size(wide, px(3.)))
        },
        Body {
          fill,
          radius: 1.5,
          ..Body::default()
        },
      );
      line.absolute().inset_0()
    };
    let plain = mix(t.faint, t.calls, wants.clamp(0.0, 1.0));
    let plain = mix(plain, t.accent, front);
    let under = line(1.0, mix(plain, t.faint.opacity(t.faint.a * 0.5), works));
    let over = (works > 0.01).then(|| line(done, its.opacity(works)));
    div()
      .size(px(BUTTON))
      .relative()
      .flex()
      .items_center()
      .justify_center()
      .child(picture)
      .children(dot)
      .children(badge.map(|b| layer(b).offset(0.0, swing)))
      .child(under)
      .children(over)
  }

  /// Whether an app is at something, how far it is, and the color of that.
  fn works(&mut self, name: Key, told: Option<Progress>, t: &Theme) -> (f32, f32, Hsla) {
    let works = self
      .m
      .spring(name.join(".works"), on(told.is_some()), SpringCfg::DEFAULT);
    let works = works.clamp(0.0, 1.0);
    // Where nobody knows how far, all of it is lit, but less.
    let (part, color) = match told {
      Some(Progress {
        stand: Stand::Busy, ..
      }) => (1.0, t.accent.opacity(0.55)),
      Some(p) => {
        let color = match p.stand {
          Stand::Failed => t.danger,
          Stand::Paused => t.calls,
          Stand::Busy | Stand::Going => t.accent,
        };
        (f32::from(p.done) / 100.0, color)
      }
      // It went, and most often because it was through.
      None => (1.0, t.accent),
    };
    let key = name.join(".done");
    if works < 0.01 {
      self.m.set(key, part);
    }
    let done = self.m.spring(key, part, SpringCfg::DEFAULT);
    let color = self.m.color(name.join(".its"), color, SpringCfg::SNAPPY);
    (works, done.clamp(0.0, 1.0), color)
  }

  /// The small picture an app has on its icon, as long as any of it is seen.
  fn badge(
    &mut self,
    app: &str,
    name: Key,
    now: Option<Arc<RenderImage>>,
  ) -> Option<impl IntoElement + use<>> {
    let there = name.join(".badge");
    let there = self.m.spring(there, on(now.is_some()), SpringCfg::PLAYFUL);
    if let Some(now) = now {
      self.badges.insert(app.into(), now);
    } else if there < 0.02 {
      self.badges.remove(app);
    }
    let picture = self.badges.get(app)?.clone();
    let at = div().absolute().right(px(3.)).bottom(px(7.));
    let badge = at.child(img(picture).size(px(BADGE)));
    Some(
      layer(badge)
        .scale(there.max(0.0))
        .opacity(there.clamp(0.0, 1.0)),
    )
  }

  /// The button of an app, `wide` as it is on its way in or out. True if it
  /// is off its place, over the others.
  fn app(
    &mut self,
    shown: &Shown,
    slot: usize,
    (x, y, wide): (f32, f32, f32),
    view: &Seen,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> (AnyElement, bool) {
    let entry = &shown.entry;
    let held = Held::App(entry.app.clone());
    let key = held.key();
    let (hover, _) = hp(self, &key);
    // It stays lit for as long as its menu or its windows are open.
    let open = self.menus.is_open() && self.asked.as_ref() == Some(&key)
      || self.peeks.open() == Some(&entry.app);
    let name = Key::new(&key);
    let front = name.join(".front");
    let front = self
      .m
      .spring(front, on(entry.front || open), SpringCfg::SNAPPY);
    let raised = self.lift(&key);
    let light = t.row.opacity((hover * 0.8 + front * 0.6).clamp(0.0, 1.0));
    let content = self.app_face(entry, name, front, t, cx);
    let scale = self.monitor.scale;
    // It fades as it scrolls out at an end.
    let part = view.part(x, wide);
    let there = (wide / STEP).clamp(0.0, 1.0);
    let base = point(x + (wide - STEP) / 2.0, y);
    if shown.gone {
      let content = div()
        .pt(px(PAD))
        .pl(px((STEP - BUTTON) / 2.0))
        .child(content);
      let el = layer(content)
        .scale(0.6 + 0.4 * there)
        .opacity(there * part);
      return (placed(base.x - view.clip, base.y, scale, el), false);
    }
    let middle = point(STEP / 2.0, PAD + BUTTON / 2.0);
    let off = self.off(&key, slot, base + middle);
    let (left, right, middle) = (entry.clone(), entry.clone(), entry.app.clone());
    let el = self
      .button(&key, (STEP, BUTTON), light, content, cx)
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, _, _| v.take_hold(held.clone(), e.position)),
      )
      .on_click(cx.listener(move |v, _, window, cx| {
        if !std::mem::take(&mut v.landed) {
          v.clicked(&left, window, cx);
        }
      }))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |v, _, window, cx| v.app_menu(&right, window, cx)),
      )
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |v, _, _, cx| v.state.update(cx, |s, cx| s.launch(&middle, cx))),
      );
    // Too many of them lie over each other at the edges.
    let el = layer(el)
      .scale((0.6 + 0.4 * there) * (1.0 + 0.08 * raised))
      .opacity(there * part.max(raised.min(1.0)));
    // What is held is over the others, and over the ends.
    let away = raised > 0.01 || view.clip < 1.0 && off.x.abs() > 1.0;
    let clip = if away { 0.0 } else { view.clip };
    let el = placed(base.x + off.x - clip, base.y + off.y, scale, el);
    (el, away)
  }

  /// Another program's icon, its button from `base` on. True if it is off its
  /// place.
  fn notice(
    &mut self,
    n: &Notice,
    (slot, on_bar): (usize, bool),
    base: Point<f32>,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> Option<(AnyElement, bool)> {
    let picture = self.state.read(cx).pictures.get(&n.id).cloned();
    let (icon, picture) = picture?;
    let held = Held::Icon(n.key.clone());
    let key = held.key();
    let scale = self.monitor.scale;
    // As it was made, if that is about right.
    let own = icon.side as f32 / scale;
    let side = if (14.0..=20.0).contains(&own) {
      own
    } else {
      16.0
    };
    let there = Key::new(&key).join(".there");
    let there = self.m.spring_from(there, 0.0, 1.0, SpringCfg::DEFAULT);
    let raised = self.lift(&key);
    // What lies under it has another shape on the bar than in the popup.
    let glow = self
      .lit(&key, t, cx)
      .opacity((1.0 - raised).clamp(0.0, 1.0));
    let cell = if on_bar {
      size(ICON_STEP, HEIGHT + MARGIN)
    } else {
      size(CELL, CELL)
    };
    let middle = if on_bar {
      PAD + BUTTON / 2.0
    } else {
      CELL / 2.0
    };
    let middle = point(cell.width / 2.0, middle);
    let off = self.off(&key, slot * 2 + usize::from(on_bar), base + middle);
    let at = base + off;
    self.ghosts.push(Ghost {
      id: n.id,
      at: at + middle - point(side / 2.0, side / 2.0),
      side,
      picture: picture.clone(),
      there: true,
    });
    let content = img(picture).size(px(side));
    let button = if on_bar {
      self.button(&key, (ICON_STEP, 28.0), glow, content, cx)
    } else {
      let (_, press) = hp(self, &key);
      let face = div()
        .id(SharedString::from(key.clone()))
        .relative()
        .size(px(CELL))
        .rounded(px(8.))
        .bg(glow)
        .flex()
        .items_center()
        .justify_center()
        .child(self.anchors.track(key.clone()))
        .child(layer(content).scale(press_scale(press, 0.1)));
      interactive(&key, face, cx)
    };
    let id = n.id;
    let press = move |v: &mut Self, how: Press, cx: &mut Context<Self>| {
      if let Some(place) = v.anchors.get(&format!("tray:{}", v.key_of(id, cx))) {
        let place = v.physical(place);
        v.state.read(cx).press(id, how, place);
      }
    };
    let over: SharedString = key.clone().into();
    let el = button
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, _, _| v.take_hold(held.clone(), e.position)),
      )
      .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
        if !std::mem::take(&mut v.landed) {
          let twice = e.click_count() == 2;
          press(v, if twice { Press::Double } else { Press::Left }, cx);
        }
      }))
      .on_mouse_up(
        MouseButton::Right,
        cx.listener(move |v, _, _, cx| press(v, Press::Right, cx)),
      )
      .on_mouse_up(
        MouseButton::Middle,
        cx.listener(move |v, _, _, cx| press(v, Press::Middle, cx)),
      )
      .on_mouse_move(cx.listener(move |v, _, _, cx| {
        if v.told.as_ref() != Some(&over) {
          v.told = Some(over.clone());
          press(v, Press::Over, cx);
        }
      }));
    let el = layer(el)
      .scale((0.6 + 0.4 * there) * (1.0 + 0.15 * raised))
      .origin((at + middle).map(px))
      .opacity(there.clamp(0.0, 1.0));
    let away = raised > 0.01 || off.x.abs() + off.y.abs() > 1.0;
    Some((placed(at.x, at.y, scale, el), away))
  }

  fn key_of(&self, id: u64, cx: &Context<Self>) -> String {
    let notices = &self.state.read(cx).notices;
    let found = notices.iter().find(|n| n.id == id);
    found.map(|n| n.key.clone()).unwrap_or_default()
  }

  /// The tray's side from `x` on: other programs' icons, the network, the
  /// volume, the battery and the clock.
  fn status(
    &mut self,
    (mut x, y): (f32, f32),
    wide: &[f32; PARTS.len()],
    t: &Theme,
    cx: &mut Context<Self>,
    over: &mut Vec<AnyElement>,
  ) -> Vec<AnyElement> {
    let scale = self.monitor.scale;
    let s = self.state.read(cx);
    let (now, volume, net) = (s.now.clone(), s.volume, s.net);
    let typing = s.layouts.now().cloned();
    let (icons, _) = s.icons();
    let mut all = Vec::new();
    let glyph = |name: &str, side: f32, color: Hsla| icon(name, side, color).into_any_element();
    for (key, wide) in PARTS.into_iter().zip(*wide) {
      let from = x;
      x += wide;
      if key == "icons" {
        // Also where the first one would be.
        (self.spots.icons, self.spots.many) = (from, icons.len());
      }
      if wide < 1.0 {
        continue;
      }
      if key == "icons" {
        for (i, n) in icons.iter().enumerate() {
          let base = point(from + i as f32 * ICON_STEP, y);
          if let Some((el, away)) = self.notice(n, (i, true), base, t, cx) {
            if away { &mut *over } else { &mut all }.push(el);
          }
        }
        continue;
      }
      let content = match key {
        "tray" => {
          let turned = self.m.spring("turned", on(self.pop), SpringCfg::DEFAULT);
          let half = Transformation::rotate(radians(std::f32::consts::PI * turned));
          let arrow = icon("tray", 16.0, t.dim).with_transformation(half);
          arrow.into_any_element()
        }
        "net" => glyph(
          match net {
            Net { there: false, .. }
            | Net {
              internet: false, ..
            } => "offline",
            Net { wifi: true, .. } => "wifi",
            Net { .. } => "wired",
          },
          18.0,
          if net.internet && net.there {
            t.text
          } else {
            t.dim
          },
        ),
        "typing" => self.typing(typing.as_ref(), wide),
        "sound" => self.speaker("sound", volume, t),
        "battery" => {
          let low = now.battery.is_some_and(|b| b.percent <= 10 && !b.plugged);
          div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(icon("battery", 18.0, if low { t.danger } else { t.text }))
            .children(now.battery.map(battery))
            .into_any_element()
        }
        _ => div()
          .flex()
          .flex_col()
          .items_end()
          .line_height(px(15.))
          .child(
            div()
              .relative()
              .child(self.news(t, cx))
              .child(now.time.clone()),
          )
          .child(div().text_color(t.dim).child(now.date.clone()))
          .into_any_element(),
      };
      let glow = self.lit(key, t, cx);
      let button = self.button(key, (wide, wide), glow, content, cx);
      let button = button.on_click(cx.listener(move |v, _, window, cx| match key {
        "tray" => v.toggle_pop(window, cx),
        "typing" => v.layout_menu(window, cx),
        "icons" => {}
        _ => v.toggle_panel(key, window, cx),
      }));
      let button = if key == "sound" {
        Self::heeds_wheel(button, cx)
      } else {
        button
      };
      all.push(placed(from, y, scale, button));
    }
    all
  }

  /// Start, with a mark on it for what another plugin has going on: what ends
  /// that is in its menu.
  fn start_icon(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    const MARK: f32 = 14.0;
    let sign = self.state.read(cx).signs.first().cloned();
    let there = self
      .m
      .spring("signed", on(sign.is_some()), SpringCfg::PLAYFUL);
    if let Some(sign) = sign {
      self.signed = sign.glyph;
    }
    let mark = div()
      .absolute()
      .right(px(-5.))
      .bottom(px(-5.))
      .size(px(MARK))
      .rounded_full()
      .bg(t.raised)
      .flex()
      .items_center()
      .justify_center()
      .child(icon(self.signed, MARK - 4.0, t.text));
    let mark = (there > 0.01).then(|| {
      let mark = layer(mark).scale(0.5 + 0.5 * there);
      mark.opacity(there.clamp(0.0, 1.0))
    });
    let nod = self.m.spring(Key::new(START).join(NODS), 0.0, NOD);
    let sign = div()
      .relative()
      .size(px(20.))
      .child(icon("start", 20.0, t.accent))
      .children(mark);
    layer(sign).scale(1.0 + nod).into_any_element()
  }

  /// The layout that is typed with. One gives way to the next.
  fn typing(&mut self, now: Option<&Layout>, wide: f32) -> AnyElement {
    let Some(now) = now else {
      return div().into_any_element();
    };
    if self.typed.last() != Some(&now.short) {
      self.typed.retain(|s| *s != now.short);
      self.typed.push(now.short.clone());
    }
    let layers = self.m.swap("typing", Key::new(&now.short).hash());
    let reduced = self.m.reduced();
    let each = layers.into_iter().filter_map(|l| {
      let of = |s: &&String| Key::new(s).hash() == l.id;
      let said = self.typed.iter().find(of)?.clone();
      let style = swap_style(l, reduced);
      let word = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(said);
      let word = layer(word).opacity(style.opacity).blur(style.blur * 0.4);
      Some(word.into_any_element())
    });
    let each: Vec<AnyElement> = each.collect();
    div()
      .relative()
      .w(px(wide))
      .h(px(20.))
      .children(each)
      .into_any_element()
  }

  /// The wheel over the apps scrolls them.
  fn scrolls(view: &Seen, top: f32, cx: &Context<Self>) -> AnyElement {
    div()
      .id("apps")
      .absolute()
      .left(px(view.from))
      .top(px(top))
      .w(px(view.to - view.from))
      .h(px(HEIGHT + MARGIN))
      .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
        let by = e.delta.pixel_delta(px(20.)).map(f32::from);
        let by = if by.x.abs() > by.y.abs() { by.x } else { by.y };
        v.scroll = (v.scroll - by).clamp(0.0, v.spots.far);
        cx.notify();
      }))
      .into_any_element()
  }

  /// The volume as a sign: the speaker stays, and what comes out of it changes.
  /// Waves go out one after the other, and back the other way around; the
  /// cross opens where they were.
  pub(crate) fn speaker(&mut self, place: &str, volume: Option<Volume>, t: &Theme) -> AnyElement {
    const SIDE: f32 = 18.0;
    /// Where the waves come from, and the middle of the cross, from the
    /// sign's own middle.
    const MOUTH: f32 = -0.5;
    const CROSS: f32 = 4.5;
    let level = volume.map_or(1.0, |v| if v.muted { 0.0 } else { v.level });
    let waves = [level >= 0.005, level >= 0.5];
    let none = !waves[0];
    // Which one, whether it is there, how long it waits, where it opens from
    // and how small it begins.
    let parts = [
      ("wave", waves[0], if none { 0.05 } else { 0.0 }, MOUTH, 0.55),
      ("wave-far", waves[1], on(waves[1]) * 0.07, MOUTH, 0.6),
      ("cross", none, on(none) * 0.1, CROSS, 0.3),
    ];
    let parts = parts.map(|(name, is, wait, from, least)| {
      let key = Key::new(place).join(".").join(name);
      let there = self.m.delayed(key, on(is), SpringCfg::DEFAULT, wait);
      let size = least + (1.0 - least) * there;
      layer(div().absolute().inset_0().child(icon(name, SIDE, t.text)))
        .scale(size)
        // Scaled about its middle; this makes it about `from`.
        .offset(from * (1.0 - size), 0.0)
        .opacity(there.clamp(0.0, 1.0))
    });
    div()
      .relative()
      .size(px(SIDE))
      .child(icon("speaker", SIDE, t.text))
      .children(parts)
      .into_any_element()
  }

  /// The wheel over the volume changes it, the middle button mutes.
  pub(crate) fn heeds_wheel(button: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
    button
      .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
        let by = f32::from(e.delta.pixel_delta(px(20.)).y);
        if let Some(sound) = &v.state.read(cx).sound
          && by != 0.0
        {
          sound.step(NOTCH * by.signum());
        }
      }))
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(|v, _, _, cx| {
          if let Some(sound) = &v.state.read(cx).sound {
            sound.mute();
          }
        }),
      )
  }

  /// Where the popup is when it is open, with `n` icons in it, and in how
  /// many columns.
  fn panel(&mut self, p: &Plan, arrow: Bounds<Pixels>, n: usize) -> (Bounds<Pixels>, usize) {
    let columns = n.clamp(1, COLUMNS);
    let (w, h) = if n == 0 {
      NOTHING
    } else {
      let rows = n.div_ceil(columns);
      let side = |cells: usize| cells as f32 * CELL + INSET * 2.0;
      (side(columns), side(rows))
    };
    let w = self.m.px("pop.w", w, SpringCfg::DEFAULT);
    let h = self.m.px("pop.h", h, SpringCfg::DEFAULT);
    let screen = f32::from(self.monitor.logical().size.width);
    let left = f32::from(arrow.center().x) - w / 2.0;
    let left = left.clamp(MARGIN, (screen - w - MARGIN).max(MARGIN));
    let top = f32::from(p.main.top()) - GAP - MARGIN - h;
    // On its way it is between pixels; there, on one.
    let resting = self.m.is_settled("pop.w") && self.m.is_settled("pop.h");
    let (left, top) = if resting {
      (
        whole(left, self.monitor.scale),
        whole(top, self.monitor.scale),
      )
    } else {
      (left, top)
    };
    let full = Bounds::new(point(px(left), px(top)), size(px(w), px(h)));
    (self.spots.panel, self.spots.columns) = (Some(full), columns);
    (full, columns)
  }

  /// The popup with the icons that aren't on the bar. Gives where it is now.
  fn popup(
    &mut self,
    p: &Plan,
    t: &Theme,
    cx: &mut Context<Self>,
    over: &mut Vec<AnyElement>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    // Its arrow stays where it is: it comes out from beside it.
    let spring = if self.pop {
      SpringCfg::DEFAULT
    } else {
      SpringCfg::SNAPPY
    };
    let there = self.m.spring("pop", on(self.pop), spring);
    if there < 0.005 && !self.pop {
      self.spots.panel = None;
      self.m.forget("pop.w");
      self.m.forget("pop.h");
      return None;
    }
    let scale = self.monitor.scale;
    let arrow = self.anchors.get("tray")?;
    let (_, icons) = self.state.read(cx).icons();
    let (full, columns) = self.panel(p, arrow, icons.len());
    let mut inside = Vec::new();
    if icons.is_empty() {
      let words = div()
        .w(full.size.width)
        .h(full.size.height)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(NAME))
        .text_color(t.dim)
        .child("No hidden icons");
      let at = full.origin.map(f32::from);
      inside.push(placed(at.x, at.y, scale, words));
    }
    for (i, n) in icons.iter().enumerate() {
      let cell = point((i % columns) as f32, (i / columns) as f32);
      let base = full.origin.map(f32::from) + cell.map(|c| INSET + c * CELL);
      // One after another, as they come out.
      let key = Key::new("pop:").join(&n.key);
      let wait = 0.02 * (i.min(7) as f32) * on(self.pop);
      let came = self
        .m
        .delayed_from(key, 0.0, on(self.pop), SpringCfg::SNAPPY, wait);
      if let Some((el, away)) = self.notice(n, (i, false), base, t, cx) {
        // What is carried isn't part of a popup that is still opening.
        if away && there > 0.9 || self.carries(&n.key) {
          over.push(el);
        } else {
          let el = layer(div().absolute().inset_0().child(el));
          let el = el.opacity(came.clamp(0.0, 1.0));
          inside.push(el.offset(0.0, (1.0 - came) * 6.0).into_any_element());
        }
      }
    }
    let from = (full, arrow);
    Some(self.surface(from, (there, self.pop), inside, t, cx))
  }

  /// A surface that came out from beside what opened it, as far as it is
  /// `there`, with what is on it. Gives where it is now, too.
  pub(crate) fn surface(
    &self,
    (full, beside): (Bounds<Pixels>, Bounds<Pixels>),
    (there, open): (f32, bool),
    inside: Vec<AnyElement>,
    t: &Theme,
    cx: &Context<Self>,
  ) -> (AnyElement, Bounds<Pixels>) {
    let now = Emerge::of(full, beside).now(there);
    let seen = Emerge::seen(there);
    let piece = Piece {
      at: now,
      radius: 12.0,
      plain: t.raised,
      mica: self.mica(t, cx),
      cover: gpui::transparent_black(),
      edge: t.edge,
      shadow: look::shadow(t.shadow, 0.6),
    };
    let (zoom, about) = zoom(full, now);
    let content = layer(div().absolute().inset_0().children(inside))
      .scale(zoom)
      .origin(about)
      .opacity(seen);
    let body = layer(div().absolute().inset_0().child(piece.paint())).opacity(seen);
    let cover = div()
      .absolute()
      .left(full.left())
      .top(full.top())
      .w(full.size.width)
      .h(full.size.height);
    let cover = if open { cover.occlude() } else { cover };
    let el = div()
      .absolute()
      .inset_0()
      .child(body)
      .child(cover)
      .child(content);
    (el.into_any_element(), now)
  }

  /// The material of this screen, and where all of it would be.
  pub(crate) fn mica(
    &self,
    t: &Theme,
    cx: &Context<Self>,
  ) -> Option<(Arc<RenderImage>, Bounds<Pixels>)> {
    let s = self.state.read(cx);
    let [dark, light] = s.materials.get(self.monitor.index)?;
    let mica = if t.is_dark() { dark } else { light }.clone();
    let all = mica.size(0);
    let side = |n: i32| px(n as f32 * GRAIN);
    // The window is the lower end of its screen.
    let above = self.monitor.logical().size.height - px(self.tall());
    let at = point(px(-GRAIN), -above - px(GRAIN));
    Some((
      mica,
      Bounds::new(at, size(side(all.width.0), side(all.height.0))),
    ))
  }

  /// What something is, in words.
  fn words(&self, key: &str, cx: &Context<Self>) -> Option<String> {
    let s = self.state.read(cx);
    if let Some(app) = key.strip_prefix("app:") {
      let mut all = self.shown.iter().filter(|s| !s.gone);
      let entry = &all.find(|s| s.entry.app == app)?.entry;
      let only = match entry.here.as_slice() {
        [only] => s.seen.windows.iter().find(|w| w.id == *only),
        _ => None,
      };
      return Some(only.map_or_else(|| self.name(entry, cx).into(), |w| cut(&w.title)));
    }
    if let Some(key) = key.strip_prefix("key:") {
      self.peeks.open()?;
      let (window, id) = key.split_once(':')?;
      let all = s.buttons.get(&window.parse().ok()?)?;
      let id: u32 = id.parse().ok()?;
      let (button, _) = all.iter().find(|(b, _)| b.id == id)?;
      return Some(cut(&button.tip));
    }
    if let Some(key) = key.strip_prefix("tray:") {
      let tip = &s.notices.iter().find(|n| n.key == key)?.tip;
      let lines = tip.lines().map(str::trim).filter(|l| !l.is_empty());
      let tip = lines.collect::<Vec<_>>().join("  ·  ");
      let short: String = tip.chars().take(LETTERS).collect();
      return Some(short);
    }
    let words = match key {
      START => match s.signs.first() {
        Some(sign) => sign.says.clone(),
        None => "Start".into(),
      },
      "typing" => s.layouts.now()?.name.clone(),
      "tray" if s.has_tray() => "Hidden icons".into(),
      "tray" => "Windows' own taskbar".into(),
      "net" => match s.net {
        Net { there: false, .. } => "No network",
        Net {
          internet: false, ..
        } => "No internet",
        Net { wifi: true, .. } => "Connected over Wi-Fi",
        Net { .. } => "Connected",
      }
      .into(),
      "sound" => match s.volume? {
        v if v.muted => "Muted".into(),
        v => format!("Volume {:.0}%", v.level * 100.0),
      },
      "clock" => match s.news() {
        0 => s.now.day.clone(),
        1 => format!("{}  ·  1 new notification", s.now.day),
        n => format!("{}  ·  {n} new notifications", s.now.day),
      },
      MEDIA => {
        let shown = s.playing()?.media.source;
        let others: Vec<_> = s.media.iter().filter(|m| m.source != shown).collect();
        match others.as_slice() {
          [] => return None,
          [one] => format!("Also: {}", cut(&one.line())),
          more => format!("{} more", more.len()),
        }
      }
      PLAYS => s.playing()?.media.line(),
      WEATHER if self.panel != Some(WEATHER) => crate::sky::words(s),
      _ => return None,
    };
    Some(words)
  }

  /// The words of the name, `left` of them free in a box `w` wide.
  fn said(&mut self, id: u64, left: f32, w: f32) -> Vec<AnyElement> {
    // The words give way to the next ones while it goes there.
    let swap = Key::new("tip.words").number(self.tip.times);
    let layers = self.m.swap(swap, id);
    self
      .tip
      .words
      .retain(|(i, ..)| layers.iter().any(|l| l.id == *i));
    let reduced = self.m.reduced();
    let scale = self.monitor.scale;
    let mut words = Vec::new();
    for l in layers {
      let Some((_, said, wide)) = self.tip.words.iter().find(|(i, ..)| *i == l.id) else {
        continue;
      };
      let style = swap_style(l, reduced);
      let line = div()
        .h(px(TIP))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(NAME))
        .child(said.clone());
      let line = layer(line).opacity(style.opacity).blur(style.blur * 0.4);
      words.push(placed(left + (w - wide) / 2.0, 0.0, scale, line));
    }
    words
  }

  /// What the pointer rests on, named above it.
  #[expect(clippy::many_single_char_names, reason = "places and colors")]
  fn named(
    &mut self,
    p: &Plan,
    t: &Theme,
    window: &Window,
    cx: &Context<Self>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    let quiet = self.menus.is_open() || self.grab.as_ref().is_some_and(|g| g.moved);
    let hovered = self.ptr.hovered.clone().filter(|_| !quiet);
    let found = hovered.and_then(|key| {
      let at = self.anchors.get(&key)?;
      let inside = self.spots.panel.filter(|b| b.contains(&at.center()));
      // Its windows say it themselves.
      let app = key.strip_prefix("app:");
      let mut shown = self
        .shown
        .iter()
        .filter(|s| Some(s.entry.app.as_str()) == app);
      let state = self.state.read(cx);
      let peeks = state.peek || self.peeks.open().is_some();
      let says = |s: &Shown| {
        peeks && !s.entry.here.is_empty()
          || state.playing_in(&s.entry).is_some()
          || state.keyed(&s.entry)
      };
      if shown.any(says) {
        return None;
      }
      // The popup is where the names of the bar would be.
      if self.pop && inside.is_none() || self.panel.is_some() {
        return None;
      }
      let words = self.words(&key, cx).filter(|w| !w.is_empty())?;
      let top = if inside.is_some() {
        at.top()
      } else if key.starts_with("key:") {
        // Below it: above is the picture, which nothing of ours covers.
        at.bottom() + px(GAP * 2.0 + TIP)
      } else {
        p.main.top() - px(GAP)
      };
      Some((key, words, f32::from(at.center().x), f32::from(top) - GAP))
    });
    let on_one = found.is_some();
    if let Some((key, words, x, y)) = found {
      let mut hasher = DefaultHasher::new();
      key.hash(&mut hasher);
      let id = hasher.finish();
      let wide = wide(&words, NAME, window);
      self.tip.words.retain(|(i, ..)| *i != id);
      self.tip.words.push((id, words.into(), wide));
      self.tip.about = Some((key, x, y));
    }
    let wait = match (on_one, quiet) {
      (true, _) => REST,
      (_, true) => 0.0,
      _ => STAYS,
    };
    let there = self
      .m
      .delayed_from("tip", 0.0, on(on_one), SpringCfg::SNAPPY, wait)
      .clamp(0.0, 1.0);
    if there < 0.01 {
      for key in ["tip.x", "tip.y", "tip.w"] {
        self.m.forget(key);
      }
      if !on_one {
        self.tip.words.clear();
        self.tip.about = None;
      }
      self.tip.times += 1;
      return None;
    }
    let (_, x, y) = self.tip.about.clone()?;
    let (id, _, text) = self.tip.words.last()?.clone();
    let scale = self.monitor.scale;
    let screen = f32::from(self.monitor.logical().size.width);
    let w = text + TIP_PAD * 2.0;
    let most = (screen - w - MARGIN).max(MARGIN);
    let x = whole((x - w / 2.0).clamp(MARGIN, most), scale);
    let cfg = SpringCfg::DEFAULT;
    let w = self.m.px("tip.w", w, cfg);
    let x = self.m.px("tip.x", x, cfg);
    let y = self.m.px("tip.y", whole(y - TIP, scale), cfg);
    let at = Bounds::new(point(px(x), px(y)), size(px(w), px(TIP)));
    let body = Body {
      fill: t.raised,
      radius: 7.0,
      shadow: vec![look::shadow(t.shadow, 0.25)],
      hairline: t.edge,
    };
    let words = self.said(id, x.fract(), w);
    // What doesn't fit yet is cut off at the edge.
    let clip = div()
      .absolute()
      .left(px(x.floor()))
      .top(px(y.floor()))
      .w(px(w.ceil()))
      .h(px(TIP))
      .overflow_hidden()
      .children(words);
    let el = div()
      .absolute()
      .inset_0()
      .child(paint(move |_| at, body).absolute().inset_0())
      .child(clip);
    let el = layer(el).opacity(there).offset(0.0, (1.0 - there) * 4.0);
    Some((el.into_any_element(), at.dilate(px(10.))))
  }

  /// What moved the icons while the bar was tucked away is over: it is
  /// not played when it comes out.
  fn calm_icons(&mut self) {
    let apps: Vec<String> = self.shown.iter().map(|s| s.entry.app.clone()).collect();
    for app in apps {
      let key = Key::new(&Held::App(app).key());
      self.m.set(key.join(SWINGS), 0.0);
      self.m.set(key.join(NODS), 0.0);
    }
    self.m.set(Key::new(START).join(NODS), 0.0);
  }

  /// Pushes an app's icon: down, or up. Not while the bar is tucked away,
  /// where nobody would see it, and it would only wait to be played.
  pub(crate) fn push(&mut self, app: &str, down: bool) {
    if self.m.reduced() || !self.out {
      return;
    }
    let key = Key::new(&Held::App(app.into()).key()).join(SWINGS);
    self.m.kick(key, if down { PUSH } else { -PUSH });
  }

  /// An app's window got the focus, or lost it to another.
  pub(crate) fn nod(&mut self, app: &str, forward: bool) {
    if !self.m.reduced() && self.out {
      let key = Key::new(&Held::App(app.into()).key()).join(NODS);
      self.m.kick(key, if forward { FORWARD } else { BACK });
    }
  }

  /// Something was pinned in Start from elsewhere.
  pub(crate) fn start_nods(&mut self, cx: &mut Context<Self>) {
    if !self.m.reduced() {
      self.m.kick(Key::new(START).join(NODS), FORWARD * 1.5);
      cx.notify();
    }
  }

  fn shape(&mut self, (tuck, stretch): (bool, bool), apart: bool) -> Shape {
    Shape {
      apart: self.m.spring("apart", on(apart), SpringCfg::MORPH),
      stretched: self.m.spring("stretched", on(stretch), SETTLE),
      tucked: self.m.spring("tucked", on(tuck), SpringCfg::DEFAULT),
    }
  }

  /// Icons that were drawn last time and are gone fade where they were.
  fn fade_ghosts(&mut self, before: Vec<Ghost>, over: &mut Vec<AnyElement>, window: &mut Window) {
    let scale = self.monitor.scale;
    for mut ghost in before {
      let drawn = self.ghosts.iter().any(|g| g.id == ghost.id);
      // In a popup that closed, it is only out of sight.
      if drawn || ghost.there && !self.pop && ghost.at.y < self.spots.top {
        continue;
      }
      let key = Key::new("ghost").number(ghost.id);
      ghost.there = false;
      let there = self.m.spring_from(key, 1.0, 0.0, SpringCfg::DEFAULT);
      if there < 0.02 {
        self.m.forget(key);
        let _ = window.drop_image(ghost.picture);
        continue;
      }
      let picture = img(ghost.picture.clone()).size(px(ghost.side));
      let el = layer(picture)
        .scale(0.6 + 0.4 * there)
        .opacity(there.clamp(0.0, 1.0));
      over.push(placed(ghost.at.x, ghost.at.y, scale, el));
      self.ghosts.push(ghost);
    }
  }
}

fn battery(now: Battery) -> String {
  format!("{}%{}", now.percent, if now.plugged { " +" } else { "" })
}

impl Render for View {
  #[expect(clippy::too_many_lines, reason = "one view, built in order")]
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    self.tend_files(window, cx);
    let ghosts = std::mem::take(&mut self.ghosts);
    let t = Theme::of(window.appearance());
    let viewport = window.viewport_size();
    let screen = (f32::from(viewport.width), f32::from(viewport.height));
    let scale = self.monitor.scale;

    // How wide it is: what is on it, each on its way in or out.
    let ends = self.parts(window, cx);
    let mut parts_wide = [0.0; PARTS.len()];
    for ((now, key), end) in parts_wide.iter_mut().zip(PARTS).zip(ends) {
      let key = Key::new(key).join(".wide");
      *now = self.m.px(key, end, SpringCfg::DEFAULT).max(0.0);
    }
    let (status, status_end) = (parts_wide.iter().sum::<f32>(), ends.iter().sum::<f32>());
    let widgets_wide = self.widgets_wide(cx);
    let widgets: f32 = widgets_wide.iter().map(|(now, _)| now).sum();
    let widgets_end: f32 = widgets_wide.iter().map(|(_, end)| end).sum();
    let count = self.shown.iter().filter(|s| !s.gone).count();
    let mut widths = Vec::with_capacity(self.shown.len());
    for s in &self.shown {
      let key = Key::new("wide:").join(&s.entry.app);
      let to = if s.gone { 0.0 } else { STEP };
      let wide = self.m.spring_from(key, 0.0, to, SpringCfg::DEFAULT);
      widths.push(wide.max(0.0));
    }
    let mut end = Wide {
      apps: 0.0,
      status: status_end,
      widgets: widgets_end,
    };
    // Too many scroll, beside Start.
    let most = view(screen.0, end, count);
    let all = count as f32 * STEP;
    self.spots.far = (all - most).max(0.0);
    if self.grab.as_ref().is_none_or(|g| !g.moved)
      && let Some(app) = self.reveal.take()
    {
      let mut there = self.shown.iter().filter(|s| !s.gone);
      if let Some(at) = there.position(|s| s.entry.app == app) {
        self.scroll = reveal(self.scroll, at, most);
      }
    }
    self.scroll = self.scroll.clamp(0.0, self.spots.far);
    let scroll = self.m.px("scroll", self.scroll, SpringCfg::DEFAULT);
    end.apps = STEP + all.min(most);
    let most = self.m.px("apps.room", most, SpringCfg::DEFAULT);
    let all = widths.iter().sum::<f32>();
    let seen = all.min(most);
    let wide = Wide {
      apps: STEP + seen,
      status,
      widgets,
    };

    let state = self.state.read(cx);
    let apart = state.apart;
    let stretch =
      state.when_on(&self.monitor) == When::Stretch && maximized(&state.seen, self.monitor.index);
    // Where it is when it is out and at rest.
    let out = Shape {
      apart: on(apart),
      stretched: on(stretch),
      tucked: 0.0,
    };
    let rest = plan(screen, end, out);
    self.rest = vec![rest.main, rest.tray];
    if widgets_end > 0.0 {
      self.rest.push(rest.widget);
    }
    let (tuck, away) = self.steps_aside(cx);
    if !tuck && !self.out {
      self.calm_icons();
    }
    self.out = !tuck;
    let shape = self.shape((tuck || away, stretch), apart);
    // It comes to rest on whole pixels: the little it is off goes along.
    let mut off: [f32; EDGES] = rest.off(scale);
    for (i, off) in off.iter_mut().enumerate() {
      let key = Key::new("off").number(i as u64);
      *off = self.m.px(key, *off, SpringCfg::DEFAULT);
    }
    let p = plan(screen, wide, shape).moved(off);
    let gone = self.m.spring("away", on(away), SpringCfg::DEFAULT);
    let gone = gone.clamp(0.0, 1.0);

    let tucked = shape.tucked.clamp(0.0, 1.0);
    let mica = self.mica(&t, cx);
    let piece = |at: Bounds<Pixels>| Piece {
      at,
      radius: p.radius,
      plain: t.raised,
      mica: mica.clone(),
      // A handle has to be seen on any window.
      cover: t.faint.opacity(tucked),
      edge: t.edge,
      shadow: look::shadow(t.shadow, 0.35),
    };
    let solid = |at: Bounds<Pixels>, there: f32| {
      layer(div().absolute().inset_0().child(piece(at).paint()))
        .opacity(there)
        .into_any_element()
    };
    let mut parts: Vec<AnyElement> = Vec::new();
    // First the tray's: the other flows over it, and then it isn't needed.
    if p.own > 0.0 {
      parts.push(solid(p.tray, p.own * (1.0 - gone)));
    }
    if p.beside > 0.0 {
      parts.push(solid(p.widget, p.beside * (1.0 - gone)));
    }
    if gone < 1.0 {
      parts.push(solid(p.main, 1.0 - gone));
    }
    let line = p.line * p.there;
    if line > 0.01 {
      let at = Bounds::new(
        point(px(p.status - PAD - 5.0), px(p.top + 14.0)),
        size(px(1.), px(HEIGHT - 28.0)),
      );
      let fill = Body {
        fill: t.edge.opacity(line),
        ..Body::default()
      };
      parts.push(
        paint(move |_| at, fill)
          .absolute()
          .inset_0()
          .into_any_element(),
      );
    }
    let mut over = Vec::new();
    let from = p.apps + STEP;
    self.spots.apps = from - scroll;
    self.spots.view = (from, from + seen);
    self.spots.top = f32::from(p.main.top());
    if p.there > 0.01 {
      let top = p.top;
      let glow = self.lit(START, &t, cx);
      let start = self.start_icon(&t, cx);
      let start = self.button(START, (STEP, BUTTON), glow, start, cx);
      let start = start
        .on_click(cx.listener(|v, _, window, cx| v.toggle_start(window, cx)))
        .on_mouse_up(
          MouseButton::Right,
          cx.listener(|v, _, _, cx| v.open_winoxide(cx)),
        );
      let mut contents = vec![placed(p.apps - (STEP - BUTTON) / 2.0, top, scale, start)];
      let from = p.apps + STEP - (STEP - BUTTON) / 2.0;
      let many = all > seen + 0.5 || scroll.abs() > 0.5;
      let view = Seen {
        from,
        to: from + seen,
        clip: if many { whole(from, scale) } else { 0.0 },
      };
      if self.spots.far > 0.0 {
        contents.push(Self::scrolls(&view, top, cx));
      }
      let mut apps = Vec::new();
      let mut x = from - scroll;
      for (i, (shown, wide)) in self.shown.clone().iter().zip(&widths).enumerate() {
        let held = self.grab.as_ref().is_some_and(|g| {
          let held = matches!(&g.held, Held::App(app) if *app == shown.entry.app);
          g.moved && held
        });
        if held || view.part(x, *wide) > 0.0 {
          let (el, away) = self.app(shown, i, (x, top, *wide), &view, &t, cx);
          if away { &mut over } else { &mut apps }.push(el);
        }
        x += wide;
      }
      if many {
        let clip = div()
          .absolute()
          .left(px(view.clip))
          .top_0()
          .w(px(seen))
          .h_full()
          .overflow_hidden()
          .children(apps);
        contents.push(clip.into_any_element());
      } else {
        contents.append(&mut apps);
      }
      if widgets > 0.5 {
        let clip = div()
          .absolute()
          .left(px(MARGIN + PAD))
          .top(px(whole(top + PAD, scale)))
          .w(px(widgets))
          .h(px(BUTTON))
          .overflow_hidden()
          .children(self.widgets(&widgets_wide, &t, cx));
        contents.push(clip.into_any_element());
      }
      contents.extend(self.status((p.status, top), &parts_wide, &t, cx, &mut over));
      parts.push(
        layer(div().absolute().inset_0().children(contents))
          .opacity(p.there)
          .offset(0.0, p.sunk)
          .into_any_element(),
      );
    }
    // Those that have folded away are gone.
    let mut widths = widths.into_iter();
    self
      .shown
      .retain(|s| widths.next().is_some_and(|w| !s.gone || w > 0.5));

    let mut visible = Vec::new();
    if gone < 0.5 {
      let grown = |b: Bounds<Pixels>| b.dilate(px(ROOM * p.there));
      let state = self.state.read(cx);
      let screens: Vec<Bounds<f32>> = state.bars.iter().map(|(m, ..)| m.rect).collect();
      // A handle is called from a little above it.
      let called = |b: Bounds<Pixels>| {
        let mut b = grown(b);
        let at = self.physical(b);
        let across = (at.left(), at.right());
        let below = goes_on(self.monitor.rect, across, screens.iter().copied());
        let reach = px(if below { REACH_BELOW } else { REACH }).max(b.size.height);
        b.origin.y = b.bottom() - reach;
        b.size.height = reach;
        b
      };
      visible.push(called(p.main));
      for (piece, own) in [(p.tray, p.own), (p.widget, p.beside)] {
        if own > 0.01 {
          visible.push(called(piece));
        }
      }
    }
    self.now.clone_from(&visible);
    self.elsewhere = (self.pop || self.panel.is_some() || self.peeks.held().is_some())
      .then(|| self.elsewhere.take())
      .map(|e| e.unwrap_or_else(|| Elsewhere::listen(window, cx, Self::turned_away)));
    if let Some((popup, at)) = self.popup(&p, &t, cx, &mut over) {
      parts.push(popup);
      visible.push(at.dilate(px(16.)));
    }
    for (panel, at) in self.panels(&p, &t, cx) {
      parts.push(panel);
      visible.push(at.dilate(px(16.)));
    }
    if p.there > 0.5 {
      if let Some((preview, at)) = self.previews(&p, &t, window, cx) {
        parts.push(preview);
        visible.push(at.dilate(px(16.)));
      }
    } else {
      self.peeks.clear();
    }
    self.fade_ghosts(ghosts, &mut over, window);
    parts.append(&mut over);
    if let Some(g) = self.grab.as_ref().filter(|g| g.moved) {
      // The region cuts off what is drawn outside it, too.
      let at = self.tracks.at(&g.key).unwrap_or_default().map(px);
      visible.push(Bounds::centered_at(at, size(px(STEP), px(HEIGHT))).dilate(px(8.)));
    }
    if let Some((tip, at)) = self.named(&p, &t, window, cx).filter(|_| p.there > 0.5) {
      parts.push(tip);
      visible.push(at);
    }
    let menus = look::menus(self, &t, window, cx);
    let around = px(24.);
    visible.extend(self.menus.visible().iter().map(|b| b.dilate(around)));
    if visible.is_empty() {
      // Nothing would mean everything.
      visible.push(Bounds::new(point(px(-9.), px(-9.)), size(px(1.), px(1.))));
    }
    self.region.set(&visible, px(0.), window, cx);
    self.tracks.end_frame();
    let root = div()
      .id("bar")
      .relative()
      .size_full()
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(SMALL))
      .on_mouse_move(cx.listener(|v, _, _, cx| v.called(cx)))
      .on_drag_move(cx.listener(Self::files_over))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(|v, e: &MouseDownEvent, window, cx| v.bar_menu(e.position, window, cx)),
      )
      .on_key_down(
        cx.listener(|v, e: &KeyDownEvent, window, cx| v.key(&e.keystroke.key, window, cx)),
      )
      .child(lithe::press_guard(cx))
      .child(self.drag_input(cx))
      .child(lithe::any_press(cx, |v: &mut Self, e, cx| {
        v.pressed(e.position, cx);
      }))
      .child(div().size_0().track_focus(&self.focus))
      .children(parts)
      .children(menus);
    self.m.end_frame(window);
    root
  }
}

impl View {
  /// A press anywhere closes what it isn't on.
  fn pressed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    self.again = false;
    let on_menu = self.menus.contains(at);
    if !on_menu && self.menus.shut() {
      let on = self.ptr.hovered.as_ref().map(AsRef::<str>::as_ref);
      self.again = on.is_some() && on == self.asked.as_deref();
      cx.notify();
    }
    self.peeks.pressed(at, self.ptr.hovered.as_ref());
    if !on_menu {
      self.pressed_beside_folder(at, cx);
    }
    let on_panel = self.spots.panel.is_some_and(|p| p.contains(&at));
    // Its arrow closes it itself, and an icon on the bar may be dragged in.
    let hovered = self.ptr.hovered.as_ref();
    let on_tray = hovered.is_some_and(|k| k.starts_with("tray"));
    if self.pop && !on_panel && !on_tray {
      self.pop = false;
      cx.notify();
    }
    let on_panel = self.panel_at.is_some_and(|p| p.contains(&at));
    // The buttons see to it themselves.
    if !on_panel && !on_menu && hovered.is_none_or(|k| !BUTTONS.contains(&k.as_ref())) {
      self.set_panel(None, cx);
    }
  }
}
