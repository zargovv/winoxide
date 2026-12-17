//! Apps and tray icons are dragged into place, and icons between the bar and
//! the popup.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{Bounds, Context, IntoElement, Pixels, Point, point, px};
use lithe::gesture::rubber_band;
use lithe::{Key, SpringCfg, VelocityTracker};

use crate::bar::View;
use crate::plan::{HEIGHT, STEP};

/// How far the pointer goes before a press is a drag.
pub const SLACK: f32 = 4.0;
/// How far an app can be pulled off the bar.
const OFF: f32 = 10.0;
/// How far anything can be pulled away from where it can be put.
const AWAY: f32 = 22.0;
/// So close to the end of the apps, what is dragged scrolls them, and how far
/// each time.
const END: f32 = 26.0;
const ROLL: f32 = 7.0;
const EACH: Duration = Duration::from_millis(16);
/// How much of the pointer's speed is left when something is let go of.
const KEEPS: f32 = 0.35;
/// A popup that opened for a drag stays so long after it.
const AFTER: Duration = Duration::from_millis(900);
/// Around the popup, where an icon still goes into it.
const NEAR: f32 = 10.0;
/// A tray icon's place on the bar and in the popup, and the popup's edge.
pub const ICON_STEP: f32 = 30.0;
pub const CELL: f32 = 40.0;
pub const INSET: f32 = 8.0;

/// What is held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
  App(String),
  /// By what it is remembered by.
  Icon(String),
}

impl Held {
  /// What its button goes by.
  pub fn key(&self) -> String {
    match self {
      Self::App(app) => format!("app:{app}"),
      Self::Icon(key) => format!("tray:{key}"),
    }
  }
}

pub struct Grab {
  pub held: Held,
  pub key: String,
  /// Where the pointer took it, and is now.
  pub from: Point<Pixels>,
  at: Point<Pixels>,
  /// From its middle to the pointer.
  hold: Point<f32>,
  pub moved: bool,
  /// The popup opened for it.
  opened: bool,
  speed: VelocityTracker,
}

/// Where things can be put, as the bar was last drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spots {
  /// The first app, wherever it is scrolled to.
  pub apps: f32,
  /// From where to where they are seen, and how far they scroll.
  pub view: (f32, f32),
  pub far: f32,
  pub icons: f32,
  /// How many tray icons are on the bar.
  pub many: usize,
  pub top: f32,
  pub panel: Option<Bounds<Pixels>>,
  pub columns: usize,
}

/// Where each thing is, so that it goes on from there when its place changes.
#[derive(Default)]
pub struct Track(HashMap<String, Place>);

struct Place {
  slot: usize,
  /// Its middle: a tray icon's button is another on the bar than in the
  /// popup, and only the middle is the icon's in both.
  at: Point<f32>,
  drawn: bool,
}

impl Track {
  pub fn at(&self, key: &str) -> Option<Point<f32>> {
    self.0.get(key).map(|p| p.at)
  }

  /// Forgets what wasn't drawn this time.
  pub fn end_frame(&mut self) {
    self.0.retain(|_, p| std::mem::take(&mut p.drawn));
  }
}

/// Follows the pointer between two places, and resists beyond them: whatever is
/// carried stays near where it can be put.
pub fn pulled(to: f32, (least, most): (f32, f32), away: f32) -> f32 {
  let inside = to.max(least).min(most.max(least));
  inside + rubber_band(to - inside, away)
}

fn springs(key: &str) -> [Key; 2] {
  let key = Key::new(key);
  [key.join(".dx"), key.join(".dy")]
}

impl View {
  /// How far something is from its place. `slot` says which that is, and
  /// `base` where its middle is right now.
  pub(crate) fn off(&mut self, key: &str, slot: usize, base: Point<f32>) -> Point<f32> {
    let keys = springs(key);
    let held = self.grab.as_ref().filter(|g| g.moved && g.key == key);
    let off = if let Some(g) = held {
      let middle = g.at.map(f32::from) - g.hold;
      let off = match g.held {
        Held::App(_) => {
          let (from, to) = self.spots.view;
          let half = STEP / 2.0;
          let x = pulled(middle.x, (from + half, to - half), AWAY);
          [x - base.x, rubber_band(f32::from(g.at.y - g.from.y), OFF)]
        }
        Held::Icon(_) => {
          let (across, down) = self.homes();
          [
            pulled(middle.x, across, AWAY) - base.x,
            pulled(middle.y, down, AWAY) - base.y,
          ]
        }
      };
      for (key, off) in keys.into_iter().zip(off) {
        self.m.set(key, off);
      }
      off
    } else {
      if let Some(last) = self.tracks.0.get(key).filter(|p| p.slot != slot) {
        let from = last.at - base;
        for (key, from) in keys.into_iter().zip([from.x, from.y]) {
          let speed = self.m.velocity(key).unwrap_or(0.0);
          self.m.set(key, from);
          self.m.release(key, speed);
        }
      }
      keys.map(|key| self.m.px(key, 0.0, SpringCfg::DEFAULT))
    };
    let off = point(off[0], off[1]);
    let place = Place {
      slot,
      at: base + off,
      drawn: true,
    };
    self.tracks.0.insert(key.into(), place);
    off
  }

  /// Where a tray icon's middle can be put: along the bar's icons, and in the
  /// popup above them as far as that has opened.
  fn homes(&self) -> ((f32, f32), (f32, f32)) {
    let s = self.spots;
    let half = ICON_STEP / 2.0;
    let mut across = (s.icons - half, s.icons + s.many as f32 * ICON_STEP + half);
    let level = s.top + HEIGHT / 2.0;
    let mut down = (level, level);
    if let Some(p) = s.panel {
      let there = self.m.value("pop").unwrap_or(0.0).clamp(0.0, 1.0);
      let half = CELL / 2.0 + INSET;
      let to = |from: f32, to: f32| from + (to - from) * there;
      across.0 = to(across.0, across.0.min(f32::from(p.left()) + half));
      across.1 = to(across.1, across.1.max(f32::from(p.right()) - half));
      down.0 = to(down.0, f32::from(p.top()) + half);
    }
    (across, down)
  }

  /// How much something is lifted, from 0 to 1.
  pub(crate) fn lift(&mut self, key: &str) -> f32 {
    let held = self.grab.as_ref().is_some_and(|g| g.moved && g.key == key);
    let key = Key::new(key).join(".lift");
    self
      .m
      .spring(key, f32::from(u8::from(held)), SpringCfg::DEFAULT)
      .clamp(0.0, 1.2)
  }

  /// This tray icon is being carried.
  pub(crate) fn carries(&self, icon: &str) -> bool {
    let held = self.grab.as_ref().filter(|g| g.moved);
    held.is_some_and(|g| matches!(&g.held, Held::Icon(key) if key == icon))
  }

  /// A press: perhaps the start of a drag.
  pub(crate) fn take_hold(&mut self, held: Held, at: Point<Pixels>) {
    self.landed = false;
    let key = held.key();
    self.grab = self.tracks.at(&key).map(|middle| Grab {
      held,
      key,
      from: at,
      at,
      hold: at.map(f32::from) - middle,
      moved: false,
      opened: false,
      speed: VelocityTracker::default(),
    });
  }

  /// Hears the pointer while something is held, wherever it goes.
  pub(crate) fn drag_input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
    lithe::captured(
      cx,
      self.grab.is_some() || self.pins.is_carried() || self.files_held(),
      |v, e, cx| {
        if e.dragging() {
          v.pull(e.position, cx);
          v.pull_pin(e.position, cx);
        } else {
          v.let_go(cx);
          v.drop_pin(cx);
        }
      },
      |v, _, cx| {
        v.let_go(cx);
        v.drop_pin(cx);
        v.drop_files(cx);
      },
    )
  }

  pub(crate) fn pull(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(g) = &mut self.grab else { return };
    g.at = at;
    g.speed.push(at);
    let way = (at - g.from).map(f32::from);
    if !g.moved {
      if way.x.hypot(way.y) <= SLACK {
        return;
      }
      g.moved = true;
      // It is carried now, not pressed.
      self.ptr.pressed = None;
      if matches!(g.held, Held::Icon(_)) && !self.pop {
        g.opened = true;
        self.pop = true;
      }
    }
    cx.notify();
    let middle = at.map(f32::from) - g.hold;
    match g.held.clone() {
      Held::App(app) => {
        self.put_app(&app, middle.x, cx);
        self.roll(cx);
      }
      Held::Icon(key) => self.put_icon(&key, at, cx),
    }
  }

  /// Which way the apps scroll under what is dragged to an end of them.
  fn at_end(&self) -> f32 {
    let held = self.grab.as_ref().filter(|g| g.moved);
    let Some(g) = held.filter(|g| matches!(g.held, Held::App(_))) else {
      return 0.0;
    };
    let (x, (from, to)) = (f32::from(g.at.x), self.spots.view);
    if x < from + END && self.scroll > 0.0 {
      -ROLL
    } else if x > to - END && self.scroll < self.spots.far {
      ROLL
    } else {
      0.0
    }
  }

  /// Scrolls them for as long as it is held there.
  fn roll(&mut self, cx: &Context<Self>) {
    if self.rolls || self.at_end() == 0.0 {
      return;
    }
    self.rolls = true;
    self.rolling = cx.spawn(async move |this, cx| {
      loop {
        cx.background_executor().timer(EACH).await;
        let on = this.update(cx, |v, cx| {
          let by = v.at_end();
          v.rolls = by != 0.0;
          if v.rolls {
            v.scroll = (v.scroll + by).clamp(0.0, v.spots.far);
            let held = v.grab.as_ref().map(|g| (g.held.clone(), g.at, g.hold));
            if let Some((Held::App(app), at, hold)) = held {
              v.put_app(&app, f32::from(at.x) - hold.x, cx);
            }
            cx.notify();
          }
          v.rolls
        });
        if !on.unwrap_or(false) {
          return;
        }
      }
    });
  }

  /// The others make room for it.
  fn put_app(&self, app: &str, x: f32, cx: &mut Context<Self>) {
    let here = self.shown.iter().filter(|s| !s.gone).map(|s| &s.entry);
    let here: Vec<_> = here.collect();
    let Some(from) = here.iter().position(|e| e.app == app) else {
      return;
    };
    let pins = here.iter().filter(|e| e.pinned).count();
    // Pins stay with the pins.
    let (first, last) = if here[from].pinned {
      (0, pins - 1)
    } else {
      (pins, here.len() - 1)
    };
    let to = ((x - self.spots.apps) / STEP).floor();
    let to = (to.max(0.0) as usize).clamp(first, last);
    if to == from {
      return;
    }
    let next = if to > from { to + 1 } else { to };
    let before = here.get(next).filter(|_| next <= last);
    let before = before.map(|e| e.app.clone());
    let app = app.to_string();
    self
      .state
      .update(cx, |s, cx| s.arrange(&app, before.as_deref(), cx));
  }

  fn put_icon(&self, key: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
    let spots = self.spots;
    let (mut bar, mut popup) = self.state.read(cx).icons();
    bar.retain(|n| n.key != key);
    popup.retain(|n| n.key != key);
    let over = spots.panel.filter(|p| p.dilate(px(NEAR)).contains(&at));
    let (on_bar, to) = if let Some(panel) = over {
      let from = (at - panel.origin).map(|v| (f32::from(v) - INSET) / CELL);
      let (x, y) = (from.x.max(0.0) as usize, from.y.max(0.0) as usize);
      let columns = spots.columns.max(1);
      (false, y * columns + x.min(columns - 1))
    } else if f32::from(at.y) > spots.top {
      let x = (f32::from(at.x) - spots.icons) / ICON_STEP;
      (true, x.max(0.0) as usize)
    } else {
      return;
    };
    let before = if on_bar { &bar } else { &popup };
    let before = before.get(to).map(|n| n.key.clone());
    let key = key.to_string();
    self
      .state
      .update(cx, |s, cx| s.place(&key, on_bar, before.as_deref(), cx));
  }

  /// Let go of: it goes on to its place from where it is.
  pub(crate) fn let_go(&mut self, cx: &mut Context<Self>) {
    let Some(g) = self.grab.take() else { return };
    cx.notify();
    if !g.moved {
      return;
    }
    self.landed = true;
    let (x, y) = g.speed.velocity();
    // Held back by the edge, it wasn't as fast as the pointer.
    let middle = g.at.map(f32::from) - g.hold;
    let at = self.tracks.at(&g.key).unwrap_or(middle);
    let free = |a: f32, b: f32| if (a - b).abs() > 1.0 { 0.0 } else { 1.0 };
    let (x, y) = (x * free(middle.x, at.x), y * free(middle.y, at.y));
    for (key, speed) in springs(&g.key).into_iter().zip([x, y]) {
      self.m.release(key, speed * KEEPS);
    }
    self.state.update(cx, |s, cx| match g.held {
      Held::App(_) => s.keep_pins(cx),
      Held::Icon(_) => s.keep_places(cx),
    });
    if g.opened {
      self.shutting = cx.spawn(async move |this, cx| {
        cx.background_executor().timer(AFTER).await;
        this
          .update(cx, |v, cx| {
            v.pop = v.grab.is_some();
            cx.notify();
          })
          .ok();
      });
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_carried_stays_near_its_places() {
    let at = |to| pulled(to, (100.0, 200.0), AWAY);
    assert!((at(150.0) - 150.0).abs() < 0.01, "with the pointer");
    assert!(at(210.0) > 200.0 && at(210.0) < 210.0, "it resists");
    assert!(at(5000.0) <= 200.0 + AWAY, "and goes no further");
    assert!(at(-5000.0) >= 100.0 - AWAY);
    // No room at all: it has one place.
    assert!((pulled(90.0, (90.0, 80.0), AWAY) - 90.0).abs() < 0.01);
  }
}
