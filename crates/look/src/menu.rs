//! A context menu as Windows 11 draws it: the common commands as a strip
//! nearest the pointer, the rest as rows with their shortcuts, panels beside
//! rows that lead further.
//!
//! Every menu is a surface of its own: asked for again elsewhere, the one
//! that is open folds away where it is while the next grows at the pointer.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, MouseMoveEvent,
  ParentElement as _, Pixels, Point, RenderImage, SharedString, Size,
  StatefulInteractiveElement as _, Styled as _, Window, div, img, point, px, size,
};
use lithe::expansion::{Body, paint, zoom};
use lithe::widgets::icon;
use lithe::{Expansion, Host, Key, SpringCfg, aiming, hp, interactive, layer, mix, press_scale};

use crate::Theme;

const WIDTH: f32 = 284.0;
const ITEM: f32 = 32.0;
const STRIP: f32 = 58.0;
const RULE: f32 = 9.0;
const PAD: f32 = 4.0;
/// Kept between a menu and the window's edge.
const EDGE: f32 = 8.0;
/// Between a row's menu and the panel beside it.
const BESIDE: f32 = 3.0;
/// How long a panel waits for a pointer that is on its way there.
const ON_THE_WAY: Duration = Duration::from_millis(350);

#[derive(Clone, Default)]
pub enum Mark {
  #[default]
  None,
  Glyph(&'static str),
  Picture(Arc<RenderImage>),
}

#[derive(Clone)]
pub struct MenuItem<A> {
  pub mark: Mark,
  pub label: SharedString,
  /// The shortcut that does the same.
  pub hint: &'static str,
  pub danger: bool,
  pub enabled: bool,
  /// Starts a new group.
  pub apart: bool,
  pub act: Option<A>,
  pub more: Vec<MenuItem<A>>,
}

impl<A> MenuItem<A> {
  #[must_use]
  pub fn new(glyph: &'static str, label: impl Into<SharedString>, act: A) -> Self {
    Self {
      mark: Mark::Glyph(glyph),
      act: Some(act),
      ..Self::leading(label, Vec::new())
    }
  }

  /// A row that leads to more rows.
  #[must_use]
  pub fn leading(label: impl Into<SharedString>, more: Vec<Self>) -> Self {
    Self {
      mark: Mark::None,
      label: label.into(),
      hint: "",
      danger: false,
      enabled: true,
      apart: false,
      act: None,
      more,
    }
  }

  #[must_use]
  pub fn apart(self) -> Self {
    Self {
      apart: true,
      ..self
    }
  }

  #[must_use]
  pub fn hint(self, hint: &'static str) -> Self {
    Self { hint, ..self }
  }

  #[must_use]
  pub fn enabled(self, enabled: bool) -> Self {
    Self { enabled, ..self }
  }
}

/// What a menu offers: the strip of common commands, and the rows.
#[derive(Clone)]
pub struct Contents<A> {
  pub strip: Vec<MenuItem<A>>,
  pub rows: Vec<MenuItem<A>>,
}

/// A view with context menus.
pub trait MenuHost: Host + Sized {
  type Act: Clone + 'static;
  fn menus(&mut self) -> &mut Menus<Self::Act>;
  /// Does what was chosen; true keeps the menu open.
  fn chose(&mut self, act: Self::Act, window: &mut Window, cx: &mut Context<Self>) -> bool;
}

/// The menu itself, or a panel beside one of its rows.
struct Panel {
  id: usize,
  /// The rows that lead here, from the menu down.
  path: Vec<usize>,
  open: bool,
  /// What it grows out of.
  seed: Bounds<Pixels>,
  /// Which way it opened. Decided once: a menu never changes sides.
  turned: Option<(bool, bool)>,
  full: Bounds<Pixels>,
  /// Where its rows are: the same, but for the moment its size changes.
  laid: Bounds<Pixels>,
}

struct Shown<A> {
  open: bool,
  at: Point<Pixels>,
  contents: Contents<A>,
  /// Rows expected to be added, to choose a side that has room for them.
  expected: usize,
  panels: Vec<Panel>,
  /// The panel and place in it that the keyboard is at.
  at_key: Option<(usize, usize)>,
  /// Where the pointer last was on a row with an open panel, and when.
  left: Option<(Point<Pixels>, Instant)>,
}

/// The open menu and those folding away.
pub struct Menus<A> {
  shown: Vec<Shown<A>>,
  next: usize,
}

impl<A> Default for Menus<A> {
  fn default() -> Self {
    Self {
      shown: Vec::new(),
      next: 0,
    }
  }
}

/// What a key did to the menu.
pub enum Pressed<A> {
  Ignored,
  Taken,
  Chose(A),
}

fn height<A>(strip: usize, rows: &[MenuItem<A>]) -> f32 {
  let rules = rows.iter().skip(1).filter(|r| r.apart).count();
  let strip = if strip == 0 {
    0.0
  } else if rows.is_empty() {
    STRIP
  } else {
    STRIP + RULE
  };
  PAD * 2.0 + strip + rows.len() as f32 * ITEM + rules as f32 * RULE
}

impl<A: Clone> Contents<A> {
  fn rows_at(&self, path: &[usize]) -> Option<&[MenuItem<A>]> {
    path
      .iter()
      .try_fold(self.rows.as_slice(), |rows, i| Some(&*rows.get(*i)?.more))
  }
}

impl<A: Clone> Menus<A> {
  /// Opens a menu at the pointer. `expected` rows may be [added](Self::add).
  pub fn open(&mut self, at: Point<Pixels>, contents: Contents<A>, expected: usize) {
    self.shut();
    self.next += 1;
    self.shown.push(Shown {
      open: true,
      at,
      contents,
      expected,
      panels: vec![Panel {
        id: self.next,
        path: Vec::new(),
        open: true,
        seed: Bounds::default(),
        turned: None,
        full: Bounds::default(),
        laid: Bounds::default(),
      }],
      at_key: None,
      left: None,
    });
  }

  /// Folds the open menu away. Whether there was one.
  pub fn shut(&mut self) -> bool {
    let mut was = false;
    for s in self.shown.iter_mut().filter(|s| s.open) {
      was = true;
      s.open = false;
      for p in &mut s.panels {
        p.open = false;
      }
    }
    was
  }

  fn current(&mut self) -> Option<&mut Shown<A>> {
    self.shown.iter_mut().find(|s| s.open)
  }

  #[must_use]
  pub fn is_open(&self) -> bool {
    self.shown.iter().any(|s| s.open)
  }

  /// What the open menu offers, to be changed in place.
  pub fn contents(&mut self) -> Option<&mut Contents<A>> {
    self.current().map(|s| &mut s.contents)
  }

  /// Whether a place is on the open menu.
  #[must_use]
  pub fn contains(&self, at: Point<Pixels>) -> bool {
    self
      .shown
      .iter()
      .filter(|s| s.open)
      .flat_map(|s| &s.panels)
      .any(|p| p.open && p.full.contains(&at))
  }

  /// Adds rows at the end away from the pointer, so that those already there
  /// stay where they are.
  pub fn add(&mut self, mut rows: Vec<MenuItem<A>>) {
    let Some(s) = self.current() else { return };
    let up = s.panels[0].turned.is_some_and(|(_, up)| up);
    if up {
      let (by, strip) = (rows.len(), s.contents.strip.len());
      for p in &mut s.panels[1..] {
        p.path[0] += by;
      }
      if let Some((0, spot)) = &mut s.at_key
        && *spot >= strip
      {
        *spot += by;
      }
      if let Some(first) = s.contents.rows.first_mut() {
        first.apart = true;
      }
      rows.append(&mut s.contents.rows);
      s.contents.rows = rows;
    } else {
      if let Some(first) = rows.first_mut() {
        first.apart = true;
      }
      s.contents.rows.append(&mut rows);
    }
  }

  /// Opens the panel of a row, and closes those beside its siblings.
  fn lead(&mut self, panel: usize, row: usize, seed: Bounds<Pixels>) {
    let id = self.next + 1;
    let Some(s) = self.current() else { return };
    let Some(from) = s.panels.iter().find(|p| p.id == panel) else {
      return;
    };
    let mut path = from.path.clone();
    let depth = path.len();
    path.push(row);
    for p in s.panels.iter_mut().filter(|p| p.path.len() > depth) {
      p.open = p.open && p.path == path;
    }
    let leads = s.contents.rows_at(&path).is_some_and(|r| !r.is_empty());
    if leads && !s.panels.iter().any(|p| p.open && p.path == path) {
      s.panels.push(Panel {
        id,
        path,
        open: true,
        seed,
        turned: None,
        full: Bounds::default(),
        laid: Bounds::default(),
      });
      self.next = id;
    }
  }

  /// The pointer is on a row. A panel beside another row stays while the
  /// pointer is on its way there.
  fn over(&mut self, panel: usize, row: usize, seed: Bounds<Pixels>, at: Point<Pixels>) {
    let Some(s) = self.current() else { return };
    s.at_key = None;
    let Some(depth) = s
      .panels
      .iter()
      .find(|p| p.id == panel)
      .map(|p| p.path.len())
    else {
      return;
    };
    let beside = s
      .panels
      .iter()
      .find(|p| p.open && p.path.len() == depth + 1);
    if let Some(b) = beside {
      if b.path[depth] == row {
        s.left = Some((at, Instant::now()));
        return;
      }
      let on_its_way = s
        .left
        .is_some_and(|(from, when)| when.elapsed() < ON_THE_WAY && aiming(from, at, b.full));
      if on_its_way {
        return;
      }
    }
    s.left = Some((at, Instant::now()));
    self.lead(panel, row, seed);
  }

  /// Arrows, Enter and Escape, as in any menu.
  pub fn key(&mut self, key: &str) -> Pressed<A> {
    let Some(s) = self.current() else {
      return Pressed::Ignored;
    };
    let Some(deepest) = s.panels.iter().rfind(|p| p.open) else {
      return Pressed::Ignored;
    };
    let (id, path, laid) = (deepest.id, deepest.path.clone(), deepest.laid);
    let root = path.is_empty();
    let up = root && deepest.turned.is_some_and(|(_, up)| up);
    let rows = s.contents.rows_at(&path).unwrap_or_default();
    let strip = if root {
      s.contents.strip.as_slice()
    } else {
      &[]
    };
    let spots: Vec<&MenuItem<A>> = strip.iter().chain(rows).collect();
    let now = s.at_key.filter(|(p, _)| *p == id).map(|(_, i)| i);
    let usable = |i: &usize| spots[*i].enabled;
    let next = |from: Option<usize>| {
      let start = from.map_or(strip.len(), |i| i + 1);
      (start..spots.len()).chain(0..spots.len()).find(usable)
    };
    let before = |from: Option<usize>| {
      let end = from.unwrap_or(0);
      (0..end).rev().chain((0..spots.len()).rev()).find(usable)
    };
    let in_strip = now.is_some_and(|i| i < strip.len());
    let to = match key {
      "down" if in_strip => next(Some(strip.len().saturating_sub(1))),
      "down" => next(now),
      "up" if in_strip => before(Some(0)),
      "up" => before(now),
      "right" if in_strip => next(now),
      "left" if in_strip => before(now),
      "home" => next(None),
      "end" => before(None),
      "escape" | "left" => {
        if !root {
          for p in s.panels.iter_mut().filter(|p| p.id == id) {
            p.open = false;
          }
          let row = path[path.len() - 1];
          let parent = s
            .panels
            .iter()
            .find(|p| p.open && p.path == path[..path.len() - 1]);
          let strip = if path.len() == 1 {
            s.contents.strip.len()
          } else {
            0
          };
          s.at_key = parent.map(|p| (p.id, strip + row));
        } else if key == "escape" {
          self.shut();
        }
        return Pressed::Taken;
      }
      "enter" | "space" | "right" => {
        let Some((i, spot)) = now.map(|i| (i, spots[i])) else {
          return Pressed::Taken;
        };
        if !spot.more.is_empty() {
          let row = i - strip.len();
          let seed = row_bounds(laid, strip.len(), rows, row, up);
          self.lead(id, row, seed);
          if let Some(s) = self.current()
            && let Some(p) = s.panels.iter().rfind(|p| p.open)
          {
            s.at_key = Some((p.id, 0));
          }
          return Pressed::Taken;
        }
        return match &spot.act {
          Some(act) if key != "right" => Pressed::Chose(act.clone()),
          _ => Pressed::Taken,
        };
      }
      _ => return Pressed::Taken,
    };
    s.at_key = to.map(|i| (id, i));
    Pressed::Taken
  }
}

/// Where a row of an open panel is.
fn row_bounds<A>(
  full: Bounds<Pixels>,
  strip: usize,
  rows: &[MenuItem<A>],
  row: usize,
  strip_last: bool,
) -> Bounds<Pixels> {
  let rules = rows
    .iter()
    .take(row + 1)
    .skip(1)
    .filter(|r| r.apart)
    .count();
  let above = if strip > 0 && !strip_last {
    STRIP + RULE
  } else {
    0.0
  };
  Bounds::new(
    point(
      full.origin.x,
      full.origin.y + px(PAD + above + row as f32 * ITEM + rules as f32 * RULE),
    ),
    size(full.size.width, px(ITEM)),
  )
}

/// Where a panel goes: at the pointer, or beside its row.
/// `h` is how tall it is now, `tall` how tall it will be.
fn place(
  p: &mut Panel,
  at: Point<Pixels>,
  (h, tall): (f32, f32),
  reserve: f32,
  screen: Size<Pixels>,
) {
  let (sw, sh) = (f32::from(screen.width), f32::from(screen.height));
  let area = Bounds::new(Point::default(), screen);
  let [h, tall] = [h, tall].map(|h| h.min(sh - EDGE * 2.0));
  let (x, y) = if p.path.is_empty() {
    let (left, up) = *p.turned.get_or_insert_with(|| {
      let placed = lithe::at_pointer(at, size(px(WIDTH), px(tall + reserve)), area, EDGE);
      p.seed = placed.seed(12.0);
      (placed.left, placed.up)
    });
    let gap = lithe::POINTER_GAP;
    let (ax, ay) = (f32::from(at.x), f32::from(at.y));
    (
      if left { ax - gap - WIDTH } else { ax + gap },
      if up { ay - gap - h } else { ay + gap },
    )
  } else {
    let (near, far) = (f32::from(p.seed.origin.x), f32::from(p.seed.right()));
    let (left, _) = *p
      .turned
      .get_or_insert((far + BESIDE + WIDTH > sw - EDGE, false));
    (
      if left {
        near - BESIDE - WIDTH
      } else {
        far + BESIDE
      },
      f32::from(p.seed.origin.y) - PAD,
    )
  };
  p.full = Bounds::new(
    point(
      px(x.clamp(EDGE, (sw - WIDTH - EDGE).max(EDGE))),
      px(y.clamp(EDGE, (sh - h - EDGE).max(EDGE))),
    ),
    size(px(WIDTH), px(h)),
  );
  // Rows hold on to the edge that holds still.
  let up = p.path.is_empty() && p.turned.is_some_and(|(_, up)| up);
  let top = if up {
    p.full.bottom() - px(tall)
  } else {
    p.full.origin.y
  };
  p.laid = Bounds::new(point(p.full.origin.x, top), size(px(WIDTH), px(tall)));
}

/// The menus there are, oldest first. Call it every frame, and draw what it
/// returns last.
pub fn menus<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  window: &Window,
  cx: &Context<V>,
) -> Vec<AnyElement> {
  let mut all = std::mem::take(host.menus());
  let mut out = Vec::new();
  for s in &mut all.shown {
    for i in 0..s.panels.len() {
      out.extend(panel(host, t, s, i, window.viewport_size(), cx));
    }
    // What has folded away is gone.
    s.panels.retain(|p| {
      p.open
        || host
          .motion()
          .value(Key::from(("menu", p.id)))
          .is_some_and(|v| v > 0.002)
    });
  }
  all.shown.retain(|s| !s.panels.is_empty());
  *host.menus() = all;
  out
}

/// What a row needs to know of its menu.
#[derive(Clone, Copy)]
struct Place {
  panel: usize,
  /// Its place in the panel, the strip counted first.
  spot: usize,
  open: bool,
  /// The panel beside it is open.
  leads: bool,
  at_key: bool,
  bounds: Bounds<Pixels>,
}

fn panel<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  shown: &mut Shown<V::Act>,
  i: usize,
  screen: Size<Pixels>,
  cx: &Context<V>,
) -> Option<AnyElement> {
  let root = shown.panels[i].path.is_empty();
  let rows = shown.contents.rows_at(&shown.panels[i].path)?.to_vec();
  let strip = if root {
    shown.contents.strip.clone()
  } else {
    Vec::new()
  };
  let contents = Contents { strip, rows };
  let (id, open) = (shown.panels[i].id, shown.panels[i].open);
  let key = Key::from(("menu", id));
  let grown = host
    .motion()
    .spring_from(key, 0.0, f32::from(u8::from(open)), SpringCfg::MORPH);
  // Rows that come late push the far edge out.
  let tall = height(contents.strip.len(), &contents.rows);
  let h = host.motion().px(key.join(":h"), tall, SpringCfg::DEFAULT);
  let reserve = if open {
    shown.expected as f32 * ITEM
  } else {
    0.0
  };
  place(&mut shown.panels[i], shown.at, (h, tall), reserve, screen);
  let this = &shown.panels[i];
  let (full, laid, seed) = (this.full, this.laid, this.seed);
  let ex = Expansion::at(grown);
  let now = lithe::lerp_bounds(seed, full, ex.geometry);
  let (scale, about) = zoom(full, now);

  let column = column(host, t, shown, i, &contents, cx);
  let content = layer(
    div()
      .id(("menu-content", id))
      .absolute()
      .left(laid.origin.x - now.origin.x.floor())
      .top(laid.origin.y - now.origin.y.floor())
      .w(laid.size.width)
      .h(laid.size.height)
      .overflow_y_scroll()
      .child(column),
  )
  .scale(scale)
  .origin(about)
  .opacity(ex.content_in);
  // The box is on whole pixels and only clips and hits; the body is painted
  // where it is exactly.
  let body = Body {
    fill: ex.body(t.raised.opacity(0.0), t.raised),
    radius: ex.radius(4., 8.),
    shadow: vec![gpui::BoxShadow {
      color: t.shadow.opacity(ex.lift),
      offset: point(px(0.), px(8. * ex.lift)),
      blur_radius: px(22. * ex.lift),
      spread_radius: px(0.),
      inset: false,
    }],
    hairline: t.edge.opacity(ex.fill),
  };
  let mut surface = div()
    .id(("menu", id))
    .absolute()
    .left(now.origin.x.floor())
    .top(now.origin.y.floor())
    .w((now.size.width + px(1.)).ceil())
    .h((now.size.height + px(1.)).ceil())
    .child(paint(move |_| now, body).absolute().inset_0())
    .child(div().absolute().inset_0().overflow_hidden().child(content));
  // Folding away, it already gives the pointer back.
  if open {
    surface = surface.occlude();
  }
  Some(
    gpui::deferred(surface)
      .with_priority(10 + id)
      .into_any_element(),
  )
}

/// What is on a menu or panel, from the top.
fn column<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  s: &Shown<V::Act>,
  i: usize,
  Contents { strip, rows }: &Contents<V::Act>,
  cx: &Context<V>,
) -> gpui::Div {
  let this = &s.panels[i];
  let (id, open, full) = (this.id, this.open, this.laid);
  let up = this.path.is_empty() && this.turned.is_some_and(|(_, up)| up);
  let key = Key::from(("menu", id));
  let place_of = |spot: usize, bounds: Bounds<Pixels>| Place {
    panel: id,
    spot,
    open,
    leads: spot >= strip.len()
      && s
        .panels
        .iter()
        .any(|p| p.open && p.path.split_last() == Some((&(spot - strip.len()), &this.path))),
    at_key: s.at_key == Some((id, spot)),
    bounds,
  };
  let rule = || {
    div()
      .flex_none()
      .h(px(RULE))
      .py(px(4.))
      .mx(px(-PAD))
      .child(div().h(px(1.)).bg(t.line))
  };
  let mut column = div().p(px(PAD)).flex().flex_col();
  let mut commands = div().flex_none().h(px(STRIP)).flex().gap(px(2.));
  for (n, item) in strip.iter().enumerate() {
    commands = commands.child(command(host, t, item, place_of(n, full), cx));
  }
  let mut list = Vec::new();
  for (n, item) in rows.iter().enumerate() {
    if n > 0 && item.apart {
      list.push(rule().into_any_element());
    }
    let bounds = row_bounds(full, strip.len(), rows, n, up);
    let el = row(host, t, item, place_of(strip.len() + n, bounds), cx);
    list.push(arrive(host, key, n, el));
  }
  let both = !strip.is_empty() && !rows.is_empty();
  // Nearest the pointer, which is below a menu that opened upward.
  if !strip.is_empty() && !up {
    column = column
      .child(commands)
      .children(both.then(rule))
      .children(list);
  } else if up && !strip.is_empty() {
    column = column
      .children(list)
      .children(both.then(rule))
      .child(commands);
  } else {
    column = column.children(list);
  }
  column
}

/// Rows come in one after another, riding on the surface.
fn arrive<V: Host>(host: &mut V, key: Key, n: usize, el: AnyElement) -> AnyElement {
  let a = host.motion().delayed_from(
    (key.join(":in"), n),
    0.0,
    1.0,
    SpringCfg::DEFAULT,
    0.014 * n.min(9) as f32,
  );
  layer(el)
    .offset(0.0, (1.0 - a) * 6.0)
    .opacity(a)
    .into_any_element()
}

fn picture(mark: &Mark, ink: gpui::Hsla) -> gpui::Div {
  let cell = div().flex_none().size(px(16.));
  match mark {
    Mark::None => cell,
    Mark::Glyph(g) => cell.child(icon(g, 16.0, ink)),
    Mark::Picture(p) => cell.child(img(p.clone()).size(px(16.))),
  }
}

fn names(place: Place) -> (String, f32) {
  (
    format!("menu:{}:{}", place.panel, place.spot),
    f32::from(u8::from(place.at_key || place.leads)),
  )
}

/// Hover, press and choosing, alike for rows and the strip.
fn answers<V: MenuHost>(
  el: gpui::Stateful<gpui::Div>,
  key: &str,
  item: &MenuItem<V::Act>,
  place: Place,
  strip: bool,
  cx: &Context<V>,
) -> gpui::Stateful<gpui::Div> {
  if !place.open {
    return el;
  }
  // Every row counts, or a panel would stay beside one the pointer has left.
  let el = el.on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
    let row = if strip {
      usize::MAX
    } else {
      row_of(this, place)
    };
    this
      .menus()
      .over(place.panel, row, place.bounds, e.position);
    cx.notify();
  }));
  if !item.enabled {
    return el;
  }
  let (act, leads) = (item.act.clone(), !item.more.is_empty());
  interactive(key, el, cx).on_click(cx.listener(move |this, _, window, cx| {
    if leads {
      let row = row_of(this, place);
      this.menus().lead(place.panel, row, place.bounds);
    } else if let Some(act) = act.clone() {
      choose(this, act, window, cx);
    }
    cx.notify();
  }))
}

fn row_of<V: MenuHost>(host: &mut V, place: Place) -> usize {
  let strip = host.menus().current().map_or(0, |s| {
    let root = s.panels.first().is_some_and(|p| p.id == place.panel);
    if root { s.contents.strip.len() } else { 0 }
  });
  place.spot.saturating_sub(strip)
}

/// Does what was chosen and folds the menu away, unless it has more to ask.
pub fn choose<V: MenuHost>(host: &mut V, act: V::Act, window: &mut Window, cx: &mut Context<V>) {
  if !host.chose(act, window, cx) {
    host.menus().shut();
  }
  cx.notify();
}

fn command<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  item: &MenuItem<V::Act>,
  place: Place,
  cx: &Context<V>,
) -> AnyElement {
  let (key, held) = names(place);
  let (hover, press) = hp(host, &key);
  let ink = if item.enabled { t.text } else { t.faint };
  let el = div()
    .id(SharedString::from(key.clone()))
    .flex_1()
    .min_w_0()
    .h_full()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap(px(6.))
    .rounded(px(4.))
    .bg(t.row.opacity(hover.max(held)))
    .text_size(px(11.))
    .text_color(ink)
    .child(
      layer(picture(
        &item.mark,
        if item.enabled { t.accent } else { ink },
      ))
      .scale(press_scale(press, 0.12)),
    )
    .child(item.label.clone());
  answers(el, &key, item, place, true, cx).into_any_element()
}

fn row<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  item: &MenuItem<V::Act>,
  place: Place,
  cx: &Context<V>,
) -> AnyElement {
  let (key, held) = names(place);
  let (hover, press) = hp(host, &key);
  let lit = hover.max(
    host
      .motion()
      .spring(Key::new("held:").join(&key), held, SpringCfg::SNAPPY),
  );
  let danger = host.motion().spring(
    Key::new("danger:").join(&key),
    f32::from(u8::from(item.danger)),
    SpringCfg::SNAPPY,
  );
  let ink = if item.enabled {
    mix(t.text, t.danger, danger)
  } else {
    t.faint
  };
  let leads = !item.more.is_empty();
  // A row that leads further leans toward its panel.
  let lean = if leads { lit * 2.5 } else { 0.0 };
  let el = div()
    .id(SharedString::from(key.clone()))
    .flex_none()
    .h(px(ITEM))
    .px(px(10.))
    .flex()
    .items_center()
    .rounded(px(4.))
    .bg(t.row.opacity(lit))
    .text_color(ink)
    .child(
      layer(
        div()
          .w_full()
          .min_w_0()
          .flex()
          .items_center()
          .gap(px(12.))
          .child(picture(&item.mark, mix(t.dim, ink, danger.max(lit))))
          .child(
            div()
              .flex_1()
              .min_w_0()
              .truncate()
              .child(item.label.clone()),
          )
          .child(
            div()
              .flex_none()
              .text_size(px(12.))
              .text_color(t.faint)
              .child(item.hint),
          )
          .children(leads.then(|| icon("chevron", 12.0, t.dim))),
      )
      .offset(lean, 0.0)
      .scale(press_scale(press, 0.02)),
    );
  answers(el, &key, item, place, false, cx).into_any_element()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn menu() -> Menus<u32> {
    let mut m = Menus::default();
    let more = vec![MenuItem::new("a", "inner", 7)];
    m.open(
      Point::default(),
      Contents {
        strip: vec![MenuItem::new("a", "cut", 1), MenuItem::new("a", "copy", 2)],
        rows: vec![
          MenuItem::new("a", "open", 3),
          MenuItem::new("a", "off", 4).enabled(false),
          MenuItem::leading("more", more),
        ],
      },
      0,
    );
    m
  }

  fn chosen(p: &Pressed<u32>) -> Option<u32> {
    match p {
      Pressed::Chose(n) => Some(*n),
      _ => None,
    }
  }

  #[test]
  fn keys_walk_rows_and_panels() {
    let mut m = menu();
    m.key("down");
    assert_eq!(
      chosen(&m.key("enter")),
      Some(3),
      "rows come before the strip"
    );
    m.key("down");
    m.key("right");
    assert_eq!(
      chosen(&m.key("enter")),
      Some(7),
      "past the disabled row, inside"
    );
    m.key("left");
    assert!(m.is_open());
    m.key("down");
    assert_eq!(chosen(&m.key("enter")), Some(1), "around to the strip");
    m.key("right");
    assert_eq!(chosen(&m.key("enter")), Some(2));
    m.key("escape");
    assert!(!m.is_open());
    assert!(matches!(m.key("down"), Pressed::Ignored));
  }

  #[test]
  fn a_second_menu_leaves_the_first_where_it_is() {
    let mut m = menu();
    let first = m.shown[0].at;
    m.open(
      point(px(90.), px(90.)),
      Contents {
        strip: Vec::new(),
        rows: Vec::new(),
      },
      0,
    );
    assert_eq!(m.shown.len(), 2);
    assert!(!m.shown[0].open && m.shown[1].open);
    assert_eq!(m.shown[0].at, first);
  }

  #[test]
  fn late_rows_go_to_the_far_end() {
    let screen = size(px(1000.), px(800.));
    for (y, up) in [(100., false), (790., true)] {
      let mut m = menu();
      m.shown[0].at = point(px(500.), px(y));
      let (at, h) = (m.shown[0].at, height(2, &m.shown[0].contents.rows));
      place(&mut m.shown[0].panels[0], at, (h, h), 0.0, screen);
      assert_eq!(m.shown[0].panels[0].turned, Some((false, up)));
      m.add(vec![MenuItem::new("a", "late", 9)]);
      let rows = &m.shown[0].contents.rows;
      let late = if up { &rows[0] } else { &rows[3] };
      assert_eq!(late.label, "late");
    }
  }
}
