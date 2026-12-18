//! The windows to choose from while Alt is held: live pictures in a grid in
//! the middle of the screen. It is made when it is needed, and takes no focus.

use std::collections::HashMap;

use gpui::{
  AnyElement, Bounds, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
  ParentElement as _, Pixels, Point, Render, SharedString, Size, StatefulInteractiveElement as _,
  Styled as _, Subscription, Window, div, point, px, size,
};
use lithe::expansion::{Body, paint};
use lithe::platform::InputRegion;
use lithe::platform::desktop::{self, Monitor};
use lithe::widgets::icon;
use lithe::{
  Host, Key, Motion, Pointer, SpringCfg, hp, interactive, interactive_in, layer, press_scale,
  smooth,
};
use look::{FONT, Theme};

use crate::draw::{NAME, Piece, on, placed};
use crate::mica::GRAIN;
use crate::state::State;
use crate::switch::{Cell, HEAD, INSET, grid};
use crate::sys::{self, Live};

/// Around the panel, for its shadow.
const ROOM: f32 = 40.0;
const ICON: f32 = 16.0;
/// The springs of what marks the chosen one, and of the panel.
const MARK: [&str; 4] = ["mark.x", "mark.y", "mark.w", "mark.h"];
const PANEL: [&str; 2] = ["panel.w", "panel.h"];

pub struct Switcher {
  state: Entity<State>,
  monitor: Monitor,
  /// Where the window starts on its screen, in logical pixels.
  corner: Point<f32>,
  m: Motion,
  ptr: Pointer,
  region: InputRegion,
  lives: HashMap<isize, Option<Live>>,
  /// Where they are, and how large that is: for which windows. Anew only when
  /// one goes, so that nothing moves by itself.
  laid: (Vec<isize>, Vec<Cell>, Size<f32>),
  /// The last there was: it stays while it fades.
  windows: Vec<(isize, SharedString, String)>,
  at: usize,
  open: bool,
  _kept: Subscription,
}

impl Host for Switcher {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

/// Where its window goes on a screen, in logical pixels of that: not all of it,
/// or Windows would take it for a game.
#[must_use]
pub fn area(monitor: &Monitor) -> Bounds<f32> {
  let all = monitor.logical().size.map(f32::from);
  let part = size((all.width * 0.92).floor(), (all.height * 0.86).floor());
  let at = point(
    ((all.width - part.width) / 2.0).floor(),
    ((all.height - part.height) / 2.0).floor(),
  );
  Bounds::new(at, part)
}

impl Switcher {
  pub fn new(
    state: Entity<State>,
    monitor: Monitor,
    corner: Point<f32>,
    cx: &mut Context<Self>,
  ) -> Self {
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    let kept = cx.observe(&state, |_, _, cx| cx.notify());
    Self {
      state,
      monitor,
      corner,
      m,
      ptr: Pointer::default(),
      region: InputRegion::default(),
      lives: HashMap::new(),
      laid: (Vec::new(), Vec::new(), size(0.0, 0.0)),
      windows: Vec::new(),
      at: 0,
      open: true,
      _kept: kept,
    }
  }

  /// It goes, and takes no more clicks.
  pub fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
    self.open = false;
    if let Some(id) = desktop::window_id(window) {
      sys::let_through(id);
    }
    cx.notify();
  }

  /// Takes over what there is to choose from.
  fn take(&mut self, cx: &Context<Self>) {
    let s = self.state.read(cx);
    let Some(switching) = s.switching().filter(|_| self.open) else {
      return;
    };
    let each = switching.windows.iter().filter_map(|id| {
      let w = s.seen.windows.iter().find(|w| w.id == *id)?;
      Some((w.id, SharedString::from(w.title.clone()), w.app.clone()))
    });
    self.windows = each.collect();
    self.at = switching.at;
  }

  fn on_screen(&self, at: Bounds<f32>) -> Bounds<f32> {
    let scale = self.monitor.scale;
    let origin = self.monitor.rect.origin + (self.corner + at.origin).map(|v| v * scale);
    Bounds::new(origin, at.size.map(|v| v * scale))
  }

  fn cells(&mut self, window: &Window, most: Size<f32>) -> (Vec<Cell>, Size<f32>) {
    let now = self.windows.iter().map(|(id, ..)| *id);
    if now.clone().eq(self.laid.0.iter().copied()) {
      return (self.laid.1.clone(), self.laid.2);
    }
    let now: Vec<isize> = now.collect();
    let owner = desktop::window_id(window);
    let shapes = self.windows.iter().map(|(id, ..)| {
      let live = self.lives.entry(*id);
      let live = live.or_insert_with(|| Live::of(*id, owner?));
      let shape = live.as_ref().and_then(Live::shape);
      shape.unwrap_or(1.6).clamp(0.5, 3.0)
    });
    let shapes: Vec<f32> = shapes.collect();
    let windows = &self.windows;
    self
      .lives
      .retain(|id, _| windows.iter().any(|(w, ..)| w == id));
    let (cells, full) = grid(&shapes, most);
    self.laid = (now, cells.clone(), full);
    (cells, full)
  }

  fn card(&mut self, at: usize, cell: Cell, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let (id, title, app) = self.windows[at].clone();
    let key = format!("window:{id}");
    let shut = format!("shut:{id}");
    let (hover, press) = hp(self, &key);
    let (on_shut, _) = hp(self, &shut);
    let known = self.state.read(cx).known.get(&app);
    let small = known.and_then(|k| k.icon.at(ICON, self.monitor.scale));
    let bare = self.lives.get(&id).and_then(Option::as_ref);
    let bare = bare.and_then(Live::shape).is_none();
    let close = div()
      .id(SharedString::from(shut.clone()))
      .flex_none()
      .size(px(24.))
      .rounded(px(6.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(on_shut))
      .child(icon("close", 10.0, t.text))
      .on_click(cx.listener(move |v, _, _, cx| {
        cx.stop_propagation();
        v.state.read(cx).close_window(id, cx);
      }));
    let close = interactive_in(&key, &shut, close, cx);
    let title = if title.is_empty() {
      "Untitled".into()
    } else {
      title
    };
    let head = div()
      .absolute()
      .left(px(INSET))
      .right(px(INSET / 2.0))
      .top(px(INSET / 2.0))
      .h(px(HEAD))
      .flex()
      .items_center()
      .gap(px(8.))
      .children(small.map(|i| gpui::img(i).flex_none().size(px(ICON))))
      .child(div().flex_1().min_w_0().truncate().child(title))
      .child(layer(close).opacity(hover.clamp(0.0, 1.0)));
    let picture = (cell.picture - cell.at.origin).map(px);
    let none = bare.then(|| {
      div()
        .absolute()
        .left(picture.left())
        .top(picture.top())
        .w(picture.size.width)
        .h(picture.size.height)
        .rounded(px(6.))
        .bg(t.row.opacity(0.5))
        .flex()
        .items_center()
        .justify_center()
        .child(icon("window", 22.0, t.faint))
    });
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .w(px(cell.at.size.width))
      .h(px(cell.at.size.height))
      .rounded(px(10.))
      .bg(t.row.opacity((hover * 0.6).clamp(0.0, 1.0)))
      .children(none)
      .child(layer(head).scale(press_scale(press, 0.02)))
      .on_click(cx.listener(move |v, _, _, cx| {
        v.state.update(cx, |s, cx| s.switch_to(id, cx));
      }))
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |v, _, _, cx| v.state.read(cx).close_window(id, cx)),
      );
    interactive(&key, el, cx).into_any_element()
  }

  fn ground(&self, at: Bounds<f32>, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let materials = self.state.read(cx).materials.get(self.monitor.index);
    let mica = materials.map(|[dark, light]| {
      let mica = if t.is_dark() { dark } else { light }.clone();
      let all = mica.size(0);
      let side = |n: i32| px(n as f32 * GRAIN);
      let from = (point(-GRAIN, -GRAIN) - self.corner).map(px);
      let all = size(side(all.width.0), side(all.height.0));
      (mica, Bounds::new(from, all))
    });
    let piece = Piece {
      at: at.map(px),
      radius: 16.0,
      plain: t.raised,
      mica,
      cover: gpui::transparent_black(),
      edge: t.edge,
      shadow: look::shadow(t.shadow, 0.9),
    };
    piece.paint()
  }

  /// What is around the chosen one. It slides from one to the next.
  fn mark(&mut self, from: Point<f32>, at: Bounds<f32>, t: &Theme) -> AnyElement {
    let to = from + at.origin;
    let to = [to.x, to.y, at.size.width, at.size.height];
    let mut is = [0.0; 4];
    for ((is, key), to) in is.iter_mut().zip(MARK).zip(to) {
      *is = self.m.px(key, to, SpringCfg::SNAPPY);
    }
    let [left, top, wide, high] = is;
    let at = Bounds::new(point(left, top), size(wide, high)).map(px);
    let ring = |by: f32, body: Body| {
      let at = at.dilate(px(by));
      paint(move |_| at, body).absolute().inset_0()
    };
    // Two lines of the accent, so that it is seen at a glance.
    let outer = Body {
      hairline: t.accent,
      radius: 11.0,
      ..Body::default()
    };
    let inner = Body {
      fill: t.selected,
      hairline: t.accent,
      radius: 10.0,
      ..Body::default()
    };
    div()
      .absolute()
      .inset_0()
      .child(ring(0.0, inner))
      .child(ring(1.0, outer))
      .into_any_element()
  }
}

impl Render for Switcher {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    self.take(cx);
    let t = Theme::of(window.appearance());
    // Not what the window says: it has its size only after its first frames.
    let screen = area(&self.monitor).size;
    let most = size(screen.width - ROOM * 2.0, screen.height - ROOM * 2.0);
    let (cells, full) = self.cells(window, most);
    let places: Vec<_> = cells.iter().map(|c| c.at).collect();
    self.state.update(cx, |s, _| s.placed_windows(places));
    let there = self
      .m
      .spring_from("there", 0.0, on(self.open), SpringCfg::SNAPPY)
      .clamp(0.0, 1.0);
    let [wide, high] = PANEL;
    let wide = self.m.px(wide, full.width, SpringCfg::DEFAULT);
    let high = self.m.px(high, full.height, SpringCfg::DEFAULT);
    let scale = self.monitor.scale;
    let whole = |v: f32| (v * scale).round() / scale;
    let panel = Bounds::new(
      point(
        whole((screen.width - wide) / 2.0),
        whole((screen.height - high) / 2.0),
      ),
      size(wide, high),
    );
    let from = point(
      whole((screen.width - full.width) / 2.0),
      whole((screen.height - full.height) / 2.0),
    );
    // All of it grows a little as it comes, the pictures too: they are
    // Windows', and are placed by hand where the rest is drawn.
    let grown = 0.96 + 0.04 * there;
    let middle = panel.center();
    let grow = |b: Bounds<f32>| {
      let at = middle + (b.origin - middle).map(|v| v * grown);
      Bounds::new(at, b.size.map(|v| v * grown))
    };
    let mut inside = vec![self.ground(panel, &t, cx)];
    if let Some(cell) = cells.get(self.at) {
      inside.push(self.mark(from, cell.at, &t));
    }
    for (nth, cell) in cells.iter().enumerate() {
      // One whose neighbor was closed goes to its new place.
      let key = Key::new("cell").number(self.windows[nth].0 as u64);
      let to = from + cell.at.origin;
      let at = point(
        self.m.px(key.join(".x"), to.x, SpringCfg::DEFAULT),
        self.m.px(key.join(".y"), to.y, SpringCfg::DEFAULT),
      );
      let el = self.card(nth, *cell, &t, cx);
      inside.push(placed(at.x, at.y, scale, el));
      let picture = Bounds::new(at + cell.picture.origin - cell.at.origin, cell.picture.size);
      let place = self.on_screen(grow(picture));
      // They come with the panel, a little behind its glass.
      let lit = smooth(0.1, 0.9, there);
      if let Some(Some(live)) = self.lives.get_mut(&self.windows[nth].0) {
        let all = Bounds::new(point(0.0, 0.0), size(1.0, 1.0));
        live.place(place, all, lit);
      }
    }
    let visible = panel.map(px).dilate(px(ROOM));
    self.region.set(&[visible], px(0.), window, cx);
    let middle: Point<Pixels> = middle.map(px);
    let cover = (!self.open).then(|| div().absolute().inset_0().occlude());
    let content = layer(div().absolute().inset_0().children(inside))
      .opacity(there)
      .scale(grown)
      .origin(middle);
    let root = div()
      .id("switcher")
      .relative()
      .size_full()
      .font_family(FONT)
      .text_size(px(NAME + 0.5))
      .text_color(t.text)
      .child(lithe::press_guard(cx))
      .child(content)
      .children(cover);
    self.m.end_frame(window);
    root
  }
}
