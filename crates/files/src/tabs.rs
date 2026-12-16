//! Tabs: folders side by side in one window. The one shown lives in
//! [`Explorer`]'s own fields; the others are parked here, with nothing
//! running for them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use files_core::Entry;
use files_core::order::Sort;
use files_core::selection::Selection;
use gpui::{
  AnyElement, Context, DragMoveEvent, ExternalPaths, InteractiveElement as _, IntoElement,
  MouseButton, ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _,
  Styled as _, Task, Window, WindowControlArea, div, px,
};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale};

use crate::app::{Explorer, SORT, on_press};
use crate::drag::{Dragged, title};

const BAR: f32 = 42.0;
const TALL: f32 = 32.0;
const WIDEST: f32 = 220.0;
const NARROWEST: f32 = 64.0;
const GAP: f32 = 4.0;
const LEFT: f32 = 10.0;
const PLUS: f32 = 30.0;
/// How long files are held over a tab before it opens under them.
const HOLD: Duration = Duration::from_millis(600);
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
  closed: Vec<Tab>,
  gone: Vec<Gone>,
  /// The tab files are held over, until it opens.
  held: Option<(u64, Task<()>)>,
}

impl Default for Tabs {
  fn default() -> Self {
    Self {
      all: vec![Tab::at(0, PathBuf::new())],
      at: 0,
      next: 1,
      closed: Vec::new(),
      gone: Vec::new(),
      held: None,
    }
  }
}

impl Tabs {
  pub fn len(&self) -> usize {
    self.all.len()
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
    self.enter(tab.path, cx);
    self.back = tab.back;
    self.forward = tab.forward;
    if !tab.entries.is_empty() {
      self.entries = tab.entries;
      self.picked = tab.picked;
      self.refilter();
      self.list.set_offset(tab.scrolled);
      self.arrived();
    }
    cx.notify();
  }

  pub fn show_tab(&mut self, at: usize, cx: &mut Context<Self>) {
    if at != self.tabs.at && at < self.tabs.all.len() {
      self.park();
      self.unpark(at, cx);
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
    let count = self.tabs.all.len() as f32;
    let room = f32::from(window.viewport_size().width) - LEFT - caption_width() - PLUS - 24.0;
    let width = (room / count - GAP).clamp(NARROWEST, WIDEST).floor();
    let mut strip = div().absolute().inset_0();

    let shown = self.tabs.at;
    let x = self.m.px(
      "tab-pill",
      LEFT + shown as f32 * (width + GAP),
      SpringCfg::DEFAULT,
    );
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
            .left(px(gone.x.round()))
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
      strip = strip.child(self.tab(at, width, cx));
    }
    let plus_at = self
      .m
      .px("tab-plus", LEFT + count * (width + GAP), SpringCfg::DEFAULT);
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
      .child(strip)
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
    interactive(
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

  fn tab(&mut self, at: usize, width: f32, cx: &Context<Self>) -> AnyElement {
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
    let x = self
      .m
      .px(k, LEFT + at as f32 * (width + GAP), SpringCfg::DEFAULT);
    let wide = self.m.px(k.join(":w"), width, SpringCfg::DEFAULT);
    // The first one is there with the window.
    let from = f32::from(u8::from(id == 0));
    let p = self
      .m
      .spring_from(k.join(":in"), from, 1.0, SpringCfg::DEFAULT);
    let here = self.m.spring(
      k.join(":here"),
      f32::from(u8::from(shown)),
      SpringCfg::SNAPPY,
    );
    let close = (shown || width > 110.0).then(|| self.close_button(id, here.max(hover), cx));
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
          this.show_tab(at, cx);
        }
      }))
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
