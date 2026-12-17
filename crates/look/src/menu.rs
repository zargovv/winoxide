//! A context menu as Windows 11 draws it: the common commands as a strip
//! nearest the pointer, the rest as rows with their shortcuts, panels beside
//! rows that lead further.
//!
//! Every menu is a surface of its own: asked for again elsewhere, the one
//! that is open folds away where it is while the next grows at the pointer.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, LineCap, LineJoin,
  MouseMoveEvent, ParentElement as _, PathBuilder, PathStyle, Pixels, Point, RenderImage,
  SharedString, Size, StatefulInteractiveElement as _, Styled as _, Window, canvas, div, img,
  point, prelude::FluentBuilder as _, px, size,
};
use lithe::expansion::{Body, paint, zoom};
use lithe::platform::elsewhere::Elsewhere;
use lithe::widgets::icon;
use lithe::{
  Beside, Cascade, DRAWN_GAP, DrawnOut, Emerge, Expansion, Host, Key, Line, SpringCfg, aiming, hp,
  interactive, interactive_in, layer, lerp, mix, press_scale, run_out,
};

use crate::Theme;

const WIDTH: f32 = 284.0;
const ITEM: f32 = 32.0;
/// A command on the strip gets no wider.
const WIDEST: f32 = 88.0;
const STRIP: f32 = 58.0;
const RULE: f32 = 9.0;
const PAD: f32 = 4.0;
/// Kept between a menu and the window's edge.
const EDGE: f32 = 8.0;
/// Beside a control, which stays as it is.
const BESIDE: Beside = Beside {
  line: Line::Start,
  gap: 4.0,
  edge: EDGE,
};
/// How far a row's words go along with it when it is drawn out.
const DRAWN: f32 = 7.0;
/// How much of the other rows stays while one is drawn out.
const BEHIND: f32 = 0.6;
/// How long a panel waits for a pointer that is on its way there.
const ON_THE_WAY: Duration = Duration::from_millis(350);

#[derive(Clone, Default)]
pub enum Mark {
  #[default]
  None,
  Glyph(&'static str),
  Picture(Arc<RenderImage>),
  /// Something that is on or off. It is drawn and taken back by hand.
  Tick(bool),
}

/// Its mark starts near where the words above do, which shows it as theirs.
const UNDER: f32 = 18.0;

#[derive(Clone)]
#[expect(
  clippy::struct_excessive_bools,
  reason = "each is about something else"
)]
pub struct MenuItem<A> {
  pub mark: Mark,
  pub label: SharedString,
  /// The shortcut that does the same.
  pub hint: SharedString,
  pub danger: bool,
  pub enabled: bool,
  /// On the strip: what it does is on.
  pub on: bool,
  /// Starts a new group.
  pub apart: bool,
  /// How far it is set in, as it belongs to the row above.
  pub inset: f32,
  pub act: Option<A>,
  pub more: Vec<MenuItem<A>>,
  /// Other ways to do the same, as buttons at the row's end. What one is
  /// called starts with what the row is: the row says the rest of it.
  pub ways: Vec<MenuItem<A>>,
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
      hint: SharedString::default(),
      danger: false,
      enabled: true,
      on: false,
      apart: false,
      inset: 0.0,
      act: None,
      more,
      ways: Vec::new(),
    }
  }

  /// Where the row leads, if there is anything. It still does its own when it
  /// is clicked.
  #[must_use]
  pub fn more(self, more: Vec<Self>) -> Self {
    Self { more, ..self }
  }

  #[must_use]
  pub fn apart(self) -> Self {
    Self {
      apart: true,
      ..self
    }
  }

  /// A row of nothing but its [`ways`](Self::ways).
  #[must_use]
  pub fn one_of(glyph: &'static str, label: &'static str, ways: Vec<Self>) -> Self {
    Self {
      mark: Mark::Glyph(glyph),
      ways,
      ..Self::leading(label, Vec::new())
    }
  }

  #[must_use]
  pub fn ways(self, ways: Vec<Self>) -> Self {
    Self { ways, ..self }
  }

  /// Whether there is something to choose.
  fn usable(&self) -> bool {
    let alone = self.act.is_some() || !self.more.is_empty() || self.ways.is_empty();
    self.enabled && (alone || self.ways.iter().any(|w| w.enabled))
  }

  /// The way the keyboard comes to first: none where the row does something
  /// itself.
  fn first_way(&self) -> Option<usize> {
    if self.act.is_some() {
      return None;
    }
    self.ways.iter().position(|w| w.enabled)
  }

  /// A lesser way of what the row above does.
  #[must_use]
  pub fn under(self) -> Self {
    Self {
      inset: UNDER,
      ..self
    }
  }

  #[must_use]
  pub fn hint(self, hint: impl Into<SharedString>) -> Self {
    let hint = hint.into();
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
  /// The user turned to something outside the window: the menu goes.
  fn turned_away(&mut self, cx: &mut Context<Self>) {
    if self.menus().shut() {
      cx.notify();
    }
  }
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
  /// It comes out from beside a control.
  beside: Option<Emerge>,
  /// What it looks like this frame, for its shadow.
  now: Bounds<Pixels>,
  lift: f32,
  /// How much of its surface is seen, and of its content.
  seen: f32,
  there: f32,
}

struct Shown<A> {
  open: bool,
  at: Point<Pixels>,
  /// The control it belongs to, if it isn't the pointer's.
  under: Option<(Bounds<Pixels>, Line)>,
  contents: Contents<A>,
  /// Rows expected to be added, to choose a side that has room for them.
  expected: usize,
  /// How many rows there were each time more were added: those arrive in a
  /// cascade of their own.
  late: Vec<usize>,
  panels: Vec<Panel>,
  /// The panel and place in it that the keyboard is at.
  at_key: Option<(usize, usize)>,
  /// And which of the row's ways.
  way: Option<usize>,
  /// Where the pointer last was on a row with an open panel, and when.
  left: Option<(Point<Pixels>, Instant)>,
  /// Its window had the focus since it opened.
  active: bool,
}

/// The open menu and those folding away.
pub struct Menus<A> {
  shown: Vec<Shown<A>>,
  next: usize,
  /// Tells of presses outside the window, while a menu is open.
  elsewhere: Option<Elsewhere>,
}

impl<A> Default for Menus<A> {
  fn default() -> Self {
    Self {
      shown: Vec::new(),
      next: 0,
      elsewhere: None,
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
      under: None,
      contents,
      expected,
      late: Vec::new(),
      panels: vec![Panel {
        id: self.next,
        path: Vec::new(),
        open: true,
        seed: Bounds::default(),
        turned: None,
        full: Bounds::default(),
        laid: Bounds::default(),
        now: Bounds::default(),
        lift: 0.0,
        beside: None,
        seen: 0.0,
        there: 0.0,
      }],
      at_key: None,
      way: None,
      left: None,
      active: false,
    });
  }

  /// Opens a menu beside a control that stays as it is: under it, or over it
  /// where there is no room. It doesn't grow out of the control, which isn't
  /// turning into it ([`lithe::emerge`]).
  pub fn open_beside(&mut self, control: Bounds<Pixels>, line: Line, contents: Contents<A>) {
    self.open(control.origin, contents, 0);
    if let Some(s) = self.shown.last_mut() {
      s.under = Some((control, line));
    }
  }

  /// Folds the open menu away. Whether there was one.
  pub fn shut(&mut self) -> bool {
    let mut was = false;
    for s in self.shown.iter_mut().filter(|s| s.open) {
      was = true;
      s.open = false;
      // What came out of it folds too, and goes along with it.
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

  /// What of the menus is on screen now, those folding away too. Empty once
  /// all of it is gone.
  #[must_use]
  pub fn visible(&self) -> Vec<Bounds<Pixels>> {
    let panels = self.shown.iter().flat_map(|s| &s.panels);
    panels.map(|p| p.now).collect()
  }

  /// Adds rows at the end away from the pointer, so that those already there
  /// stay where they are.
  pub fn add(&mut self, mut rows: Vec<MenuItem<A>>) {
    let Some(s) = self.current() else { return };
    if rows.is_empty() {
      return;
    }
    s.late.push(s.contents.rows.len());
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
        now: Bounds::default(),
        lift: 0.0,
        beside: None,
        seen: 0.0,
        there: 0.0,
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
    let usable = |i: &usize| spots[*i].usable();
    let next = |from: Option<usize>| {
      let start = from.map_or(strip.len(), |i| i + 1);
      (start..spots.len()).chain(0..spots.len()).find(usable)
    };
    let before = |from: Option<usize>| {
      let end = from.unwrap_or(0);
      (0..end).rev().chain((0..spots.len()).rev()).find(usable)
    };
    let in_strip = now.is_some_and(|i| i < strip.len());
    if let Some(spot) = now.map(|i| spots[i])
      && let Some(done) = along(spot, &mut s.way, key)
    {
      return done;
    }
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
        // One that does something itself leads further to the right only.
        if !spot.more.is_empty() && (key == "right" || spot.act.is_none()) {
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
    let way = to.and_then(|i| spots[i].first_way());
    s.at_key = to.map(|i| (id, i));
    s.way = way;
    Pressed::Taken
  }
}

/// What a key does among the ways of a row, if it is about them.
fn along<A: Clone>(spot: &MenuItem<A>, way: &mut Option<usize>, key: &str) -> Option<Pressed<A>> {
  if spot.ways.is_empty() {
    return None;
  }
  let usable = |i: &usize| spot.ways[*i].enabled;
  match key {
    "right" => {
      let from = way.map_or(0, |i| i + 1);
      *way = (from..spot.ways.len()).find(usable).or(*way);
    }
    "left" => {
      let now = (*way)?;
      let before = (0..now).rev().find(usable);
      *way = before.or(if spot.act.is_some() { None } else { *way });
    }
    "enter" | "space" => {
      let chosen = &spot.ways[(*way)?];
      let act = chosen.act.clone().filter(|_| chosen.enabled);
      return Some(act.map_or(Pressed::Taken, Pressed::Chose));
    }
    _ => return None,
  }
  Some(Pressed::Taken)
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
/// `h` is how tall it is now, `tall` how tall it will be. `on` is whether the
/// panel it comes out of went to the left.
fn place(
  p: &mut Panel,
  (at, under): (Point<Pixels>, Option<(Bounds<Pixels>, Line)>),
  (h, tall): (f32, f32),
  reserve: f32,
  on: Option<bool>,
  screen: Size<Pixels>,
) {
  let (sw, sh) = (f32::from(screen.width), f32::from(screen.height));
  let area = Bounds::new(Point::default(), screen);
  let [h, tall] = [h, tall].map(|h| h.min(sh - EDGE * 2.0));
  let (x, y) = if let Some((control, line)) = under.filter(|_| p.path.is_empty()) {
    p.seed = control;
    let beside = Beside { line, ..BESIDE };
    let (_, up) = *p.turned.get_or_insert_with(|| {
      let placed = beside.place(control, size(px(WIDTH), px(tall)), area, None);
      (false, placed.up)
    });
    let now = beside.place(control, size(px(WIDTH), px(h)), area, Some(up));
    p.beside = Some(now);
    let at = now.full.origin.map(f32::from);
    (at.x, at.y)
  } else if p.path.is_empty() {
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
    let (left, _) = *p.turned.get_or_insert_with(|| {
      let right = far + DRAWN_GAP + WIDTH <= sw - EDGE;
      let room = near - DRAWN_GAP - WIDTH >= EDGE;
      // It goes on the way the last one went, not back over the menu.
      (!right || on == Some(true) && room, false)
    });
    (
      if left {
        near - DRAWN_GAP - WIDTH
      } else {
        far + DRAWN_GAP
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

/// Whether the panel that another comes out of went to the left.
fn went_left(before: &[Panel], this: &Panel) -> Option<bool> {
  let (_, above) = this.path.split_last().filter(|(_, a)| !a.is_empty())?;
  let from = before.iter().rev().find(|p| p.path == above)?;
  from.turned.map(|(left, _)| left)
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
  attend(&mut all, window, cx);
  let mut out = Vec::new();
  for s in &mut all.shown {
    for i in 0..s.panels.len() {
      out.extend(panel(host, t, s, i, window.viewport_size(), cx));
    }
    out.extend(shadows(t, s));
    // What has folded away is gone.
    s.panels.retain(|p| {
      p.open
        || host
          .motion()
          .value(Key::from(("menu", p.id)))
          .is_some_and(|v| v > 0.002)
    });
    // And what came out of the menu with it.
    if s.panels.first().is_some_and(|p| !p.path.is_empty()) {
      s.panels.clear();
    }
  }
  all.shown.retain(|s| !s.panels.is_empty());
  *host.menus() = all;
  // Whoever asked for a menu with the right button gets rid of it with that.
  let shut = lithe::second_press(cx, |v: &mut V, cx| {
    let open = v.menus().is_open();
    if open {
      v.turned_away(cx);
    }
    open
  });
  out.push(shut.into_any_element());
  out
}

/// Looks out for the user turning to something else while a menu is open. A
/// press anywhere tells, also on what never takes the focus; the window
/// losing the focus does too, also without a press.
fn attend<V: MenuHost>(all: &mut Menus<V::Act>, window: &Window, cx: &Context<V>) {
  let active = window.is_window_active();
  let Some(s) = all.shown.iter_mut().find(|s| s.open) else {
    all.elsewhere = None;
    return;
  };
  if std::mem::replace(&mut s.active, active) && !active {
    cx.spawn(async move |this, cx| this.update(cx, V::turned_away).ok())
      .detach();
  }
  all
    .elsewhere
    .get_or_insert_with(|| Elsewhere::listen(window, cx, V::turned_away));
}

/// What a row needs to know of its menu.
#[derive(Clone, Copy)]
struct Place {
  panel: usize,
  /// Its place in the panel, the strip counted first.
  spot: usize,
  open: bool,
  /// The panel beside it is open, and on which side: 1 right, -1 left.
  leads: Option<f32>,
  /// How much of it stays while another row is drawn out.
  behind: f32,
  at_key: bool,
  /// The one of its ways the keyboard is at.
  way: Option<usize>,
  bounds: Bounds<Pixels>,
}

/// The order of what a menu is made of, from the back: see
/// [`lithe::drawn_out`]. A later menu is over an earlier one.
#[derive(Clone, Copy)]
enum Level {
  Shadows,
  /// The menu and what it was drawn out into, by how deep it is.
  Joined(usize),
  Join,
  /// The same for panels, once one of them lies over the menu.
  Lifted(usize),
  LiftedJoin,
  /// A panel that had no room beside.
  Over(usize),
}

fn priority(root: usize, level: Level) -> usize {
  10 + root * 32
    + match level {
      Level::Shadows => 0,
      Level::Joined(depth) => 6 - depth.min(5),
      Level::Join => 7,
      Level::Lifted(depth) => 14 - depth.min(6),
      Level::LiftedJoin => 15,
      Level::Over(depth) => 16 + depth.min(15),
    }
}

/// Whether a panel further on turned back over the menu: to the side there is
/// room only so many times.
fn turns_back<A>(s: &Shown<A>) -> bool {
  let Some((menu, panels)) = s.panels.split_first() else {
    return false;
  };
  let mut further = panels.iter().filter(|p| p.path.len() > 1);
  further.any(|p| p.full.intersects(&menu.full))
}

/// The shadows of a menu and its panels, under all of them: one piece casts
/// none on itself.
fn shadows<A>(t: &Theme, s: &Shown<A>) -> Option<AnyElement> {
  let root = s.panels.first()?.id;
  let all: Vec<_> = s.panels.iter().map(|p| (p.now, p.lift)).collect();
  let color = t.shadow;
  let all = canvas(
    |_, _, _| {},
    move |_, (), window, _| {
      for (now, lift) in &all {
        let shadow = shadow(color, *lift);
        window.paint_drop_shadows(*now, gpui::Corners::all(px(8.)), &[shadow]);
      }
    },
  );
  Some(
    gpui::deferred(all.absolute().size_0())
      .with_priority(priority(root, Level::Shadows))
      .into_any_element(),
  )
}

/// Under what floats `lift` (0 to 1) high.
#[must_use]
pub fn shadow(color: gpui::Hsla, lift: f32) -> gpui::BoxShadow {
  gpui::BoxShadow {
    color: color.opacity(lift),
    offset: point(px(0.), px(8. * lift)),
    blur_radius: px(22. * lift),
    spread_radius: px(0.),
    inset: false,
  }
}

/// Beside a row, a panel is that row, drawn out of its menu and unfolded.
fn drawn_from(all: &[Panel], this: &Panel) -> Option<DrawnOut> {
  let (_, above) = this.path.split_last()?;
  let beside = all.iter().rev().find(|p| p.path == above)?;
  let d = DrawnOut {
    menu: beside.full,
    row: this.seed,
    panel: this.full,
  };
  // The menu is zoomed away, a panel folds: what is beside it goes along.
  Some(if above.is_empty() {
    d.zoomed(zoom(beside.full, beside.now))
  } else {
    d.following(beside.full, beside.now)
  })
}

fn panel<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  shown: &mut Shown<V::Act>,
  i: usize,
  screen: Size<Pixels>,
  cx: &Context<V>,
) -> Vec<AnyElement> {
  let root = shown.panels[i].path.is_empty();
  let Some(rows) = shown.contents.rows_at(&shown.panels[i].path) else {
    return Vec::new();
  };
  let rows = rows.to_vec();
  let strip = if root {
    shown.contents.strip.clone()
  } else {
    Vec::new()
  };
  let contents = Contents { strip, rows };
  let (id, open) = (shown.panels[i].id, shown.panels[i].open);
  let key = Key::from(("menu", id));
  let spring = match (root && shown.under.is_some(), open) {
    (false, _) => SpringCfg::MORPH,
    (true, true) => SpringCfg::DEFAULT,
    (true, false) => SpringCfg::SNAPPY,
  };
  let grown = host
    .motion()
    .spring_from(key, 0.0, f32::from(u8::from(open)), spring);
  // Rows that come late push the far edge out.
  let tall = height(contents.strip.len(), &contents.rows);
  let h = host.motion().px(key.join(":h"), tall, SpringCfg::DEFAULT);
  let reserve = if open {
    shown.expected as f32 * ITEM
  } else {
    0.0
  };
  let from = (shown.at, shown.under);
  let on = went_left(&shown.panels[..i], &shown.panels[i]);
  place(&mut shown.panels[i], from, (h, tall), reserve, on, screen);
  let this = &shown.panels[i];
  let (full, laid, seed, beside) = (this.full, this.laid, this.seed, this.beside);
  let ex = Expansion::at(grown);
  let depth = this.path.len();
  let menu = &shown.panels[0];
  let (first, menu_seen, menu_there) = (menu.id, menu.seen, menu.there);
  let from = drawn_from(&shown.panels, this);
  let now = match (from, beside) {
    (Some(d), _) => d.now(ex.geometry),
    (_, Some(b)) => b.now(grown),
    _ => lithe::lerp_bounds(seed, full, ex.geometry),
  };
  let visible = beside.map_or(ex.fill, |_| Emerge::seen(grown));
  // Opening, the rows' cascade is how the content comes: a fade of all of it
  // would only hide that. It goes as one.
  let going = host.motion().spring(
    key.join(":going"),
    f32::from(u8::from(!open)),
    SpringCfg::SNAPPY,
  );
  let there = match beside {
    Some(_) => visible,
    None => lerp(ex.fill, ex.content_in, going.clamp(0.0, 1.0)),
  };
  let (with_menu, there) = if root {
    (1.0, there)
  } else {
    (menu_seen, there * menu_seen.min(menu_there))
  };
  let joined = from.is_none_or(|d| d.beside());
  shown.panels[i].now = now;
  (shown.panels[i].seen, shown.panels[i].there) = (visible, there);
  let lift = beside.map_or(ex.lift, |_| visible);
  shown.panels[i].lift = if joined { lift * with_menu } else { 0.0 };

  let column = column(host, t, shown, i, &contents, cx);
  // A panel is laid out where it is drawn, or what clips it would lose it.
  let corner = from.map_or(laid.origin, |d| d.panel.origin);
  let content = layer(
    div()
      .id(("menu-content", id))
      .absolute()
      .left(corner.x - now.origin.x.floor())
      .top(corner.y - now.origin.y.floor())
      .w(laid.size.width)
      .h(laid.size.height)
      .overflow_y_scroll()
      .child(column),
  )
  .opacity(there);
  let content = if let Some(d) = from {
    content
      .scale(d.panel.size.width / full.size.width)
      .origin(corner)
      .offset(d.behind(ex.geometry), 0.0)
  } else {
    let (scale, about) = zoom(full, now);
    content.scale(scale).origin(about)
  };
  let face = Face {
    ex,
    visible,
    radius: beside.map_or(ex.radius(4., 8.), |_| 8.0),
    now,
    from,
    lifted: !root && turns_back(shown),
    open: open && shown.open,
    with_menu,
  };
  surfaces(t, (first, id, depth), face, content)
}

/// What a menu or panel looks like this frame.
#[derive(Clone, Copy)]
struct Face {
  ex: Expansion,
  /// How much of the surface is seen.
  visible: f32,
  radius: f32,
  now: Bounds<Pixels>,
  /// What it was drawn out of, if it is a panel.
  from: Option<DrawnOut>,
  /// It is over the menu, not beside it.
  lifted: bool,
  open: bool,
  /// How much of it is left as the menu it belongs to goes.
  with_menu: f32,
}

/// The surface with its content, and the join to what it came out of.
/// `first` is the menu's own panel, `depth` how far it is from that.
fn surfaces(
  t: &Theme,
  (first, id, depth): (usize, usize, usize),
  face: Face,
  content: impl gpui::IntoElement,
) -> Vec<AnyElement> {
  let Face {
    ex,
    visible,
    radius,
    now,
    from,
    lifted,
    open,
    with_menu,
  } = face;
  let joined = from.is_none_or(|d| d.beside());
  // The box is on whole pixels and only clips and hits; the body is painted
  // where it is exactly.
  let edge = t.edge.opacity(visible * with_menu);
  let body = Body {
    fill: if from.is_none() {
      mix(t.raised.opacity(0.0), t.raised, visible)
    } else {
      // The menu's own material, from behind it.
      t.raised.opacity(with_menu)
    },
    radius,
    shadow: if joined && !(lifted && depth > 1) {
      Vec::new()
    } else {
      vec![shadow(t.shadow, ex.lift * with_menu)]
    },
    hairline: edge,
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
  let level = match (joined, lifted) {
    (true, false) => Level::Joined(depth),
    (true, true) => Level::Lifted(depth),
    (false, _) => Level::Over(depth),
  };
  let mut out = vec![
    gpui::deferred(surface)
      .with_priority(priority(first, level))
      .into_any_element(),
  ];
  if let Some(d) = from {
    let join = d.join(ex.geometry, t.raised.opacity(with_menu), edge);
    out.push(
      gpui::deferred(join.absolute().size_0())
        .with_priority(priority(
          first,
          if lifted && depth > 1 {
            Level::LiftedJoin
          } else {
            Level::Join
          },
        ))
        .into_any_element(),
    );
  }
  out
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
  let (id, open, full) = (this.id, this.open && s.open, this.laid);
  let up = this.path.is_empty() && this.turned.is_some_and(|(_, up)| up);
  let key = Key::from(("menu", id));
  // The row that is drawn out, if one is, and to which side.
  let out = s.panels.iter().filter(|p| p.open).find_map(|p| {
    let (row, path) = p.path.split_last()?;
    let side = if p.turned.is_some_and(|(left, _)| left) {
      -1.0
    } else {
      1.0
    };
    (*path == *this.path).then_some((strip.len() + row, side))
  });
  let behind = host.motion().spring(
    key.join(":behind"),
    f32::from(u8::from(out.is_some())),
    SpringCfg::DEFAULT,
  );
  let place_of = |spot: usize, bounds: Bounds<Pixels>| Place {
    panel: id,
    spot,
    open,
    leads: out.filter(|(at, _)| *at == spot).map(|(_, side)| side),
    behind: lerp(1.0, BEHIND, behind.clamp(0.0, 1.0)),
    at_key: s.at_key == Some((id, spot)),
    way: s.way.filter(|_| s.at_key == Some((id, spot))),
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
    let el = command(host, t, item, place_of(n, full), cx);
    commands = commands.child(
      div()
        .flex_1()
        .min_w_0()
        // One or two don't get as wide as the menu.
        .max_w(px(WIDEST))
        .h_full()
        .child(Cascade::SURFACE.carry(host.motion(), key.join(":strip"), n, el)),
    );
  }
  let mut list = Vec::new();
  for (n, item) in rows.iter().enumerate() {
    // Counted from the edge that holds still, nearest the pointer, so that
    // rows added later don't renumber the others.
    // A panel's are counted from the row it came out of, up and down.
    let root = this.path.is_empty();
    let nth = match (root, up) {
      (true, true) => rows.len() - 1 - n,
      (true, false) => n,
      (false, _) => {
        let off = row_bounds(full, 0, rows, n, false).origin.y - this.seed.origin.y;
        (off.abs() / px(ITEM)).round() as usize
      }
    };
    let since = s.late.iter().rev().find(|at| root && **at <= nth);
    let arrive = |host: &mut V, el: AnyElement| match since {
      Some(first) => Cascade::SURFACE.after(0.0).carry(
        host.motion(),
        (key.join(":late"), *first),
        nth - first,
        el,
      ),
      None => Cascade::SURFACE.carry(host.motion(), key.join(":in"), nth, el),
    };
    if n > 0 && item.apart {
      list.push(arrive(host, rule().into_any_element()));
    }
    let bounds = row_bounds(full, strip.len(), rows, n, up);
    let el = row(host, t, item, place_of(strip.len() + n, bounds), cx);
    list.push(arrive(host, el));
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

fn picture(mark: &Mark, ink: gpui::Hsla) -> gpui::Div {
  let cell = div().flex_none().size(px(16.));
  match mark {
    Mark::None | Mark::Tick(_) => cell,
    Mark::Glyph(g) => cell.child(icon(g, 16.0, ink)),
    Mark::Picture(p) => cell.child(img(p.clone()).size(px(16.))),
  }
}

/// A tick, drawn as by a pen and taken back the same way.
fn tick<H: Host>(host: &mut H, key: &str, on: bool, ink: gpui::Hsla) -> AnyElement {
  const PEN: SpringCfg = SpringCfg::new(0.4, 1.0);
  const CORNERS: [(f32, f32); 3] = [(4.5, 10.5), (8.0, 14.0), (15.5, 6.0)];
  let key = Key::new("tick:").join(key);
  let to = f32::from(u8::from(on));
  let drawn = host.motion().spring(key, to, PEN).clamp(0.0, 1.0);
  let size = host
    .motion()
    .spring(key.join(":size"), to, SpringCfg::PLAYFUL);
  let mark = canvas(
    |_, _, _| {},
    move |b, (), window, _| {
      let at = |(x, y): (f32, f32)| b.origin + point(b.size.width * x, b.size.height * y) / 20.0;
      let long = |i: usize| {
        let ((ax, ay), (bx, by)) = (CORNERS[i], CORNERS[i + 1]);
        (bx - ax).hypot(by - ay)
      };
      let mut left = (long(0) + long(1)) * drawn;
      if left < 0.05 {
        return;
      }
      let mut line = PathBuilder::stroke(b.size.width * (1.6 / 20.0));
      if let PathStyle::Stroke(s) = &mut line.style {
        s.line_cap = LineCap::Round;
        s.line_join = LineJoin::Round;
      }
      line.move_to(at(CORNERS[0]));
      for i in 0..2 {
        let part = (left / long(i)).clamp(0.0, 1.0);
        if part > 0.0 {
          let ((ax, ay), (bx, by)) = (CORNERS[i], CORNERS[i + 1]);
          line.line_to(at((lerp(ax, bx, part), lerp(ay, by, part))));
        }
        left -= long(i);
      }
      if let Ok(path) = line.build() {
        window.paint_path(path, ink);
      }
    },
  );
  layer(div().flex_none().size(px(16.)).child(mark.size_full()))
    .scale(lerp(0.7, 1.0, size))
    .into_any_element()
}

fn names(place: Place) -> (String, f32) {
  (
    format!("menu:{}:{}", place.panel, place.spot),
    f32::from(u8::from(place.at_key || place.leads.is_some())),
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
    if let Some(act) = act.clone() {
      choose(this, act, window, cx);
    } else if leads {
      let row = row_of(this, place);
      this.menus().lead(place.panel, row, place.bounds);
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

/// How alarming something that asks to be confirmed looks.
fn alarm<V: Host>(host: &mut V, key: &str, danger: bool) -> f32 {
  host.motion().spring(
    Key::new("danger:").join(key),
    f32::from(u8::from(danger)),
    SpringCfg::SNAPPY,
  )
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
  let danger = alarm(host, &key, item.danger);
  let ink = if item.enabled {
    mix(t.text, t.danger, danger)
  } else {
    t.faint
  };
  let on = host.motion().spring(
    Key::new("on:").join(&key),
    f32::from(u8::from(item.on)),
    SpringCfg::SNAPPY,
  );
  let el = div()
    .id(SharedString::from(key.clone()))
    .size_full()
    .flex()
    .flex_col()
    .items_center()
    .justify_center()
    .gap(px(6.))
    .rounded(px(4.))
    .bg(mix(
      t.row.opacity(hover.max(held)),
      t.selected,
      on.clamp(0.0, 1.0),
    ))
    .text_size(px(11.))
    .text_color(ink)
    .child(
      layer(picture(
        &item.mark,
        if item.enabled {
          mix(t.accent, t.danger, danger)
        } else {
          ink
        },
      ))
      .scale(press_scale(press, 0.12)),
    )
    .child(item.label.clone());
  layer(answers(el, &key, item, place, true, cx))
    .opacity(place.behind)
    .into_any_element()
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
  // A row that is only its ways isn't a button itself.
  let alone = item.ways.is_empty() || item.act.is_some();
  let [hover, press] = if alone { [hover, press] } else { [0.0; 2] };
  let held = if alone { held } else { 0.0 };
  let lit = hover.max(
    host
      .motion()
      .spring(Key::new("held:").join(&key), held, SpringCfg::SNAPPY),
  );
  let danger = alarm(host, &key, item.danger);
  let ink = if item.enabled {
    mix(t.text, t.danger, danger)
  } else {
    t.faint
  };
  let mark = match item.mark {
    Mark::Tick(on) => tick(host, &key, on, t.accent),
    _ => picture(&item.mark, mix(t.dim, ink, danger.max(lit))).into_any_element(),
  };
  let (label, ways, pointed) = called(host, t, item, (&key, place), cx);
  let leads = !item.more.is_empty();
  // A row that leads further is drawn out of the menu: its words go along,
  // its light runs out toward the panel, and what it pointed with is gone.
  let way = Key::new("out:").join(&key);
  let out = host
    .motion()
    .spring(way, place.leads.unwrap_or(0.0), SpringCfg::DEFAULT);
  let drawn = out.abs().min(1.0);
  let hinted = if leads {
    lit * 2.0 * (1.0 - drawn)
  } else {
    0.0
  };
  let stays = lerp(place.behind, 1.0, drawn);
  let el = div()
    .id(SharedString::from(key.clone()))
    .flex_none()
    .h(px(ITEM))
    .px(px(10.))
    .flex()
    .items_center()
    .rounded(px(4.))
    .map(|d| {
      let light = t.row.opacity(lit);
      if drawn > 0.001 {
        d.bg(run_out(light, out))
      } else {
        d.bg(light)
      }
    })
    .text_color(ink)
    .child(
      layer(
        div()
          .size_full()
          .min_w_0()
          .pl(px(item.inset))
          .flex()
          .items_center()
          .gap(px(12.))
          .child(mark)
          .child(label)
          .child(
            div()
              .flex_none()
              .text_size(px(12.))
              .text_color(t.faint.opacity(1.0 - pointed))
              .child(item.hint.clone()),
          )
          .children(ways)
          .children(leads.then(|| {
            layer(icon("chevron", 12.0, mix(t.dim, t.text, lit)))
              .offset(out * 9.0, 0.0)
              .opacity(1.0 - drawn)
          })),
      )
      .offset(hinted + out * DRAWN, 0.0)
      .scale(press_scale(press, 0.02)),
    );
  layer(answers(el, &key, item, place, false, cx))
    .opacity(stays)
    .into_any_element()
}

/// What a row is called, the buttons at its end, and how much one of them is
/// pointed at. Then the row says what that one does: its own word stays, the
/// rest comes out of it.
fn called<V: MenuHost>(
  host: &mut V,
  t: &Theme,
  item: &MenuItem<V::Act>,
  (key, place): (&str, Place),
  cx: &Context<V>,
) -> (gpui::Div, Option<gpui::Div>, f32) {
  let word = div().flex_none().max_w_full().truncate();
  let label = div()
    .flex_1()
    .min_w_0()
    .h_full()
    .flex()
    .items_center()
    .child(word.child(item.label.clone()));
  if item.ways.is_empty() {
    return (label, None, 0.0);
  }
  let mut pointed = None;
  let mut buttons = div()
    .flex_none()
    .h(px(24.))
    .mr(px(-5.))
    .flex()
    .rounded(px(6.))
    .bg(t.text.opacity(0.055));
  for (i, way) in item.ways.iter().enumerate() {
    let name = format!("{key}:{i}");
    if way.enabled && (place.way == Some(i) || host.pointer().shows_hover(&name)) {
      pointed = Some(i);
    }
  }
  for (i, way) in item.ways.iter().enumerate() {
    let name = format!("{key}:{i}");
    let (_, press) = hp(host, &name);
    let lit = host.motion().spring(
      Key::new("way:").join(&name),
      f32::from(u8::from(pointed == Some(i))),
      SpringCfg::SNAPPY,
    );
    let ink = if way.enabled {
      mix(t.dim, t.accent, lit)
    } else {
      t.faint.opacity(0.45)
    };
    let press = if way.enabled { press } else { 0.0 };
    let mut button = div()
      .id(SharedString::from(name.clone()))
      .w(px(34.))
      .h_full()
      .flex()
      .items_center()
      .justify_center()
      .rounded(px(6.))
      .bg(t.text.opacity(0.10 * lit))
      .child(layer(picture(&way.mark, ink)).scale(press_scale(press, 0.14)));
    if place.open {
      button = interactive_in(key, &name, button, cx);
      if let Some(act) = way.act.clone().filter(|_| way.enabled) {
        button = button.on_click(cx.listener(move |this, _, window, cx| {
          choose(this, act.clone(), window, cx);
        }));
      }
    }
    buttons = buttons.child(button);
  }
  let said = Key::new("says:").join(key);
  let reduced = host.motion().reduced();
  let layers = host
    .motion()
    .swap(said, pointed.map_or(0, |i| i as u64 + 1));
  let rest = layers.into_iter().filter_map(|l| {
    let way = item.ways.get((l.id as usize).checked_sub(1)?)?;
    let rest = way.label.strip_prefix(item.label.as_ref());
    let rest = rest.unwrap_or(&way.label).trim_start().to_string();
    let st = lithe::swap_style(l, reduced);
    let from = if reduced { 0.0 } else { l.presence - 1.0 };
    let words = div().absolute().inset_0().flex().items_center();
    Some(
      layer(words.whitespace_nowrap().child(rest))
        .blur(st.blur * 0.5)
        .offset(from * 8.0, 0.0)
        .opacity(st.opacity),
    )
  });
  let rest = div().relative().flex_1().h_full().ml(px(4.)).children(rest);
  let some = host.motion().spring(
    said.join(":some"),
    f32::from(u8::from(pointed.is_some())),
    SpringCfg::SNAPPY,
  );
  (label.child(rest), Some(buttons), some.clamp(0.0, 1.0))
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
  fn a_row_can_do_something_and_lead_further() {
    let item = |label: &'static str, act| MenuItem::new("a", label, act);
    let mut m = Menus::default();
    let rows = vec![item("Open", 1).more(vec![item("Set", 2)])];
    let strip = Vec::new();
    m.open(Point::default(), Contents { strip, rows }, 0);
    m.key("down");
    assert!(matches!(m.key("enter"), Pressed::Chose(1)));
    m.key("right");
    assert!(matches!(m.key("enter"), Pressed::Chose(2)));
  }

  #[test]
  fn keys_walk_the_ways_of_a_row() {
    let mut m = Menus::default();
    let way = |label: &'static str, act| MenuItem::new("a", label, act);
    m.open(
      Point::default(),
      Contents {
        strip: Vec::new(),
        rows: vec![
          way("Open", 1).ways(vec![way("Open here", 2), way("Open there", 3)]),
          MenuItem::one_of(
            "a",
            "Move",
            vec![way("Move up", 4).enabled(false), way("Move down", 5)],
          ),
          MenuItem::one_of("a", "Turn", vec![way("Turn left", 6).enabled(false)]),
        ],
      },
      0,
    );
    m.key("down");
    assert_eq!(chosen(&m.key("enter")), Some(1));
    m.key("right");
    m.key("right");
    m.key("right");
    assert_eq!(chosen(&m.key("enter")), Some(3), "stays at the last");
    m.key("left");
    m.key("left");
    assert_eq!(chosen(&m.key("enter")), Some(1), "back on the row itself");
    m.key("down");
    assert_eq!(
      chosen(&m.key("enter")),
      Some(5),
      "the first that can be used"
    );
    m.key("left");
    assert_eq!(chosen(&m.key("enter")), Some(5));
    m.key("down");
    assert_eq!(
      chosen(&m.key("enter")),
      Some(1),
      "past one with nothing to choose"
    );
  }

  #[test]
  fn a_panel_that_turned_back_is_over_the_menu() {
    for root in 0..3 {
      let at = |level| priority(root, level);
      // Beside the menu, what comes out of a row is under it.
      assert!(at(Level::Joined(1)) < at(Level::Joined(0)));
      assert!(at(Level::Joined(2)) < at(Level::Joined(1)));
      // Over it, the first of them still covers where the next comes out.
      let menu = at(Level::Joined(0)).max(at(Level::Join));
      assert!(at(Level::Lifted(2)) > menu);
      assert!(at(Level::Lifted(1)) > at(Level::Lifted(2)));
      assert!(at(Level::LiftedJoin) > at(Level::Lifted(1)));
      assert!(at(Level::Over(9)) < priority(root + 1, Level::Shadows));
    }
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
  fn a_control_s_menu_hangs_under_it() {
    let screen = size(px(1000.), px(800.));
    for (y, up) in [(40., false), (760., true)] {
      let control = Bounds::new(point(px(200.), px(y)), size(px(26.), px(24.)));
      let mut m = menu();
      let contents = m.shown[0].contents.clone();
      m.open_beside(control, Line::Start, contents);
      let s = m.shown.last_mut().expect("just opened");
      place(
        &mut s.panels[0],
        (s.at, s.under),
        (120.0, 120.0),
        0.0,
        None,
        screen,
      );
      let full = s.panels[0].full;
      assert_eq!(full.left(), control.left());
      if up {
        assert!(full.bottom() < control.top());
      } else {
        assert!(full.top() > control.bottom());
      }
    }
  }

  #[test]
  fn a_panel_goes_on_the_way_the_last_one_went() {
    let screen = size(px(1400.), px(800.));
    for (x, on, left) in [
      (500., None, false),
      (500., Some(false), false),
      (500., Some(true), true),
      // No room further on: back, and over the menu.
      (100., Some(true), false),
      (1200., Some(false), true),
    ] {
      let mut m = menu();
      let p = &mut m.shown[0].panels[0];
      p.path = vec![2, 0];
      p.seed = Bounds::new(point(px(x), px(300.)), size(px(WIDTH), px(34.)));
      let h = (100.0, 100.0);
      place(p, (Point::default(), None), h, 0.0, on, screen);
      assert_eq!(p.turned, Some((left, false)), "{x} {on:?}");
    }
  }

  #[test]
  fn late_rows_go_to_the_far_end() {
    let screen = size(px(1000.), px(800.));
    for (y, up) in [(100., false), (790., true)] {
      let mut m = menu();
      m.shown[0].at = point(px(500.), px(y));
      let (at, h) = (m.shown[0].at, height(2, &m.shown[0].contents.rows));
      place(
        &mut m.shown[0].panels[0],
        (at, None),
        (h, h),
        0.0,
        None,
        screen,
      );
      assert_eq!(m.shown[0].panels[0].turned, Some((false, up)));
      m.add(vec![MenuItem::new("a", "late", 9)]);
      let rows = &m.shown[0].contents.rows;
      let late = if up { &rows[0] } else { &rows[3] };
      assert_eq!(late.label, "late");
    }
  }
}
