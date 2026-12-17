//! What is pinned in Start, as it is drawn and arranged: apps and folders in a
//! grid. Each goes to its place from wherever it is, new ones grow in, and
//! what goes into a folder shrinks into it.
//!
//! Dragged, an app takes a place between others, or goes into one it is held
//! over: that makes a folder. A folder opens out of its own cell.

use gpui::{
  AnyElement, AppContext as _, Bounds, Context, Div, Entity, InteractiveElement as _,
  IntoElement as _, MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, ScrollHandle,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, img, point, px, size,
};
use lithe::expansion::{Body, paint, zoom};
use lithe::text_field::{TextField, TextFieldEvent};
use lithe::{
  Key, SpringCfg, VelocityTracker, hp, interactive, layer, lerp_bounds, press_scale, scroll_area,
  smooth,
};
use look::{Contents, Mark, MenuHost as _, MenuItem, Theme};

use crate::apps::App;
use crate::bar::{Do, View};
use crate::board::{Folder, Over, Tile, Which, over};
use crate::brought::Brought;
use crate::drag::{SLACK, pulled};
use crate::draw::{on, placed};
use crate::panel::INNER;
use crate::start::GRID;
use crate::state::LARGE;

const ACROSS: usize = 4;
const CELL: f32 = 80.0;
const WIDE: f32 = INNER / ACROSS as f32;
/// A folder's face in its cell: a ground with its first apps on it.
const FACE: f32 = 38.0;
const FACE_TOP: f32 = 2.0;
const SMALLS: f32 = 13.0;
/// Over the apps of an open folder: its name.
const NAME: f32 = 46.0;
const FOOT: f32 = 6.0;
/// So many rows of it are seen at once.
const ROWS: usize = 3;
/// So far from the folder, an app has left it.
const OUT: f32 = 14.0;
/// Held so close to an end, the cells scroll, so far a second.
const END: f32 = 30.0;
const ROLL: f32 = 420.0;
/// Where the cells are: what is dragged is measured from there.
pub(crate) const PLACE: &str = "start.grid";
/// How far one that is dragged out of the list has come to the pointer.
const REACH: Key = Key::new("pins.reach");
const SHEET: &str = "start.folder";

/// One that is drawn, also while it goes.
#[derive(Clone, Debug, PartialEq)]
struct Drawn {
  tile: Tile,
  slot: usize,
  gone: bool,
  /// It went into this folder.
  into: Option<u64>,
  /// It has no place: it goes where it is.
  adrift: bool,
}

/// The folder an app is in.
fn around<'a>(mut tiles: impl Iterator<Item = &'a Tile>, app: &Which) -> Option<u64> {
  let Which::App(app) = app else { return None };
  tiles.find_map(|t| match t {
    Tile::Folder(f) if f.apps.contains(app) => Some(f.id),
    _ => None,
  })
}

/// Takes over what there is `now`. Also says which of the new ones were in a
/// folder that was drawn: they come out of that.
fn follow(old: &[Drawn], now: &[Tile]) -> (Vec<Drawn>, Vec<(Which, u64)>) {
  let mut came = Vec::new();
  let each = now.iter().enumerate().map(|(slot, tile)| {
    let which = tile.which();
    let mut was = old.iter().filter(|d| !d.gone);
    if was.all(|d| d.tile.which() != which)
      && let Some(from) = around(old.iter().map(|d| &d.tile), &which)
    {
      came.push((which, from));
    }
    Drawn {
      tile: tile.clone(),
      slot,
      gone: false,
      into: None,
      adrift: false,
    }
  });
  let mut all: Vec<Drawn> = each.collect();
  for d in old {
    let which = d.tile.which();
    if now.iter().all(|t| t.which() != which) {
      all.push(Drawn {
        gone: true,
        into: around(now.iter(), &which).or(d.into),
        ..d.clone()
      });
    }
  }
  (all, came)
}

struct Carry {
  which: Which,
  /// The folder it is in, while that is open.
  inside: Option<u64>,
  from: Point<Pixels>,
  at: Point<Pixels>,
  /// From its middle to the pointer.
  hold: Point<f32>,
  /// Where its cell was if it was taken by something else: it comes from
  /// there to the pointer.
  starts: Option<Point<f32>>,
  moved: bool,
  speed: VelocityTracker,
}

/// A folder that is open, or on its way back into its cell.
struct Sheet {
  folder: Folder,
  cells: Vec<Drawn>,
  /// Where its apps begin, from the corner of the grid.
  top: f32,
  scroll: ScrollHandle,
}

/// The grid, as it is now.
pub struct Pinned {
  cells: Vec<Drawn>,
  /// It is just opening: all of them are there.
  fresh: bool,
  scroll: ScrollHandle,
  carry: Option<Carry>,
  /// What comes from elsewhere.
  pub(crate) brought: Option<Brought>,
  /// What the carried one would go into.
  pub(crate) onto: Option<Which>,
  open: Option<u64>,
  sheets: Vec<Sheet>,
  naming: Entity<TextField>,
  /// When the cells were last scrolled by what is held.
  rolled: f32,
}

impl Pinned {
  pub fn new(window: &mut Window, cx: &mut Context<View>) -> Self {
    let style = Theme::of(window.appearance()).search();
    let naming = cx.new(|cx| TextField::new(style, window, cx).placeholder("Name this folder"));
    cx.subscribe_in(
      &naming,
      window,
      |v: &mut View, _, event, window, cx| match event {
        TextFieldEvent::Changed => v.rename_folder(cx),
        TextFieldEvent::Submitted => {
          v.search_again(window, cx);
        }
      },
    )
    .detach();
    Self {
      cells: Vec::new(),
      fresh: true,
      scroll: ScrollHandle::new(),
      carry: None,
      brought: None,
      onto: None,
      open: None,
      sheets: Vec::new(),
      naming,
      rolled: 0.0,
    }
  }

  pub fn fresh(&mut self) {
    self.fresh = true;
    self.cells.clear();
    self.sheets.clear();
    (self.carry, self.onto, self.open) = (None, None, None);
    self.brought = None;
    self.scroll.set_offset(Point::default());
  }

  pub fn is_carried(&self) -> bool {
    self.carry.is_some()
  }

  fn carries(&self, which: &Which) -> Option<&Carry> {
    let carry = self.carry.as_ref().filter(|c| c.moved);
    carry.filter(|c| c.which == *which)
  }

  /// What is carried from the list, until it is over the cells.
  fn afloat(&self) -> Option<&Which> {
    let carry = self.carry.as_ref().filter(|c| c.moved)?;
    let brought = self.brought.as_ref()?;
    (!brought.is_over()).then_some(&carry.which)
  }
}

fn place(slot: usize) -> Point<f32> {
  point((slot % ACROSS) as f32 * WIDE, (slot / ACROSS) as f32 * CELL)
}

/// How tall so many are, and how tall an open folder with them.
fn tall(count: usize) -> f32 {
  count.div_ceil(ACROSS) as f32 * CELL
}

fn sheet_tall(count: usize) -> f32 {
  NAME + tall(count).min(ROWS as f32 * CELL) + FOOT
}

fn key_in(list: &str, which: &Which) -> Key {
  Key::new(list).join(":").join(&which.key())
}

impl View {
  /// The grid, with what is open over it.
  pub(crate) fn pinned_grid(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let tiles = self.state.read(cx).tiles();
    let none = tiles.is_empty();
    self.roll_pins(tall(tiles.len()));
    let (mut cells, came) = follow(&self.pins.cells, &tiles);
    if let Some(Which::App(id)) = self.pins.afloat().cloned()
      && !self.state.read(cx).board().has(&id)
    {
      cells.retain(|d| d.tile != Tile::App(id.clone()));
      cells.push(Drawn {
        tile: Tile::App(id),
        slot: tiles.len(),
        gone: false,
        into: None,
        adrift: true,
      });
    }
    self.come_out("top", &self.pins.cells.clone(), came);
    let mut held = Vec::new();
    let from = point(0.0, f32::from(self.pins.scroll.offset().y));
    let (cells, drawn) = self.cells("top", cells, from, t, &mut held, cx);
    self.pins.cells = cells;
    self.pins.fresh = none;

    let sheets = self.folders(t, &mut held, cx);
    let dim = sheets.iter().map(|(p, _)| *p).fold(0.0, f32::max);
    let grid = if none {
      let words = "Drag an app here, or right-click it";
      let words = div().pt(px(40.)).w_full().text_center().child(words);
      words.text_color(t.dim).into_any_element()
    } else {
      let all = div().relative().flex_none().w(px(INNER));
      let all = all.h(px(tall(tiles.len()))).children(drawn);
      let (handle, rails) = (self.pins.scroll.clone(), self.rails.clone());
      scroll_area(self, "pinned", &handle, &rails, &t.bars(), cx, all)
    };
    let grid = layer(div().absolute().inset_0().child(grid)).opacity(1.0 - dim);
    let grid = if self.m.reduced() {
      grid
    } else {
      grid.blur(3.0 * dim)
    };
    // Under an open folder, a press only closes that.
    let cover = self.pins.open.map(|_| div().absolute().inset_0().occlude());
    div()
      .relative()
      .w(px(INNER))
      .h(px(GRID))
      .child(self.anchors.track(PLACE))
      .child(grid)
      .children(cover)
      .children(sheets.into_iter().map(|(_, el)| el))
      .children(held)
      .into_any_element()
  }

  /// Those that were in a folder start where that is.
  fn come_out(&mut self, list: &str, old: &[Drawn], came: Vec<(Which, u64)>) {
    for (which, folder) in came {
      if self.pins.carries(&which).is_some() {
        continue;
      }
      let from = old.iter().find(|d| d.tile.which() == Which::Folder(folder));
      let Some(from) = from.map(|d| place(d.slot)) else {
        continue;
      };
      let key = key_in(list, &which);
      self.m.set(key.join(".x"), from.x);
      self.m.set(key.join(".y"), from.y);
    }
  }

  /// What is drawn in a list that starts at `from` in the grid. What is
  /// carried goes over all the rest, into `held`.
  fn cells(
    &mut self,
    list: &'static str,
    all: Vec<Drawn>,
    from: Point<f32>,
    t: &Theme,
    held: &mut Vec<AnyElement>,
    cx: &mut Context<Self>,
  ) -> (Vec<Drawn>, Vec<AnyElement>) {
    let scale = self.monitor.scale;
    self.m.spring(REACH, 1.0, SpringCfg::SNAPPY);
    let places: Vec<(Which, usize)> = all.iter().map(|d| (d.tile.which(), d.slot)).collect();
    let (mut kept, mut shown) = (Vec::new(), Vec::new());
    for d in all {
      let which = d.tile.which();
      let key = key_in(list, &which);
      let [x, y, there] = [".x", ".y", ".there"].map(|k| key.join(k));
      let carried = !d.gone && self.pins.carries(&which).is_some();
      let new = self.pins.brought.as_ref().is_some_and(|b| b.is(&which));
      let first = on(!new && (self.pins.fresh || carried));
      let is = self
        .m
        .spring_from(there, first, on(!d.gone), SpringCfg::DEFAULT);
      if d.gone && is < 0.02 {
        for key in [x, y, there, key.join(".lift"), key.join(".onto")] {
          self.m.forget(key);
        }
        continue;
      }
      let to = d.into.and_then(|id| {
        let mut places = places.iter();
        places
          .find(|(w, _)| *w == Which::Folder(id))
          .map(|(_, slot)| *slot)
      });
      let to = if d.gone && d.adrift {
        let now = |key: Key| self.m.value(key).unwrap_or_default();
        point(now(x), now(y))
      } else {
        place(to.unwrap_or(d.slot))
      };
      let at = if let Some(at) = carried.then(|| self.carried_at()).flatten() {
        let at = at - from;
        self.m.set(x, at.x);
        self.m.set(y, at.y);
        at
      } else {
        point(
          self.m.px(x, to.x, SpringCfg::DEFAULT),
          self.m.px(y, to.y, SpringCfg::DEFAULT),
        )
      };
      let raised = self
        .m
        .spring(key.join(".lift"), on(carried), SpringCfg::DEFAULT);
      let sinks = carried && self.pins.onto.is_some();
      let sunk = self
        .m
        .spring(key.join(".goes"), on(sinks), SpringCfg::SNAPPY);
      let el = self.cell(&d, key, (is, raised, sunk), t, cx);
      // Files are at the pointer already: here is only where they go.
      let faint = new && !carried && self.pins.onto.is_some();
      let faint = self
        .m
        .spring(key.join(".faint"), on(faint), SpringCfg::SNAPPY);
      let el = layer(el)
        .scale((0.5 + 0.5 * is) * (1.0 + 0.08 * raised - 0.24 * sunk))
        .opacity((is * (1.0 - 0.7 * faint)).clamp(0.0, 1.0));
      if carried || raised > 0.02 && !d.gone {
        let at = at + from;
        held.push(placed(at.x, at.y, scale, el));
      } else {
        shown.push(placed(at.x, at.y, scale, el));
      }
      kept.push(d);
    }
    (kept, shown)
  }

  /// Where the carried one's cell is, from the corner of the grid.
  fn carried_at(&self) -> Option<Point<f32>> {
    let carry = self.pins.carry.as_ref()?;
    let place = self.anchors.get(PLACE)?;
    let at = (carry.at - place.origin).map(f32::from) - carry.hold;
    let half = point(WIDE / 2.0, CELL / 2.0);
    if self.pins.brought.is_some() {
      let way = self.m.value(REACH).unwrap_or(1.0);
      let to = at - half;
      let from = carry.starts.unwrap_or(to);
      return Some(from + (to - from) * way);
    }
    let x = pulled(at.x, (half.x, INNER - half.x), 14.0);
    let y = pulled(at.y, (half.y, GRID - half.y), 14.0);
    Some(point(x, y) - half)
  }

  /// An app of the list is pressed: it may be dragged among the pins.
  pub(crate) fn take_app(&mut self, id: &str, at: Point<Pixels>, cx: &Context<Self>) {
    self.landed = false;
    let which = Which::App(id.into());
    let key = key_in("top", &which);
    let there = self.state.read(cx).board().around(id).is_none();
    let starts = [".x", ".y"].map(|side| self.m.value(key.join(side)));
    let down = f32::from(self.pins.scroll.offset().y);
    self.pins.brought = Some(Brought::new(vec![id.into()]));
    self.pins.carry = Some(Carry {
      which,
      inside: None,
      from: at,
      at,
      // By its icon.
      hold: point(0.0, 5.0 + (LARGE - CELL) / 2.0),
      starts: match starts {
        [Some(x), Some(y)] if there => Some(point(x, y + down)),
        _ => None,
      },
      moved: false,
      speed: VelocityTracker::default(),
    });
  }

  fn cell(
    &mut self,
    d: &Drawn,
    name: Key,
    (is, lift, sunk): (f32, f32, f32),
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let which = d.tile.which();
    let key = which.key();
    let (hover, press) = hp(self, &key);
    let wanted = self.pins.onto.as_ref() == Some(&which);
    let onto = self
      .m
      .spring(name.join(".onto"), on(wanted), SpringCfg::SNAPPY);
    let (face, label) = match &d.tile {
      Tile::App(id) => {
        let s = self.state.read(cx);
        let app = s.app(id);
        let label: SharedString = app.map(|a| a.name).unwrap_or_default().into();
        let picture = self.picture(id, LARGE, t, cx);
        // What another is held over gets the ground a folder has.
        let ground = div()
          .absolute()
          .top(px(-3.))
          .left(px(-3.))
          .size(px(FACE))
          .rounded(px(10.))
          .bg(t.row);
        let ground = layer(ground)
          .opacity(onto.clamp(0.0, 1.0))
          .scale(0.8 + 0.3 * onto);
        let face = div()
          .relative()
          .mt(px(5.))
          .size(px(LARGE))
          .child(ground)
          .child(layer(div().child(picture)).scale(1.0 - 0.3 * onto));
        (face, label)
      }
      Tile::Folder(f) => {
        // An open one is its sheet.
        let out = self.pins.sheets.iter().any(|s| s.folder.id == f.id);
        let face = (!out).then(|| self.folder_face(f, t, cx));
        let ground = (!out).then(|| div().absolute().inset_0().rounded(px(10.)).bg(t.row));
        let inside = div()
          .size(px(FACE))
          .relative()
          .children(ground)
          .children(face);
        let face = div().mt(px(FACE_TOP)).size(px(FACE));
        let face = face.child(layer(inside).scale(1.0 + 0.14 * onto));
        (face, SharedString::from(f.name.clone()))
      }
    };
    let content = div()
      .size_full()
      .px(px(4.))
      .flex()
      .flex_col()
      .items_center()
      .child(face)
      .child(
        div()
          .absolute()
          .left(px(4.))
          .right(px(4.))
          .top(px(42.))
          .text_center()
          .line_height(px(17.))
          .line_clamp(2)
          // Two on each other can't be read.
          .opacity(1.0 - onto.max(sunk).clamp(0.0, 1.0))
          .child(label),
      );
    let light = hover.clamp(0.0, 1.0) * (1.0 - lift.clamp(0.0, 1.0)) * is.clamp(0.0, 1.0);
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .w(px(WIDE))
      .h(px(CELL))
      .rounded(px(9.))
      .bg(t.row.opacity(light))
      .child(layer(content).scale(press_scale(press, 0.06)));
    if d.gone {
      return el.into_any_element();
    }
    let (held, right) = (which.clone(), which.clone());
    let el = el
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, _, _| v.take_pin(held.clone(), e.position)),
      )
      .on_click(cx.listener(move |v, _, window, cx| {
        if std::mem::take(&mut v.landed) {
          return;
        }
        match &which {
          Which::App(id) => v.start_app(id, cx),
          Which::Folder(id) => v.open_folder(*id, false, window, cx),
        }
      }))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |v, e: &MouseDownEvent, window, cx| {
          cx.stop_propagation();
          v.pin_menu(&right, e.position, window, cx);
        }),
      );
    interactive(&key, el, cx).into_any_element()
  }

  /// The first apps of a folder, small.
  fn folder_face(&self, f: &Folder, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let s = self.state.read(cx);
    let gap = FACE - SMALLS * 2.0;
    let each = f.apps.iter().take(4).enumerate().map(|(i, id)| {
      let at = |n: usize| px(gap * 0.4 + n as f32 * (SMALLS + gap * 0.2));
      let el = div().absolute().left(at(i % 2)).top(at(i / 2));
      let known = s.known.get(id);
      let picture = known.and_then(|k| k.icon.at(LARGE, self.monitor.scale));
      el.size(px(SMALLS)).map_picture(picture, t)
    });
    div()
      .relative()
      .size(px(FACE))
      .children(each)
      .into_any_element()
  }

  fn pin_menu(
    &mut self,
    which: &Which,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    match which {
      Which::App(id) => {
        let app: Option<App> = self.state.read(cx).app(id);
        if let Some(app) = app {
          self.start_menu(&app, at, window, cx);
        }
      }
      Which::Folder(id) => {
        let rows = vec![
          MenuItem::new("window", "Open", Do::Folder(*id, false)),
          MenuItem {
            mark: Mark::None,
            ..MenuItem::new("", "Rename", Do::Folder(*id, true))
          },
          MenuItem {
            mark: Mark::None,
            ..MenuItem::new("", "Take it apart", Do::Scatter(*id))
          },
        ];
        self.asked = None;
        let contents = Contents {
          strip: Vec::new(),
          rows,
        };
        self.menus().open(at, contents, 0);
        window.focus(&self.focus, cx);
        cx.notify();
      }
    }
  }

  pub(crate) fn open_folder(
    &mut self,
    id: u64,
    rename: bool,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let Some(folder) = self.state.read(cx).folder(id) else {
      return;
    };
    let style = Theme::of(window.appearance()).search();
    let name = folder.name.clone();
    self.pins.naming.update(cx, |f, cx| {
      f.set_style(style, cx);
      f.set_text(&name, cx);
      if rename {
        f.select_everything(cx);
        window.focus(&gpui::Focusable::focus_handle(f, cx), cx);
      }
    });
    self.pins.open = Some(id);
    match self.pins.sheets.iter().position(|s| s.folder.id == id) {
      // It was just closing: it opens again from there.
      Some(at) => {
        let sheet = self.pins.sheets.remove(at);
        self.pins.sheets.push(sheet);
      }
      None => self.pins.sheets.push(Sheet {
        folder,
        cells: Vec::new(),
        top: 0.0,
        scroll: ScrollHandle::new(),
      }),
    }
    cx.notify();
  }

  fn rename_folder(&mut self, cx: &mut Context<Self>) {
    let Some(id) = self.pins.open else { return };
    let name = self.pins.naming.read(cx).text().to_string();
    self.state.update(cx, |s, cx| {
      s.change_board(|b| b.name(id, &name), cx);
    });
  }

  /// Closes the folder that is open, if one is.
  pub(crate) fn shut_folder(&mut self, cx: &mut Context<Self>) -> bool {
    let open = self.pins.open.take().is_some();
    if open {
      self.state.update(cx, |s, cx| s.keep_board(cx));
      cx.notify();
    }
    open
  }

  /// A press that isn't on the open folder closes it.
  pub(crate) fn pressed_beside_folder(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    if self.pins.open.is_some() && !self.anchors.get(SHEET).is_some_and(|b| b.contains(&at)) {
      self.shut_folder(cx);
    }
  }

  /// The open folder and those that close, with how far each is there.
  fn folders(
    &mut self,
    t: &Theme,
    held: &mut Vec<AnyElement>,
    cx: &mut Context<Self>,
  ) -> Vec<(f32, AnyElement)> {
    let known = self.state.read(cx);
    // Its last app but one was taken out.
    if self.pins.open.is_some_and(|id| known.folder(id).is_none()) {
      self.pins.open = None;
    }
    let sheets = std::mem::take(&mut self.pins.sheets);
    let mut kept = Vec::new();
    let mut drawn = Vec::new();
    for mut sheet in sheets {
      let id = sheet.folder.id;
      let open = self.pins.open == Some(id);
      let spring = if open {
        SpringCfg::DEFAULT
      } else {
        SpringCfg::SNAPPY
      };
      let key = Key::new("sheet:").number(id);
      let there = self.m.spring_from(key, 0.0, on(open), spring);
      if !open && there < 0.01 {
        self.m.forget(key);
        self.m.forget(key.join(".h"));
        for d in &sheet.cells {
          let key = key_in("in", &d.tile.which());
          for side in [".x", ".y", ".there"] {
            self.m.forget(key.join(side));
          }
        }
        continue;
      }
      if let Some(now) = self.state.read(cx).folder(id) {
        sheet.folder = now;
      }
      let el = self.folder_sheet(&mut sheet, key, (there, open), t, held, cx);
      drawn.push((there.clamp(0.0, 1.0), el));
      kept.push(sheet);
    }
    self.pins.sheets = kept;
    drawn
  }

  /// The name of a folder and its apps, `high` from its `top`.
  fn folder_content(
    &mut self,
    sheet: &mut Sheet,
    (top, high): (f32, f32),
    open: bool,
    t: &Theme,
    held: &mut Vec<AnyElement>,
    cx: &mut Context<Self>,
  ) -> Div {
    let count = sheet.folder.apps.len();
    let tiles: Vec<Tile> = sheet.folder.apps.iter().cloned().map(Tile::App).collect();
    let fresh = std::mem::replace(&mut self.pins.fresh, sheet.cells.is_empty());
    let (mut cells, _) = follow(&sheet.cells, &tiles);
    // What was carried out is in the grid already.
    let carried = self.pins.carry.as_ref().filter(|c| c.moved);
    let carried = carried.map(|c| c.which.clone());
    cells.retain(|d| !d.gone || Some(d.tile.which()) != carried);
    let start = point(0.0, sheet.top + f32::from(sheet.scroll.offset().y));
    let (cells, drawn) = self.cells("in", cells, start, t, held, cx);
    sheet.cells = cells;
    self.pins.fresh = fresh;
    let all = div().relative().flex_none().w(px(INNER)).h(px(tall(count)));
    let (handle, rails) = (sheet.scroll.clone(), self.rails.clone());
    let place = format!("folder:{}", sheet.folder.id);
    let all = scroll_area(
      self,
      &place,
      &handle,
      &rails,
      &t.bars(),
      cx,
      all.children(drawn),
    );
    let name = if open {
      self.pins.naming.clone().into_any_element()
    } else {
      let name = div().text_size(px(13.)).truncate();
      name.child(sheet.folder.name.clone()).into_any_element()
    };
    let name = div()
      .h(px(NAME))
      .px(px(12.))
      .flex()
      .items_center()
      .child(div().flex_1().min_w_0().child(name));
    let seen = px(tall(count).min(ROWS as f32 * CELL));
    let content = div()
      .absolute()
      .left_0()
      .top(px(top))
      .w(px(INNER))
      .h(px(high))
      .overflow_hidden()
      .child(name)
      .child(div().w(px(INNER)).h(seen).child(all));
    if open {
      content.child(self.anchors.track(SHEET)).occlude()
    } else {
      content
    }
  }

  fn folder_sheet(
    &mut self,
    sheet: &mut Sheet,
    key: Key,
    (there, open): (f32, bool),
    t: &Theme,
    held: &mut Vec<AnyElement>,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let id = sheet.folder.id;
    let mut cells = self.pins.cells.iter();
    let slot = cells
      .find(|d| d.tile.which() == Which::Folder(id))
      .map_or(0, |d| d.slot);
    let cell = place(slot) + point(0.0, f32::from(self.pins.scroll.offset().y));
    let count = sheet.folder.apps.len();
    let high = self
      .m
      .px(key.join(".h"), sheet_tall(count), SpringCfg::DEFAULT);
    let top = (cell.y + CELL / 2.0 - high / 2.0).min(GRID - high).max(0.0);
    let full = Bounds::new(point(0.0, top), size(INNER, high));
    let from = Bounds::new(
      cell + point((WIDE - FACE) / 2.0, FACE_TOP),
      size(FACE, FACE),
    );
    let far = there.max(0.0);
    let now = lerp_bounds(from.map(px), full.map(px), far);
    let body = Body {
      fill: t.row,
      radius: 10.0 + 2.0 * far,
      shadow: Vec::new(),
      hairline: t.edge.opacity(there.clamp(0.0, 1.0)),
    };
    sheet.top = top + NAME;
    let content = self.folder_content(sheet, (top, high), open, t, held, cx);
    // A layer is scaled about a place in the window.
    let corner = self.anchors.get(PLACE).unwrap_or_default().origin;
    let (by, about) = zoom(full.map(px), now);
    let content = layer(div().absolute().inset_0().child(content))
      .scale(by)
      .origin(corner + about)
      .opacity(smooth(0.25, 0.9, there));
    // The folder's own face leaves with it.
    let face = div()
      .absolute()
      .left(now.center().x - px(FACE / 2.0))
      .top(now.center().y - px(FACE / 2.0))
      .child(self.folder_face(&sheet.folder, t, cx));
    let grown = f32::from(now.size.width) / FACE;
    let face = layer(face)
      .scale(grown.clamp(1.0, 2.2))
      .origin(corner + now.center())
      .opacity(1.0 - smooth(0.0, 0.35, there))
      .blur(if self.m.reduced() {
        0.0
      } else {
        6.0 * there.clamp(0.0, 1.0)
      });
    div()
      .absolute()
      .inset_0()
      .child(
        paint(move |laid| now + laid.origin, body)
          .absolute()
          .inset_0(),
      )
      .child(face)
      .child(content)
      .into_any_element()
  }

  fn take_pin(&mut self, which: Which, at: Point<Pixels>) {
    self.landed = false;
    let Some(grid) = self.anchors.get(PLACE) else {
      return;
    };
    // An open folder's apps are in front.
    let inside = self.pins.open.and_then(|id| {
      let sheet = self.pins.sheets.iter().find(|s| s.folder.id == id)?;
      let mut cells = sheet.cells.iter();
      cells
        .any(|d| !d.gone && d.tile.which() == which)
        .then_some(id)
    });
    let (list, from) = match inside {
      Some(id) => {
        let mut all = self.pins.sheets.iter();
        let top = all
          .find(|s| s.folder.id == id)
          .map_or(0.0, |s| s.top + f32::from(s.scroll.offset().y));
        ("in", top)
      }
      None => ("top", f32::from(self.pins.scroll.offset().y)),
    };
    let key = key_in(list, &which);
    let x = self.m.value(key.join(".x")).unwrap_or_default();
    let y = self.m.value(key.join(".y")).unwrap_or_default() + from;
    let middle = point(x + WIDE / 2.0, y + CELL / 2.0);
    self.pins.carry = Some(Carry {
      which,
      inside,
      from: at,
      at,
      hold: (at - grid.origin).map(f32::from) - middle,
      starts: None,
      moved: false,
      speed: VelocityTracker::default(),
    });
  }

  pub(crate) fn pull_pin(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(carry) = &mut self.pins.carry else {
      return;
    };
    carry.at = at;
    carry.speed.push(at);
    if !carry.moved {
      let way = (at - carry.from).map(f32::from);
      if way.x.hypot(way.y) <= SLACK {
        return;
      }
      carry.moved = true;
      self.ptr.pressed = None;
      if let (Some(_), Which::App(id)) = (&self.pins.brought, &carry.which) {
        self.m.set(REACH, 0.0);
        let id = id.clone();
        self.state.update(cx, |s, _| s.show_large(&id));
      }
    }
    cx.notify();
    let Some(grid) = self.anchors.get(PLACE) else {
      return;
    };
    let (which, hold, inside) = (carry.which.clone(), carry.hold, carry.inside);
    let middle = (at - grid.origin).map(f32::from) - hold;
    if self.pins.brought.is_some() {
      let over = grid.dilate(px(OUT)).contains(&at);
      return self.bring(over.then_some(middle), cx);
    }
    if let (Some(id), Which::App(app)) = (inside, &which) {
      let sheet = self.anchors.get(SHEET).map(|b| b.dilate(px(OUT)));
      if sheet.is_some_and(|b| b.contains(&at)) {
        return self.put_inside(id, app, middle, cx);
      }
      if let Some(carry) = &mut self.pins.carry {
        carry.inside = None;
      }
      // Out of the folder, which makes way.
      self
        .state
        .update(cx, |s, cx| s.change_board(|b| b.put(&which, None), cx));
      self.shut_folder(cx);
    }
    self.put_pin(&which, middle, cx);
  }

  fn put_inside(&self, id: u64, app: &str, middle: Point<f32>, cx: &mut Context<Self>) {
    let mut all = self.pins.sheets.iter();
    let Some(sheet) = all.find(|s| s.folder.id == id) else {
      return;
    };
    let y = middle.y - sheet.top - f32::from(sheet.scroll.offset().y);
    let apps = &sheet.folder.apps;
    let at = (middle.x / WIDE, y / CELL);
    let Over::Before(to) = over(at, apps.len(), ACROSS, false) else {
      return;
    };
    let from = apps.iter().position(|a| a == app);
    if from.is_some_and(|f| f == to || f + 1 == to) {
      return;
    }
    let before = apps.get(to).cloned();
    self.state.update(cx, |s, cx| {
      s.change_board(|b| b.put_inside(id, app, before.as_deref()), cx);
    });
  }

  /// The others make room for it, or one of them takes it in.
  pub(crate) fn put_pin(&mut self, which: &Which, middle: Point<f32>, cx: &mut Context<Self>) {
    let all: Vec<Which> = self
      .state
      .read(cx)
      .tiles()
      .iter()
      .map(Tile::which)
      .collect();
    let y = middle.y - f32::from(self.pins.scroll.offset().y);
    let joins = matches!(which, Which::App(_));
    let at = (middle.x / WIDE, y / CELL);
    let from = all.iter().position(|w| w == which);
    self.pins.onto = None;
    match over(at, all.len(), ACROSS, joins) {
      Over::On(to) if Some(to) != from => self.pins.onto = all.get(to).cloned(),
      Over::On(_) => {}
      Over::Before(to) if from.is_some_and(|f| f == to || f + 1 == to) => {}
      Over::Before(to) => {
        let before = all.get(to).cloned();
        self.state.update(cx, |s, cx| {
          s.change_board(|b| b.put(which, before.as_ref()), cx);
        });
      }
    }
  }

  pub(crate) fn drop_pin(&mut self, cx: &mut Context<Self>) {
    let Some(carry) = self.pins.carry.take() else {
      return;
    };
    cx.notify();
    if !carry.moved {
      self.pins.brought = None;
      return;
    }
    self.landed = true;
    let list = if carry.inside.is_some() { "in" } else { "top" };
    let key = key_in(list, &carry.which);
    let (x, y) = carry.speed.velocity();
    for (side, speed) in [(".x", x), (".y", y)] {
      self.m.release(key.join(side), speed * 0.35);
    }
    if self.pins.brought.is_some() {
      self.settle(cx);
      return;
    }
    let onto = self.pins.onto.take();
    self.state.update(cx, |s, cx| {
      if let (Which::App(app), Some(onto)) = (&carry.which, &onto) {
        s.change_board(|b| b.join(app, onto), cx);
      }
      s.keep_board(cx);
    });
  }

  /// Held at an end, the cells go by under it.
  fn roll_pins(&mut self, all: f32) {
    let carry = self.pins.carry.as_ref();
    let Some(carry) = carry.filter(|c| c.moved && c.inside.is_none()) else {
      return;
    };
    let Some(grid) = self.anchors.get(PLACE) else {
      return;
    };
    let y = f32::from(carry.at.y - grid.top());
    let way = on(y > GRID - END) - on(y < END);
    let clock = self.m.uptime();
    let since = (clock - std::mem::replace(&mut self.pins.rolled, clock)).clamp(0.0, 0.03);
    let now = -f32::from(self.pins.scroll.offset().y);
    let to = (now + way * ROLL * since).clamp(0.0, (all - GRID).max(0.0));
    if (to - now).abs() > 0.01 {
      self.pins.scroll.set_offset(point(px(0.), px(-to)));
      self.m.request_frame();
    }
  }

  /// For the demo: `grab 2`, `pull 80,0`, `drop`, `open 1`, `shut`, `add calc`,
  /// `off 0`.
  pub(crate) fn demo_pins(&mut self, what: &str, window: &mut Window, cx: &mut Context<Self>) {
    let (what, which) = what.split_once(' ').unwrap_or((what, ""));
    let inner = self.pins.open.and(self.pins.sheets.last());
    let cells = inner.map_or(&self.pins.cells, |s| &s.cells);
    let nth = which.parse::<usize>().ok().and_then(|n| cells.get(n));
    let nth = nth.map(|d| d.tile.which());
    match (what, nth) {
      ("grab", Some(which)) => self.take_pin(which, point(px(0.), px(0.))),
      ("pull", _) => {
        let way = which.split_once(',');
        let way = way.and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
        // What is taken out of the list is pulled over the cells.
        let from = self
          .anchors
          .get(PLACE)
          .filter(|_| self.pins.brought.is_some());
        if let Some((x, y)) = way {
          let from = from.map(|b| b.origin).unwrap_or_default();
          self.pull_pin(from + point(px(x), px(y)), cx);
        }
      }
      ("drop", _) => {
        self.drop_pin(cx);
        self.drop_files(cx);
      }
      // Out of the list: the one that is found first.
      ("take", _) => {
        let s = self.state.read(cx);
        let first = crate::apps::found(&s.apps, which).first().copied();
        if let (Some(id), Some(at)) = (first.map(|a| a.id.clone()), self.panel_at) {
          self.take_app(&id, at.origin + point(px(40.), px(120.)), cx);
        }
      }
      ("files", _) => self.demo_files(which, window, cx),
      ("open", Some(Which::Folder(id))) => self.open_folder(id, false, window, cx),
      ("shut", _) => {
        self.shut_folder(cx);
      }
      ("add", _) => {
        let s = self.state.read(cx);
        let first = crate::apps::found(&s.apps, which).first().copied();
        if let Some(id) = first.map(|a| a.id.clone()) {
          self
            .state
            .update(cx, |s, cx| s.keep_in_start(&id, true, cx));
        }
      }
      ("off", Some(Which::App(id))) => {
        self
          .state
          .update(cx, |s, cx| s.keep_in_start(&id, false, cx));
      }
      _ => eprintln!("no such step: pins {what} {which}"),
    }
  }
}

impl View {
  /// `x,y path`: a file is held there over the cells. `start path`: over the
  /// button of Start.
  fn demo_files(&mut self, what: &str, window: &mut Window, cx: &mut Context<Self>) {
    let Some((at, path)) = what.split_once(' ') else {
      return;
    };
    let way = at.split_once(',');
    let way = way.and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
    let at = match (
      way,
      self.anchors.get(PLACE),
      self.anchors.get(crate::bar::START),
    ) {
      (Some((x, y)), Some(grid), _) => grid.origin + point(px(x), px(y)),
      (_, _, Some(start)) => start.center(),
      _ => return,
    };
    self.files_at(&[path.into()], at, window, cx);
  }
}

trait Pictured {
  fn map_picture(self, picture: Option<std::sync::Arc<gpui::RenderImage>>, t: &Theme) -> Self;
}

impl Pictured for Div {
  /// A picture of its size, or the sign for a program.
  fn map_picture(self, picture: Option<std::sync::Arc<gpui::RenderImage>>, t: &Theme) -> Self {
    match picture {
      Some(p) => self.child(img(p).size(px(SMALLS))),
      None => self.child(lithe::widgets::icon("program", SMALLS, t.faint)),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::board::Board;

  fn seen(all: &[Drawn]) -> Vec<(Which, usize, bool)> {
    let each = all.iter();
    each.map(|d| (d.tile.which(), d.slot, d.gone)).collect()
  }

  #[test]
  fn what_goes_into_a_folder_is_drawn_until_it_is_there() {
    let mut board = Board::of("a\nb\nc");
    let (first, came) = follow(&[], board.tiles());
    assert!(came.is_empty() && first.iter().all(|d| !d.gone));
    let app = |id: &str| Which::App(id.into());
    board.join("c", &app("a"));
    let folder = board.folders().next().expect("a folder").id;
    let (next, _) = follow(&first, board.tiles());
    assert_eq!(
      seen(&next)[..2],
      [(Which::Folder(folder), 0, false), (app("b"), 1, false)]
    );
    let gone: Vec<_> = next.iter().filter(|d| d.gone).collect();
    assert_eq!(gone.len(), 2);
    assert!(gone.iter().all(|d| d.into == Some(folder)));
    // Taken apart, they come out of it.
    board.scatter(folder);
    let (last, came) = follow(&next, board.tiles());
    assert_eq!(came, [(app("a"), folder), (app("c"), folder)]);
    assert_eq!(last.iter().filter(|d| d.gone).count(), 1);
  }

  #[test]
  fn an_open_folder_fits_the_grid() {
    assert!(sheet_tall(2) < sheet_tall(5) && sheet_tall(40) <= GRID);
  }
}
