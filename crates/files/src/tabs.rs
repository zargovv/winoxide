//! Tabs: folders side by side in one window. The one shown lives in
//! [`Explorer`]'s own fields; the others are parked here, with nothing
//! running for them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use files_core::Entry;
use files_core::order::Sort;
use files_core::path::same;
use files_core::selection::Selection;
use files_core::session::{Page, Place, Session};
use gpui::prelude::FluentBuilder as _;
use gpui::{
  AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, DragMoveEvent, ExternalPaths,
  InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
  ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
  WindowBounds, WindowControlArea, div, point, px, size,
};
use lithe::gesture::rubber_band;
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{
  Key, SpringCfg, VelocityTracker, hp, interactive, interactive_in, layer, mix, press_scale,
};
use plugin::At;

use crate::app::{Explorer, SORT, on_press};

mod moving;
use crate::drag::{Dragged, title};

pub const BAR: f32 = 42.0;
const TALL: f32 = 32.0;
const WIDEST: f32 = 220.0;
/// Still a name and its close button. With more tabs than fit, the bar
/// scrolls.
const NARROWEST: f32 = 116.0;
const GAP: f32 = 4.0;
const LEFT: f32 = 10.0;
const PLUS: f32 = 30.0;
/// What stays free to move the window by.
const FREE: f32 = 40.0;
/// How much of a neighbor shows beside the tab that is scrolled to.
const PEEK: f32 = 28.0;
/// How long files are held over a tab before it opens under them.
const HOLD: Duration = Duration::from_millis(600);
/// How long after a change what there is is remembered.
const LATER: Duration = Duration::from_millis(800);
/// Closed tabs that can be brought back.
const REMEMBERED: usize = 20;
/// How far a press moves before it carries the tab.
const SLACK: f32 = 4.0;
/// How far below the bar a tab is pulled to open in a window of its own.
const TEAR: f32 = 56.0;

struct Carried {
  lift: f32,
  gone: f32,
  down: f32,
}

/// A tab that is held, and perhaps carried.
struct Grab {
  id: u64,
  from: Point<Pixels>,
  at: Point<Pixels>,
  /// Where it was in the strip.
  x: f32,
  moved: bool,
  speed: VelocityTracker,
  /// Where the pointer has it, from its left edge.
  offset: f32,
  /// Another window whose bar it is over.
  over: Option<AnyWindowHandle>,
}

impl Grab {
  /// Pulled so far down that it leaves the bar.
  fn torn(&self) -> bool {
    self.moved && f32::from(self.at.y - self.from.y) > TEAR
  }
}

/// A folder that isn't shown now, as it was left.
#[derive(Clone)]
pub struct Tab {
  id: u64,
  path: PathBuf,
  back: Vec<PathBuf>,
  forward: Vec<PathBuf>,
  entries: Arc<Vec<Entry>>,
  sort: Sort,
  picked: Selection,
  scrolled: Point<Pixels>,
}

impl Tab {
  fn of(id: u64, page: Page) -> Self {
    Self {
      back: page.back,
      forward: page.forward,
      sort: page.sort,
      scrolled: point(px(0.), px(-page.scrolled)),
      ..Self::at(id, page.folder)
    }
  }

  fn at(id: u64, path: PathBuf) -> Self {
    Self {
      id,
      path,
      back: Vec::new(),
      forward: Vec::new(),
      entries: Arc::default(),
      sort: SORT,
      picked: Selection::default(),
      scrolled: Point::default(),
    }
  }
}

/// How the tabs share the room there is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Share {
  /// Of each tab.
  width: f32,
  /// Of the part of the bar they are seen in.
  view: f32,
  /// How far they scroll.
  most: f32,
}

fn share(count: usize, room: f32) -> Share {
  let room = room.max(NARROWEST + GAP);
  let each = (room / count.max(1) as f32 - GAP).floor();
  let width = each.clamp(NARROWEST, WIDEST);
  let all = count as f32 * (width + GAP);
  Share {
    width,
    view: all.min(room),
    most: (all - room).max(0.0),
  }
}

/// The least scrolling that shows the tab at `at` and a bit of its neighbors.
fn scrolled_to(s: Share, at: usize, now: f32) -> f32 {
  let start = at as f32 * (s.width + GAP);
  let peek = PEEK.min((s.view - s.width - GAP).max(0.0) / 2.0);
  let (least, most) = (start + s.width + GAP + peek - s.view, start - peek);
  now.max(least).min(most).clamp(0.0, s.most)
}

/// A closed tab on its way out.
struct Gone {
  id: u64,
  name: String,
  x: f32,
  width: f32,
}

pub struct Tabs {
  /// All of them. What the one shown says here is out of date.
  all: Vec<Tab>,
  /// The one shown.
  pub at: usize,
  next: u64,
  /// So many were there with the window.
  first: u64,
  closed: Vec<Tab>,
  gone: Vec<Gone>,
  /// The tab files are held over, until it opens.
  held: Option<(u64, Task<()>)>,
  /// Where the bar is scrolled to, and for which tab and share it last made
  /// sure that the one shown is in view.
  scroll: f32,
  seen: Option<(u64, Share)>,
  grab: Option<Grab>,
  /// A drag ended on a tab: the click that comes with it is no click.
  carried: bool,
  /// A tab from another window over the bar, and the room made for it.
  coming: Option<moving::Coming>,
  gap: Option<usize>,
  screen: moving::Screen,
}

impl Default for Tabs {
  fn default() -> Self {
    Self {
      all: vec![Tab::at(0, PathBuf::new())],
      at: 0,
      next: 1,
      first: 1,
      closed: Vec::new(),
      gone: Vec::new(),
      held: None,
      scroll: 0.0,
      seen: None,
      grab: None,
      carried: false,
      coming: None,
      gap: None,
      screen: moving::Screen::default(),
    }
  }
}

impl Tabs {
  pub fn len(&self) -> usize {
    self.all.len()
  }

  pub fn id_at(&self, at: usize) -> Option<u64> {
    self.all.get(at).map(|t| t.id)
  }
}

/// Where a window was, for gpui.
pub fn placed(was: Place) -> WindowBounds {
  let [x, y, w, h] = was.at.map(px);
  let at = Bounds::new(point(x, y), size(w, h));
  if was.maximized {
    WindowBounds::Maximized(at)
  } else {
    WindowBounds::Windowed(at)
  }
}

fn key(id: u64) -> Key {
  Key::from(("tab", id as usize))
}

impl Explorer {
  /// Puts the folder shown where the other tabs wait.
  fn park(&mut self) {
    let at = self.tabs.at;
    let id = self.tabs.all[at].id;
    self.tabs.all[at] = Tab {
      id,
      path: self.path.clone(),
      back: std::mem::take(&mut self.back),
      forward: std::mem::take(&mut self.forward),
      entries: self.entries.clone(),
      sort: self.sort,
      picked: std::mem::take(&mut self.picked),
      scrolled: self.list.offset(),
    };
  }

  /// Shows a parked tab: at once as it was left, then as it is now.
  fn unpark(&mut self, at: usize, cx: &mut Context<Self>) {
    let tab = self.tabs.all[at].clone();
    self.tabs.at = at;
    self.expected = None;
    // The folder's own order, which another window may have changed.
    self.enter(&tab.path, cx);
    self.back = tab.back;
    self.forward = tab.forward;
    if tab.entries.is_empty() {
      self.resume = Some((self.visit, -tab.scrolled.y));
    } else {
      // As the tab was left, rather than as the folder was left elsewhere.
      (self.expected, self.resume) = (None, None);
      let resort = tab.sort != self.sort;
      self.entries = tab.entries;
      self.picked = tab.picked;
      self.refilter();
      if resort {
        self.arrange(self.entries.to_vec(), cx);
      }
      self.list.set_offset(tab.scrolled);
      self.placed = Some((-f32::from(tab.scrolled.y), 0));
      self.arrived();
    }
    cx.notify();
  }

  /// Has a tab that isn't shown go on to another folder, if it is still where
  /// `from` says.
  pub fn send_tab(&mut self, (id, was): &(u64, PathBuf), to: &Path) {
    let shown = self.tabs.at;
    let there = |(at, t): &(usize, &mut Tab)| *at != shown && t.id == *id && t.path == *was;
    if let Some((_, tab)) = self.tabs.all.iter_mut().enumerate().find(there) {
      let mut back = std::mem::take(&mut tab.back);
      back.push(tab.path.clone());
      *tab = Tab {
        back,
        ..Tab::at(*id, to.to_path_buf())
      };
    }
  }

  /// What a new window shows: the tabs of the last one, and what was asked
  /// for, in a tab of its own unless it is there already.
  pub fn begin(
    &mut self,
    start: Option<At>,
    last: Session,
    first: PathBuf,
    cx: &mut Context<Self>,
  ) {
    let mut at = last.at;
    let mut all: Vec<Tab> = (0..)
      .zip(last.pages)
      .map(|(id, page)| Tab::of(id, page))
      .collect();
    if all.is_empty() || start.is_some() {
      let folder = start.as_ref().map_or(first, |s| s.folder.clone());
      at = all
        .iter()
        .position(|t| same(&t.path, &folder))
        .unwrap_or(all.len());
      if at == all.len() {
        all.push(Tab::at(at as u64, folder));
      }
    }
    (self.tabs.next, self.tabs.first) = (all.len() as u64, all.len() as u64);
    self.tabs.all = all;
    self.unpark(at, cx);
    self.expected = start.and_then(|s| s.pick).map(|name| (name, false));
  }

  fn session(&self) -> Session {
    let page = |t: &Tab| Page {
      folder: t.path.clone(),
      sort: t.sort,
      scrolled: f32::from(-t.scrolled.y).max(0.0).round(),
      back: t.back.clone(),
      forward: t.forward.clone(),
    };
    let mut pages: Vec<Page> = self.tabs.all.iter().map(page).collect();
    // The one shown isn't parked.
    let waits = self.resume.filter(|(visit, _)| *visit == self.visit);
    let down = waits.map_or(-self.list.offset().y, |(_, down)| down);
    pages[self.tabs.at] = Page {
      folder: self.path.clone(),
      sort: self.sort,
      scrolled: f32::from(down).max(0.0).round(),
      back: self.back.clone(),
      forward: self.forward.clone(),
    };
    Session {
      pages,
      at: self.tabs.at,
      place: self.place,
    }
  }

  /// Remembers what there is for the next start, if it changed. On a thread
  /// that may wait for the disk.
  pub fn keep_session(&mut self, cx: &mut App) {
    // One that chooses for another app is gone soon and isn't one to return to.
    if self.chooser.is_some() {
      return;
    }
    let now = self.session();
    if now != self.kept {
      self.kept = now.clone();
      cx.background_spawn(async move {
        if let Err(e) = now.keep() {
          eprintln!("explorer: the tabs aren't remembered: {e}");
        }
      })
      .detach();
    }
  }

  /// Something may have changed. Remembered a moment later, as more tends to
  /// follow: Winoxide may be ended without a word.
  pub fn note_session(&mut self, window: &Window, cx: &mut Context<Self>) {
    let was = window.window_bounds();
    let b = was.get_bounds();
    self.place = Some(Place {
      at: [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from),
      maximized: matches!(was, WindowBounds::Maximized(_)),
    });
    if self.saving.is_none() {
      self.saving = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(LATER).await;
        let _ = this.update(cx, |this, cx| {
          this.saving = None;
          this.keep_session(cx);
        });
      }));
    }
  }

  pub fn show_tab(&mut self, at: usize, cx: &mut Context<Self>) {
    if at != self.tabs.at && at < self.tabs.all.len() {
      self.park();
      self.unpark(at, cx);
    }
  }

  /// A click on a tab shows it. On the one that is shown already, it goes back
  /// to the top of the folder.
  pub fn press_tab(&mut self, at: usize, cx: &mut Context<Self>) {
    if at == self.tabs.at {
      self.bars.scroll_to("files", 0.0);
      cx.notify();
    } else {
      self.show_tab(at, cx);
    }
  }

  /// The next tab, or the one before, around the ends.
  pub fn turn_tab(&mut self, by: isize, cx: &mut Context<Self>) {
    let n = self.tabs.all.len() as isize;
    self.show_tab((self.tabs.at as isize + by).rem_euclid(n) as usize, cx);
  }

  /// A new tab beside this one, shown or kept for later.
  pub fn open_tab(&mut self, path: PathBuf, show: bool, cx: &mut Context<Self>) {
    let tab = Tab::at(self.tabs.next, path);
    self.insert_tab(tab, show, cx);
  }

  fn insert_tab(&mut self, tab: Tab, show: bool, cx: &mut Context<Self>) {
    self.tabs.next += 1;
    let at = self.tabs.at + 1;
    self.tabs.all.insert(at, tab);
    if show {
      self.show_tab(at, cx);
    }
    cx.notify();
  }

  /// Closes a tab; the last one closes the window.
  pub fn close_tab(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
    if self.tabs.all.len() == 1 {
      window.remove_window();
      return;
    }
    self.drop_tab(at, true, cx);
  }

  /// Closes a tab that isn't the last, to be opened again or moved elsewhere.
  fn drop_tab(&mut self, at: usize, remember: bool, cx: &mut Context<Self>) {
    if at >= self.tabs.all.len() || self.tabs.all.len() == 1 {
      return;
    }
    let shown = self.tabs.at;
    if at == shown {
      self.park();
    }
    let tab = self.tabs.all.remove(at);
    self.tabs.gone.push(Gone {
      id: tab.id,
      name: title(&tab.path),
      x: self.m.value(key(tab.id)).unwrap_or(0.0),
      width: self.m.value(key(tab.id).join(":w")).unwrap_or(WIDEST),
    });
    if remember {
      self.tabs.closed.push(tab);
    }
    if self.tabs.closed.len() > REMEMBERED {
      self.tabs.closed.remove(0);
    }
    if at == shown {
      self.unpark(at.min(self.tabs.all.len() - 1), cx);
    } else if at < shown {
      self.tabs.at -= 1;
    }
    cx.notify();
  }

  pub fn reopen_tab(&mut self, cx: &mut Context<Self>) {
    if let Some(mut tab) = self.tabs.closed.pop() {
      tab.id = self.tabs.next;
      self.insert_tab(tab, true, cx);
    }
  }

  /// Files are over a tab: held there, it opens, so they can go inside.
  fn hold_over(&mut self, id: u64, cx: &mut Context<Self>) {
    if self.tabs.held.as_ref().is_some_and(|(h, _)| *h == id) {
      return;
    }
    let open = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(HOLD).await;
      let _ = this.update(cx, |this, cx| {
        if cx.has_active_drag()
          && this.tabs.held.as_ref().is_some_and(|(h, _)| *h == id)
          && let Some(at) = this.tabs.all.iter().position(|t| t.id == id)
        {
          this.show_tab(at, cx);
        }
      });
    });
    self.tabs.held = Some((id, open));
  }

  /// A press on a tab: perhaps the start of a drag.
  pub fn take_tab(&mut self, id: u64, at: Point<Pixels>) {
    self.tabs.carried = false;
    let x = self.m.value(key(id)).unwrap_or(0.0);
    let scroll = self.m.value("tab-scroll").unwrap_or(self.tabs.scroll);
    self.tabs.grab = Some(Grab {
      id,
      from: at,
      at,
      x,
      moved: false,
      speed: VelocityTracker::default(),
      offset: f32::from(at.x) - LEFT - (x - scroll),
      over: None,
    });
  }

  pub fn pull_tab(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let Some(g) = &mut self.tabs.grab else { return };
    g.at = at;
    g.speed.push(at);
    let way = at - g.from;
    if !g.moved && f32::from(way.x).hypot(f32::from(way.y)) > SLACK {
      g.moved = true;
      // It is carried now, not pressed.
      self.ptr.pressed = None;
    }
    self.seek_window(cx);
    cx.notify();
  }

  /// Let go of: it goes on to its place from where it is, or, pulled off the
  /// bar, into a window of its own.
  pub fn let_tab_go(&mut self, cx: &mut Context<Self>) {
    let Some(g) = self.tabs.grab.take() else {
      return;
    };
    cx.notify();
    if !g.moved {
      return;
    }
    self.tabs.carried = true;
    let Some(at) = self.tabs.all.iter().position(|t| t.id == g.id) else {
      return;
    };
    if let Some(to) = g.over
      && self.hand_over(at, to, cx)
    {
      return;
    }
    if g.torn() && self.tabs.all.len() > 1 {
      let path = if at == self.tabs.at {
        self.path.clone()
      } else {
        self.tabs.all[at].path.clone()
      };
      self.new_window(&path);
      self.drop_tab(at, false, cx);
      return;
    }
    let (speed, _) = g.speed.velocity();
    self.m.release(key(g.id), speed * 0.3);
  }

  /// Hears the pointer while a tab is held, wherever it goes.
  pub fn tab_input(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
    lithe::captured(
      cx,
      self.tabs.grab.is_some(),
      |this, e, cx| {
        if e.dragging() {
          this.pull_tab(e.position, cx);
        } else {
          this.let_tab_go(cx);
        }
      },
      |this, _, cx| this.let_tab_go(cx),
    )
  }

  /// Where the tab that is carried is now. The others make room for it.
  fn follow_tab(&mut self, width: f32) -> Option<(u64, f32)> {
    let g = self.tabs.grab.as_ref().filter(|g| g.moved)?;
    let (id, step) = (g.id, width + GAP);
    let x = g.x + f32::from(g.at.x - g.from.x);
    let n = self.tabs.all.len();
    let last = n.saturating_sub(1) as f32 * step;
    let to = ((x / step).round().max(0.0) as usize).min(n.saturating_sub(1));
    let shown = self.tabs.all[self.tabs.at].id;
    if let Some(from) = self.tabs.all.iter().position(|t| t.id == id)
      && from != to
    {
      let tab = self.tabs.all.remove(from);
      self.tabs.all.insert(to, tab);
      self.tabs.at = self
        .tabs
        .all
        .iter()
        .position(|t| t.id == shown)
        .unwrap_or(0);
    }
    let within = x.clamp(0.0, last);
    let x = within + rubber_band(x - within, 24.0);
    self.m.set(key(id), x);
    if id == shown {
      self.m.set("tab-pill", x);
    }
    Some((id, x))
  }

  /// The top of the window: the tabs, and what moves and closes it.
  pub fn tab_bar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let captions = cfg!(target_os = "windows").then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
    if !cx.has_active_drag() {
      self.tabs.held = None;
    }
    self.note_bar(window);
    let room = f32::from(window.viewport_size().width) - LEFT - caption_width() - PLUS - GAP - FREE;
    let n = self.tabs.all.len();
    let arriving = self.tabs.coming.as_ref().filter(|c| c.here).map(|c| c.x);
    let share = share(n + usize::from(arriving.is_some()), room);
    let width = share.width;
    self.follow_tab(width);
    let shown = self.tabs.at;
    let seen = Some((self.tabs.all[shown].id, share));
    if self.tabs.seen != seen {
      self.tabs.seen = seen;
      self.tabs.scroll = scrolled_to(share, shown, self.tabs.scroll);
    }
    let scroll = self
      .m
      .px("tab-scroll", self.tabs.scroll, SpringCfg::DEFAULT);
    // Room for a tab from another window where it would go.
    self.tabs.gap = arriving.map(|x| {
      let at = (x - LEFT + scroll) / (width + GAP);
      (at.round().max(0.0) as usize).min(n)
    });
    let strip = self.strip(width, scroll, cx);
    let view = self.m.px("tab-view", share.view, SpringCfg::DEFAULT);
    let plus_at = LEFT + view;
    // A line where tabs go on beyond the part that is seen.
    let end = |x: f32, beyond: f32| {
      div()
        .absolute()
        .left(px(x))
        .top(px((BAR - 18.0) / 2.0))
        .w(px(1.))
        .h(px(18.))
        .bg(t.faint.opacity((beyond / 24.0).clamp(0.0, 0.6)))
    };
    let ends = [
      end(LEFT - 3.0, scroll),
      end(LEFT + view.round() - 1.0, share.most - scroll),
    ];
    let plus = self.plus(cx);
    div()
      .relative()
      .flex_none()
      .h(px(BAR))
      .child(
        div()
          .absolute()
          .inset_0()
          .window_control_area(WindowControlArea::Drag),
      )
      .child(
        div()
          .absolute()
          .left(px(LEFT))
          .top_0()
          .bottom_0()
          .w(px(view.ceil()))
          .overflow_hidden()
          .child(strip),
      )
      .children(ends)
      .child(
        layer(
          div()
            .absolute()
            .left(px(plus_at.round()))
            .top(px((BAR - PLUS) / 2.0))
            .child(plus),
        )
        .offset(plus_at - plus_at.round(), 0.0),
      )
      .children(captions)
  }

  /// The tabs, those on their way out, and the pill under the one shown.
  fn strip(&mut self, width: f32, scroll: f32, cx: &Context<Self>) -> gpui::Div {
    let t = self.theme;
    let shown = self.tabs.at;
    let mut strip = div().absolute().inset_0();

    let carried = self.tabs.grab.as_ref().filter(|g| g.moved).map(|g| g.id);
    // Under the one shown, even while it is carried.
    let held = carried.filter(|id| *id == self.tabs.all[shown].id);
    let to = held.and_then(|id| self.m.value(key(id)));
    let to = to.unwrap_or(self.slot(shown) as f32 * (width + GAP));
    let x = self.m.px("tab-pill", to, SpringCfg::DEFAULT) - scroll;
    let wide = self.m.px("tab-pill:w", width, SpringCfg::DEFAULT);
    strip = strip.child(
      layer(
        div()
          .absolute()
          .left(px(x.round()))
          .top(px((BAR - TALL) / 2.0))
          .w(px(wide.round()))
          .h(px(TALL))
          .rounded(px(8.))
          .bg(lithe::distinct(t.page, t.base, t.base, 1.15).fill)
          .border_1()
          .border_color(t.line),
      )
      .offset(x - x.round(), 0.0),
    );

    for gone in std::mem::take(&mut self.tabs.gone) {
      let p = self
        .m
        .spring(key(gone.id).join(":in"), 0.0, SpringCfg::SNAPPY);
      if p <= 0.01 {
        for part in [
          key(gone.id),
          key(gone.id).join(":w"),
          key(gone.id).join(":in"),
        ] {
          self.m.forget(part);
        }
        continue;
      }
      let face = self.tab_face(&gone.name, 0.0, None);
      strip = strip.child(
        layer(
          div()
            .absolute()
            .left(px((gone.x - scroll).round()))
            .top(px((BAR - TALL) / 2.0))
            .w(px(gone.width.round()))
            .h(px(TALL))
            .child(face),
        )
        .scale(0.9 + 0.1 * p)
        .opacity(p.clamp(0.0, 1.0)),
      );
      self.tabs.gone.push(gone);
    }
    // The one carried goes over the others.
    let mut over = None;
    for at in 0..self.tabs.all.len() {
      let tab = self.tab(at, width, scroll, cx);
      if Some(self.tabs.all[at].id) == carried {
        over = Some(tab);
      } else {
        strip = strip.child(tab);
      }
    }
    let arriving = self.arriving(width);
    strip.children(over).children(arriving)
  }

  /// Where a tab goes in the strip: after the room made for one coming.
  fn slot(&self, at: usize) -> usize {
    at + usize::from(self.tabs.gap.is_some_and(|gap| at >= gap))
  }

  /// A tab from another window, under the pointer, lifted.
  fn arriving(&mut self, width: f32) -> Option<AnyElement> {
    let t = self.theme;
    let c = self.tabs.coming.as_ref()?;
    let (name, x, here) = (c.name.clone(), c.x - LEFT, c.here);
    let p = self.m.spring_from(
      "tab-coming",
      0.0,
      f32::from(u8::from(here)),
      SpringCfg::SNAPPY,
    );
    if !here && p < 0.01 {
      self.tabs.coming = None;
      self.m.forget("tab-coming");
      return None;
    }
    let face = self.tab_face(&name, 1.0, None);
    let body = div()
      .size_full()
      .rounded(px(8.))
      .bg(t.raised)
      .shadow(vec![look::shadow(t.shadow, 0.5)])
      .child(face);
    let el = layer(
      div()
        .absolute()
        .left(px(x.round()))
        .top(px((BAR - TALL) / 2.0))
        .w(px(width.round()))
        .h(px(TALL))
        .child(body),
    )
    .offset(x - x.round(), 0.0)
    .scale(0.92 + 0.11 * p)
    .opacity(p.clamp(0.0, 1.0));
    Some(el.into_any_element())
  }

  /// The wheel over the tabs moves them, whichever way it turns.
  fn scroll_tabs(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
    let Some((_, share)) = self.tabs.seen else {
      return;
    };
    let by = e.delta.pixel_delta(px(40.));
    let by = if by.x.abs() > by.y.abs() { by.x } else { by.y };
    self.tabs.scroll = (self.tabs.scroll - f32::from(by)).clamp(0.0, share.most);
    cx.notify();
  }

  fn plus(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let (hover, press) = hp(self, "plus");
    let button = interactive(
      "plus",
      div()
        .id("plus")
        .size(px(PLUS))
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .bg(t.row.opacity(hover)),
      cx,
    )
    .on_click(on_press(cx, |this, cx| {
      this.open_tab(this.path.clone(), true, cx);
    }))
    .child(icon("plus", 15.0, mix(t.dim, t.text, hover)));
    layer(button)
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  /// What a tab shows, with what closes it.
  fn tab_face(&self, name: &str, here: f32, close: Option<AnyElement>) -> gpui::Div {
    let t = self.theme;
    div()
      .size_full()
      .pl(px(11.))
      .pr(px(5.))
      .flex()
      .items_center()
      .gap(px(8.))
      .text_color(mix(t.dim, t.text, here))
      .child(icon("folder", 15.0, mix(t.dim, t.accent, here)).flex_none())
      .child(div().flex_1().min_w_0().truncate().child(name.to_string()))
      .children(close)
  }

  fn close_button(&mut self, id: u64, shown: f32, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let close_name = format!("close:{id}");
    let (close_hover, _) = hp(self, &close_name);
    interactive_in(
      &format!("tab:{id}"),
      &close_name,
      div()
        .id(SharedString::from(close_name.clone()))
        .flex_none()
        .size(px(22.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.row.opacity(close_hover))
        .opacity(shown.max(close_hover).clamp(0.0, 1.0)),
      cx,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
      cx.stop_propagation();
      if let Some(at) = this.tabs.all.iter().position(|t| t.id == id) {
        this.close_tab(at, window, cx);
      }
    }))
    .child(icon("close", 12.0, mix(t.dim, t.text, close_hover)))
    .into_any_element()
  }

  /// How a tab looks for being carried: lifted, a little lower, and fading
  /// once it is pulled off the bar.
  fn carried(&mut self, id: u64) -> Carried {
    let k = key(id);
    let grab = self.tabs.grab.as_ref().filter(|g| g.moved && g.id == id);
    let (torn, down) = grab.map_or((false, 0.0), |g| {
      (
        g.torn() || g.over.is_some(),
        rubber_band(f32::from(g.at.y - g.from.y), 8.0),
      )
    });
    let held = f32::from(u8::from(grab.is_some()));
    Carried {
      lift: self.m.spring(k.join(":lift"), held, SpringCfg::SNAPPY),
      gone: self.m.spring(
        k.join(":torn"),
        f32::from(u8::from(torn)),
        SpringCfg::SNAPPY,
      ),
      down: self.m.px(k.join(":down"), down, SpringCfg::SNAPPY),
    }
  }

  /// Files held over a tab open it; the middle button closes it.
  fn tab_hears(
    body: gpui::Stateful<gpui::Div>,
    id: u64,
    cx: &Context<Self>,
  ) -> gpui::Stateful<gpui::Div> {
    body
      .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<Dragged>, _, cx| {
        if e.bounds.contains(&e.event.position) {
          this.hold_over(id, cx);
        }
      }))
      .on_drag_move(
        cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
          if e.bounds.contains(&e.event.position) {
            this.hold_over(id, cx);
          }
        }),
      )
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |this, _, window, cx| {
          if let Some(at) = this.tabs.all.iter().position(|t| t.id == id) {
            this.close_tab(at, window, cx);
          }
        }),
      )
  }

  fn tab(&mut self, at: usize, width: f32, scroll: f32, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let shown = at == self.tabs.at;
    let id = self.tabs.all[at].id;
    let path = if shown {
      self.path.clone()
    } else {
      self.tabs.all[at].path.clone()
    };
    let name = format!("tab:{id}");
    let (hover, press) = hp(self, &name);
    let k = key(id);
    let carried = self
      .tabs
      .grab
      .as_ref()
      .is_some_and(|g| g.moved && g.id == id);
    // Where the pointer has it, or its place.
    let to = carried.then(|| self.m.value(k)).flatten();
    let to = to.unwrap_or(self.slot(at) as f32 * (width + GAP));
    let x = self.m.px(k, to, SpringCfg::DEFAULT) - scroll;
    let wide = self.m.px(k.join(":w"), width, SpringCfg::DEFAULT);
    // The first ones are there with the window.
    let from = f32::from(u8::from(id < self.tabs.first));
    let p = self
      .m
      .spring_from(k.join(":in"), from, 1.0, SpringCfg::DEFAULT);
    let here = self.m.spring(
      k.join(":here"),
      f32::from(u8::from(shown)),
      SpringCfg::SNAPPY,
    );
    let close = Some(self.close_button(id, here.max(hover), cx));
    let face = self.tab_face(&title(&path), here.max(hover * 0.6), close);
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == path) && !shown;
    let Carried { lift, gone, down } = self.carried(id);
    let body = interactive(
      &name,
      div()
        .id(SharedString::from(name.clone()))
        .size_full()
        .rounded(px(8.))
        .occlude()
        .bg(if aimed {
          t.selected
        } else {
          mix(
            t.hover.opacity(hover * (1.0 - here)),
            t.raised,
            lift.clamp(0.0, 1.0),
          )
        })
        .when(lift > 0.01, |d| {
          d.shadow(vec![look::shadow(t.shadow, 0.5 * lift)])
        }),
      cx,
    );
    let body = Self::tab_hears(Self::takes(body, &path, None, cx), id, cx)
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| this.take_tab(id, e.position)),
      )
      .on_click(on_press(cx, move |this, cx| {
        if std::mem::take(&mut this.tabs.carried) {
          return;
        }
        if let Some(at) = this.tabs.all.iter().position(|t| t.id == id) {
          this.press_tab(at, cx);
        }
      }))
      .on_scroll(cx.listener(|this, e, _, cx| this.scroll_tabs(e, cx)))
      .child(face);
    layer(
      div()
        .absolute()
        .left(px(x.round()))
        .top(px((BAR - TALL) / 2.0))
        .w(px(wide.round()))
        .h(px(TALL))
        .child(body),
    )
    .offset(
      x - x.round(),
      self.m.px(k.join(":down"), down, SpringCfg::SNAPPY),
    )
    .scale((0.9 + 0.1 * p) * press_scale(press, 0.03) * (1.0 + 0.03 * lift - 0.06 * gone))
    .opacity((p * (1.0 - 0.5 * gone)).clamp(0.0, 1.0))
    .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn tabs_shrink_to_a_point_and_scroll_then() {
    let few = share(2, 900.0);
    assert!((few.width - WIDEST).abs() < 0.1 && few.most < 0.1);
    let some = share(6, 900.0);
    assert!(some.width < WIDEST && some.most < 0.1 && some.view <= 900.0);
    let many = share(30, 900.0);
    assert!((many.width - NARROWEST).abs() < 0.1);
    assert!((many.view - 900.0).abs() < 0.1 && many.most > 2000.0);
    // Not even room for one.
    assert!(share(3, 10.0).view >= NARROWEST);
  }

  #[test]
  fn the_shown_tab_is_scrolled_into_view() {
    let s = share(30, 900.0);
    let step = s.width + GAP;
    for (at, now) in [(0, 500.0), (12, 0.0), (29, 0.0), (3, s.most)] {
      let to = scrolled_to(s, at, now);
      let x = at as f32 * step - to;
      assert!(x >= 0.0 && x + s.width <= s.view, "{at}: {x}");
      assert!((0.0..=s.most).contains(&to));
    }
    let there = scrolled_to(s, 5, 300.0);
    assert!((scrolled_to(s, 5, there) - there).abs() < 0.1, "at rest");
  }
}
