//! The sidebar: what is pinned, in the order it is dragged into, and the
//! disks.

use std::path::{Path, PathBuf};

use files_core::pins::{self, Edit};
use files_core::{Place, format};
use gpui::{
  AnyElement, AppContext as _, BoxShadow, ClickEvent, Context, Div, InteractiveElement as _,
  IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, point, prelude::FluentBuilder as _, px,
};
use lithe::gesture::rubber_band;
use lithe::widgets::icon;
use lithe::{
  Key, SpringCfg, VelocityTracker, hp, interactive, layer, mix, press_scale, scroll_area,
};

use crate::app::Explorer;
use crate::chrome::SIDEBAR;
use crate::drag::title;
use crate::menu::MenuOf;

const PLACE: f32 = 34.0;
const DRIVE: f32 = 52.0;
const GAP: f32 = 2.0;
const TOP: f32 = 4.0;
/// From one pin to the next.
const STEP: f32 = PLACE + GAP;
/// How far the pointer goes before a press is a drag.
const SLACK: f32 = 4.0;
/// How far a pin can be pulled past the last place. Past the first there is
/// only [`TOP`] before it would be cut off.
const BEYOND: f32 = 14.0;
/// And to the sides.
const ASIDE: f32 = 7.0;

/// What a line of the sidebar is for.
#[derive(Clone, Copy)]
enum Line {
  Pin,
  /// With its size and what is free of it, once known.
  Drive(Option<(u64, u64)>),
}

/// What is going on with the pins.
#[derive(Default)]
pub struct Pins {
  grab: Option<Grab>,
  /// The one last let go of: the click that ends a drag isn't one.
  landed: Option<PathBuf>,
  /// Changes to be written, while others are.
  unwritten: Option<Vec<Edit>>,
}

/// A pin that is held.
struct Grab {
  path: PathBuf,
  /// Where the pointer took it, and is now.
  from: Point<Pixels>,
  at: Point<Pixels>,
  /// Where the line was then, and how far the list was scrolled.
  top: f32,
  scrolled: Pixels,
  moved: bool,
  /// The order, to go back to.
  before: Vec<Place>,
  speed: VelocityTracker,
}

/// The place in a list of `n` that a line at `y` belongs to.
fn slot(y: f32, n: usize) -> usize {
  (((y - TOP) / STEP).round().max(0.0) as usize).min(n.saturating_sub(1))
}

/// How far `y` goes beyond `low..=high` when pulled there.
fn held_in(y: f32, low: f32, high: f32) -> f32 {
  let within = y.clamp(low, high);
  let room = if y < within { TOP } else { BEYOND };
  within + rubber_band(y - within, room)
}

impl Explorer {
  /// What is pinned, then the disks. A place keeps its line while others
  /// come, go or move: they glide, it fades.
  pub fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let mut content = div().relative();
    let mut y = TOP;
    let dragged = self.follow_pointer();
    let mut lifted = Vec::new();
    for place in self.places.clone() {
      // Pinned again while it was on its way out.
      self.leaving.retain(|l| l.path != place.path);
      let key = side_key(&place.path);
      let held = dragged.as_ref().filter(|(path, _)| *path == place.path);
      let el = self.pin(&place, cx);
      let (el, lift) = self.lift(key, held.is_some(), el);
      let at = held.map_or(y, |(_, at)| *at);
      let line = self.settle(key, at, PLACE, true, el);
      // Over the others until it has landed.
      if lift > 0.01 {
        lifted.push(line);
      } else {
        content = content.child(line);
      }
      y += STEP;
    }
    for place in std::mem::take(&mut self.leaving) {
      let key = side_key(&place.path);
      let at = self.m.value(key).unwrap_or(0.0);
      let el = self.pin(&place, cx);
      content = content.child(self.settle(key, at, PLACE, false, el));
      if self.m.value(key.join(":in")).is_some_and(|v| v > 0.01) {
        self.leaving.push(place);
      } else {
        self.m.forget(key);
        self.m.forget(key.join(":in"));
      }
    }
    if self.places.is_empty() {
      content = content.child(
        div()
          .absolute()
          .top(px(y + 4.0))
          .left(px(12.))
          .right(px(12.))
          .text_size(px(12.))
          .text_color(t.faint)
          .child("Right-click a folder to pin it here"),
      );
      y += 40.0;
    }
    let rule = self.m.px("side-rule", y, SpringCfg::DEFAULT);
    content = content.child(
      layer(
        div()
          .absolute()
          .top(px(rule.floor() + 7.0))
          .left(px(10.))
          .right(px(10.))
          .h(px(1.))
          .bg(t.line),
      )
      .offset(0.0, rule - rule.floor()),
    );
    y += 16.0;
    for d in self.drives.clone() {
      let letter = title(&d.root);
      let glyph = if d.network { "network" } else { "disk" };
      let name = format!("{} ({letter})", d.label);
      let tall = if d.space.is_some() { DRIVE } else { PLACE };
      let el = self.place(glyph, name, &d.root, Line::Drive(d.space), cx);
      // Not the line it has if it is pinned as well.
      let key = side_key(&d.root).join(":disk");
      content = content.child(self.settle(key, y, tall, true, el));
      y += tall + GAP;
    }
    let content = content.children(lifted).h(px(y + 14.0)).mx(px(8.));
    let (handle, bars, style) = (self.side.clone(), self.bars.clone(), t.bars());
    let content = scroll_area(self, "side", &handle, &bars, &style, cx, content);
    div()
      .id("sidebar")
      .flex_none()
      .w(px(SIDEBAR))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(|this, e: &MouseDownEvent, _, cx| {
          this.open_menu(MenuOf::Side, e.position, cx);
        }),
      )
      .child(content)
  }

  fn pin(&mut self, place: &Place, cx: &Context<Self>) -> AnyElement {
    let glyph = match place.name.as_str() {
      "Home" => "home",
      "Desktop" => "desktop",
      "Downloads" => "downloads",
      "Documents" => "documents",
      "Pictures" => "pictures",
      "Music" => "music",
      "Videos" => "videos",
      _ => "folder",
    };
    self.place(glyph, place.name.clone(), &place.path, Line::Pin, cx)
  }

  /// Puts a line of the sidebar at `y`, gliding there if it was elsewhere.
  fn settle(&mut self, key: Key, y: f32, tall: f32, stays: bool, el: AnyElement) -> AnyElement {
    let at = self.m.px(key, y, SpringCfg::DEFAULT);
    let shown = self.m.spring_from(
      key.join(":in"),
      0.0,
      f32::from(u8::from(stays)),
      SpringCfg::SNAPPY,
    );
    let line = div()
      .absolute()
      .top(px(at.round()))
      .left_0()
      .right_0()
      .h(px(tall))
      .child(
        layer(el)
          .offset((shown - 1.0) * 10.0, at - at.round())
          .opacity(shown.clamp(0.0, 1.0)),
      );
    line.into_any_element()
  }

  /// The name of a line, and of a disk how full it is.
  fn label(&self, name: String, space: Option<(u64, u64)>) -> Div {
    let t = self.theme;
    let full = space
      .filter(|(total, _)| *total > 0)
      .map(|(total, free)| 1.0 - free as f32 / total as f32);
    let free = space.map(|(_, free)| format!("{} free", format::size(free)));
    div()
      .flex_1()
      .min_w_0()
      .child(div().truncate().child(name))
      .when_some(free, |d, free| {
        d.child(div().text_size(px(11.)).text_color(t.faint).child(free))
      })
      .when_some(full, |d, full| {
        // The scale of one blue the Task Manager uses for load.
        d.child(
          div().mt(px(3.)).h(px(3.)).rounded_full().bg(t.field).child(
            div()
              .h_full()
              .w(gpui::relative(full.clamp(0.0, 1.0)))
              .rounded_full()
              .bg(t.heat.opacity(0.35 + 0.65 * full.clamp(0.0, 1.0))),
          ),
        )
      })
  }

  fn place(
    &mut self,
    glyph: &'static str,
    name: String,
    path: &Path,
    line: Line,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let (kind, space) = match line {
      Line::Pin => ("place", None),
      Line::Drive(space) => ("disk", space),
    };
    let key = format!("{kind}:{}", path.display());
    let (hover, press) = hp(self, &key);
    let here = self.m.spring(
      lithe::Key::new("here:").join(&key),
      f32::from(u8::from(path == self.path)),
      SpringCfg::SNAPPY,
    );
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == *path);
    let pill = lithe::distinct(t.page, t.base, t.base, 1.15).fill;
    let ink = mix(t.dim, t.text, here.max(hover));
    let rest = mix(t.hover.opacity(hover), pill, here);
    let [to, middle, menu, held] = [(); 4].map(|()| path.to_path_buf());
    let label = self.label(name, space);
    Self::takes(
      interactive(
        &key,
        div()
          .id(SharedString::from(key.clone()))
          .relative()
          .flex_none()
          .h(px(if space.is_some() { DRIVE } else { PLACE }))
          .px(px(12.))
          .rounded(px(7.))
          .bg(if aimed { t.selected } else { rest }),
        cx,
      ),
      path,
      None,
      cx,
    )
    .when(matches!(line, Line::Pin), |d| {
      d.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, e: &MouseDownEvent, _, _| this.take_pin(&held, e.position)),
      )
    })
    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
      if this.pins.landed.is_some() {
        // The end of a drag.
      } else if e.modifiers().control {
        this.open_tab(to.clone(), false, cx);
      } else {
        this.go(to.clone(), cx);
      }
    }))
    .on_mouse_down(
      MouseButton::Middle,
      cx.listener(move |this, _, _, cx| this.open_tab(middle.clone(), false, cx)),
    )
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &MouseDownEvent, _, cx| {
        cx.stop_propagation();
        this.open_menu(MenuOf::Place(menu.clone()), e.position, cx);
      }),
    )
    .child(
      div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.5))
        .mt(px(-8.))
        .w(px(3.))
        .h(px(16.))
        .rounded_full()
        .bg(t.accent.opacity(here.clamp(0.0, 1.0))),
    )
    .child(
      layer(
        div()
          .size_full()
          .flex()
          .items_center()
          .gap(px(11.))
          .text_color(ink)
          .child(icon(glyph, 18.0, mix(ink, t.accent, here)).flex_none())
          .child(label),
      )
      .scale(press_scale(press, 0.03)),
    )
    .into_any_element()
  }

  /// A press on a pin: perhaps the start of a drag.
  pub fn take_pin(&mut self, path: &Path, at: Point<Pixels>) {
    self.pins.landed = None;
    self.pins.grab = self.m.value(side_key(path)).map(|top| Grab {
      path: path.into(),
      from: at,
      at,
      top,
      scrolled: self.side.offset().y,
      moved: false,
      before: self.places.clone(),
      speed: VelocityTracker::default(),
    });
  }

  /// Hears the pointer while a pin is held, wherever it goes.
  pub fn grab_input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
    lithe::captured(
      cx,
      self.pins.grab.is_some(),
      |this, e, cx| {
        if e.dragging() {
          this.pull_pin(e.position, cx);
        } else {
          this.let_pin_go(cx);
        }
      },
      |this, _, cx| this.let_pin_go(cx),
    )
  }

  pub fn pull_pin(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(g) = &mut self.pins.grab else { return };
    g.at = at;
    g.speed.push(at);
    let way = at - g.from;
    if !g.moved && f32::from(way.x).hypot(f32::from(way.y)) > SLACK {
      g.moved = true;
      // It is carried now, not pressed.
      self.ptr.pressed = None;
    }
    cx.notify();
  }

  /// Where the pin that is dragged is now. The others make room for it.
  fn follow_pointer(&mut self) -> Option<(PathBuf, f32)> {
    let g = self.pins.grab.as_ref().filter(|g| g.moved)?;
    let scrolled = self.side.offset().y - g.scrolled;
    let y = g.top + f32::from(g.at.y - g.from.y - scrolled);
    let n = self.places.len();
    let last = TOP + n.saturating_sub(1) as f32 * STEP;
    let to = slot(y, n);
    let path = g.path.clone();
    if let Some(from) = self.places.iter().position(|p| p.path == path)
      && from != to
    {
      let place = self.places.remove(from);
      self.places.insert(to, place);
    }
    let y = held_in(y, TOP, last);
    self.m.set(side_key(&path), y);
    Some((path, y))
  }

  /// A pin as it is carried: off the sidebar, over the others.
  fn lift(&mut self, key: Key, held: bool, el: AnyElement) -> (AnyElement, f32) {
    let t = self.theme;
    let cfg = SpringCfg::DEFAULT;
    let up = f32::from(u8::from(held));
    let lift = self.m.spring(key.join(":lift"), up, cfg).clamp(0.0, 1.2);
    let aside = self.pins.grab.as_ref().filter(|_| held);
    let aside = aside.map_or(0.0, |g| rubber_band(f32::from(g.at.x - g.from.x), ASIDE));
    let aside = self.m.px(key.join(":aside"), aside, SpringCfg::SNAPPY);
    if lift < 0.01 {
      return (el, lift);
    }
    let shadow = BoxShadow {
      color: t.shadow.opacity(0.8 * lift),
      offset: point(px(0.), px(4. * lift)),
      blur_radius: px(12. * lift),
      spread_radius: px(0.),
      inset: false,
    };
    let body = div()
      .absolute()
      .inset_0()
      .rounded(px(7.))
      .bg(t.raised.opacity(lift.min(1.0)))
      .shadow(vec![shadow]);
    let el = layer(div().relative().child(body).child(el))
      .offset(aside, 0.0)
      .scale(1.0 + 0.025 * lift)
      .into_any_element();
    (el, lift)
  }

  /// Let go of: it goes on to its place from where it is.
  pub fn let_pin_go(&mut self, cx: &mut Context<Self>) {
    let Some(g) = self.pins.grab.take() else {
      return;
    };
    cx.notify();
    if !g.moved {
      return;
    }
    let (_, speed) = g.speed.velocity();
    let first = self.places.first().is_some_and(|p| p.path == g.path);
    let speed = if first { speed.max(0.0) } else { speed };
    self.m.release(side_key(&g.path), speed * 0.4);
    let order = |places: &[Place]| places.iter().map(|p| p.path.clone()).collect::<Vec<_>>();
    if order(&self.places) != order(&g.before) {
      let at = self.places.iter().position(|p| p.path == g.path);
      let next = at.and_then(|i| self.places.get(i + 1));
      let next = next.map(|p| p.path.clone());
      self.edit_places(Edit::Put(g.path.clone(), next), cx);
    }
    self.pins.landed = Some(g.path);
  }

  /// Puts a pin that is held back where it was. Whether there was one.
  pub fn undo_grab(&mut self) -> bool {
    let Some(g) = self.pins.grab.take_if(|g| g.moved) else {
      return false;
    };
    self.places = g.before;
    self.pins.landed = Some(g.path);
    true
  }

  /// Pins, unpins or moves a place: shown at once, written meanwhile.
  pub fn edit_places(&mut self, edit: Edit, cx: &mut Context<Self>) {
    let mut places = self.places.clone();
    edit.apply(&mut places, &self.usual);
    self.show_places(places);
    if let Some(waiting) = &mut self.pins.unwritten {
      waiting.push(edit);
      return;
    }
    self.pins.unwritten = Some(vec![edit]);
    let usual = self.usual.clone();
    // One after the other, or one would undo another.
    cx.spawn(async move |this, cx| {
      loop {
        let edits = this.update(cx, |this, _| {
          let edits = std::mem::take(this.pins.unwritten.get_or_insert_default());
          if edits.is_empty() {
            this.pins.unwritten = None;
          }
          edits
        });
        let Some(edits) = edits.ok().filter(|e| !e.is_empty()) else {
          return;
        };
        let usual = usual.clone();
        let done = cx.background_spawn(async move { pins::change(&usual, &edits) });
        let (places, written) = done.await;
        let _ = this.update(cx, |this, cx| {
          // What another window changed comes along.
          let settled = this.pins.unwritten.as_ref().is_none_or(Vec::is_empty);
          if settled && this.pins.grab.is_none() {
            this.show_places(places);
          }
          if let Err(e) = written {
            this.tell(format!("Not remembered for next time: {e}"), cx);
          }
          cx.notify();
        });
      }
    })
    .detach();
    cx.notify();
  }

  fn show_places(&mut self, places: Vec<Place>) {
    let before = std::mem::replace(&mut self.places, places);
    let gone = before
      .into_iter()
      .filter(|b| !self.places.iter().any(|p| p.path == b.path));
    self.leaving.extend(gone);
    self.renew_place_menu();
  }
}

fn side_key(path: &Path) -> Key {
  Key::new("side:").join(&path.to_string_lossy())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_line_belongs_to_the_nearest_place() {
    assert_eq!(slot(-50.0, 4), 0);
    assert_eq!(slot(TOP + STEP * 0.4, 4), 0);
    assert_eq!(slot(TOP + STEP * 0.6, 4), 1);
    assert_eq!(slot(900.0, 4), 3);
    assert_eq!(slot(900.0, 0), 0);
  }

  #[test]
  fn a_pull_past_the_end_gives_a_little() {
    assert!((held_in(50.0, 4.0, 100.0) - 50.0).abs() < 1e-6);
    let y = held_in(400.0, 4.0, 100.0);
    assert!(y > 100.0 && y <= 100.0 + BEYOND);
    assert!(held_in(-400.0, TOP, 100.0) >= 0.0, "never cut off");
  }
}
