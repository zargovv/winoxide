//! Tabs: folders side by side in one window. The one shown lives in
//! [`Explorer`]'s own fields; the others are parked here, with nothing
//! running for them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use files_core::Entry;
use files_core::order::Sort;
use files_core::selection::Selection;
use files_core::session::{Page, Place, Session};
use gpui::{
  AnyElement, App, AppContext as _, Bounds, Context, DragMoveEvent, ExternalPaths,
  InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
  ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
  WindowBounds, WindowControlArea, div, point, px, size,
};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{Key, SpringCfg, hp, interactive, interactive_in, layer, mix, press_scale};
use plugin::At;

use crate::app::{Explorer, SORT, on_press};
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
    }
  }
}

impl Tabs {
  pub fn len(&self) -> usize {
    self.all.len()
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
    // Another order than the last one would undo this one's.
    self.sort = tab.sort;
    self.enter(&tab.path, cx);
    self.back = tab.back;
    self.forward = tab.forward;
    if tab.entries.is_empty() {
      self.resume = Some((self.visit, -tab.scrolled.y));
    } else {
      self.entries = tab.entries;
      self.picked = tab.picked;
      self.refilter();
      self.list.set_offset(tab.scrolled);
      self.placed = Some((-f32::from(tab.scrolled.y), 0));
      self.arrived();
    }
    cx.notify();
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
        .position(|t| t.path == folder)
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
    if at >= self.tabs.all.len() {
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
    self.tabs.closed.push(tab);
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
    let room = f32::from(window.viewport_size().width) - LEFT - caption_width() - PLUS - GAP - FREE;
    let share = share(self.tabs.all.len(), room);
    let width = share.width;
    let shown = self.tabs.at;
    let seen = Some((self.tabs.all[shown].id, share));
    if self.tabs.seen != seen {
      self.tabs.seen = seen;
      self.tabs.scroll = scrolled_to(share, shown, self.tabs.scroll);
    }
    let scroll = self
      .m
      .px("tab-scroll", self.tabs.scroll, SpringCfg::DEFAULT);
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

    let x = self
      .m
      .px("tab-pill", shown as f32 * (width + GAP), SpringCfg::DEFAULT)
      - scroll;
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
    for at in 0..self.tabs.all.len() {
      strip = strip.child(self.tab(at, width, scroll, cx));
    }
    strip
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
    let x = self.m.px(k, at as f32 * (width + GAP), SpringCfg::DEFAULT) - scroll;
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
          t.hover.opacity(hover * (1.0 - here))
        }),
      cx,
    );
    let body = Self::takes(body, &path, None, cx)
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
      .on_click(on_press(cx, move |this, cx| {
        if let Some(at) = this.tabs.all.iter().position(|t| t.id == id) {
          this.press_tab(at, cx);
        }
      }))
      .on_scroll(cx.listener(|this, e, _, cx| this.scroll_tabs(e, cx)))
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |this, _, window, cx| {
          if let Some(at) = this.tabs.all.iter().position(|t| t.id == id) {
            this.close_tab(at, window, cx);
          }
        }),
      )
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
    .offset(x - x.round(), 0.0)
    .scale((0.9 + 0.1 * p) * press_scale(press, 0.03))
    .opacity(p.clamp(0.0, 1.0))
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
