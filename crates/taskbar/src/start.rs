//! The Start menu: all apps with a search on the left, those the user put
//! there on the right, and the ways to end the session below them.

use gpui::{
  AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
  MouseButton, MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _,
  Styled as _, Window, div, img, point, px,
};
use lithe::text_field::{Down, TextField, TextFieldEvent, Up};
use lithe::widgets::icon;
use lithe::{hp, interactive, layer, mix, press_scale, scroll_area, swap_style};
use look::{Contents, Mark, MenuHost as _, MenuItem, Theme};

use crate::apps::{App, Line, found, is_file, lines, seen};
use crate::bar::{Do, START, View};
use crate::draw::{NAME, SMALL};
use crate::panel::{INNER, LINE, Row, row, ruled};
use crate::state::{ICON, State, ours};
use crate::sys::{self, End, Panel};

const FIND: f32 = 48.0;
const LIST: f32 = 409.0;
const HEAD: f32 = 40.0;
/// So that both columns are as tall.
pub const GRID: f32 = FIND + LIST - HEAD - LINE - crate::panel::RULE;
const ITEM: f32 = 38.0;
const LETTER: f32 = 28.0;

/// What is typed, and which of what it finds the keyboard is at.
pub struct Search {
  pub field: Entity<TextField>,
  at: Option<usize>,
}

impl Search {
  pub fn new(window: &mut Window, cx: &mut Context<View>) -> Self {
    let style = Theme::of(window.appearance()).search();
    let field = cx.new(|cx| TextField::new(style, window, cx).placeholder("Search apps"));
    cx.subscribe_in(
      &field,
      window,
      |v: &mut View, _, event, _, cx| match event {
        TextFieldEvent::Changed => {
          let typed = !v.search.field.read(cx).text().trim().is_empty();
          v.search.at = typed.then_some(0);
          v.listed.set_offset(gpui::Point::default());
          cx.notify();
        }
        TextFieldEvent::Submitted => v.start_found(cx),
      },
    )
    .detach();
    Self { field, at: None }
  }
}

impl View {
  /// As it is when it opens: nothing typed, and ready for that.
  pub(crate) fn fresh_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let style = Theme::of(window.appearance()).search();
    self.search.at = None;
    self.ending = false;
    self.pins.fresh();
    self.listed.set_offset(gpui::Point::default());
    self.search.field.update(cx, |f, cx| {
      f.set_style(style, cx);
      f.set_text("", cx);
      window.focus(&gpui::Focusable::focus_handle(f, cx), cx);
    });
    self.state.update(cx, State::list_apps);
  }

  fn typed(&self, cx: &Context<Self>) -> String {
    self.search.field.read(cx).text().to_string()
  }

  /// Enter: the one the keyboard is at.
  fn start_found(&mut self, cx: &mut Context<Self>) {
    let typed = self.typed(cx);
    let s = self.state.read(cx);
    let app = self
      .search
      .at
      .and_then(|at| found(&s.apps, &typed).get(at).map(|a| a.id.clone()));
    if let Some(id) = app {
      self.start_app(&id, cx);
    }
  }

  pub(crate) fn start_app(&mut self, id: &str, cx: &mut Context<Self>) {
    self.set_panel(None, cx);
    self.state.update(cx, |s, cx| s.start(id, cx));
  }

  /// The arrows go through the list while the field has the keyboard.
  fn step(&mut self, by: i32, cx: &mut Context<Self>) {
    let typed = self.typed(cx);
    let s = self.state.read(cx);
    let all = found(&s.apps, &typed);
    if all.is_empty() {
      return;
    }
    let at = self.search.at.map_or(0, |at| at as i32 + by);
    let at = at.clamp(0, all.len() as i32 - 1) as usize;
    // It is brought into view.
    let (mut top, mut left) = (0.0, at + 1);
    for line in lines(&all, typed.trim().is_empty()) {
      if matches!(line, Line::App(_)) {
        left -= 1;
        if left == 0 {
          break;
        }
      }
      top += height(&line);
    }
    let now = -f32::from(self.listed.offset().y);
    let to = now.clamp(top + ITEM - LIST, top.max(0.0));
    if (to - now).abs() > 0.5 {
      self.listed.set_offset(point(px(0.), px(-to.max(0.0))));
    }
    self.search.at = Some(at);
    cx.notify();
  }

  pub(crate) fn app_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let typed = self.typed(cx);
    let all = self.state.read(cx).apps.clone();
    let field = div()
      .h(px(34.))
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(8.))
      .rounded(px(9.))
      .bg(t.field)
      .capture_action(cx.listener(|v, _: &Up, _, cx| {
        cx.stop_propagation();
        v.step(-1, cx);
      }))
      .capture_action(cx.listener(|v, _: &Down, _, cx| {
        cx.stop_propagation();
        v.step(1, cx);
      }))
      .child(icon("search", 16.0, t.dim))
      .child(div().flex_1().min_w_0().child(self.search.field.clone()));
    let found = found(&all, &typed);
    let list = if found.is_empty() {
      let words = match (all.is_empty(), self.state.read(cx).listed) {
        (true, false) => "",
        (true, true) => "Windows didn't tell which apps there are",
        _ => "No app is called that",
      };
      let words = div().pt(px(40.)).w_full().text_center().child(words);
      words.text_color(t.dim).into_any_element()
    } else {
      self.list(&found, typed.trim().is_empty(), t, cx)
    };
    let list = div().w(px(INNER)).h(px(LIST)).child(list);
    vec![
      row("find", FIND, field.into_any_element()),
      row("apps", LIST, list.into_any_element()),
    ]
  }

  /// Only those that are seen are drawn: there are hundreds.
  fn list(&mut self, all: &[&App], letters: bool, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let lines = lines(all, letters);
    let heights: Vec<f32> = lines.iter().map(height).collect();
    let down = -f32::from(self.listed.offset().y);
    let (some, above, below) = seen(&heights, down, LIST);
    let mut at = lines[..some.start]
      .iter()
      .filter(|l| matches!(l, Line::App(_)))
      .count();
    let shown = lines[some.clone()].iter().filter_map(|l| match l {
      Line::App(app) => Some(app.id.clone()),
      Line::Letter(_) => None,
    });
    let shown: Vec<_> = shown.collect();
    self.state.update(cx, |s, _| s.look_for(&shown));
    let space = |h: f32| div().flex_none().h(px(h));
    let mut rows = vec![space(above).into_any_element()];
    for line in &lines[some] {
      rows.push(match line {
        Line::Letter(c) => div()
          .flex_none()
          .h(px(LETTER))
          .px(px(10.))
          .pt(px(8.))
          .text_color(t.faint)
          .child(c.to_string())
          .into_any_element(),
        Line::App(app) => {
          at += 1;
          self.item(app, self.search.at == Some(at - 1), t, cx)
        }
      });
    }
    rows.push(space(below).into_any_element());
    let rows = div().w(px(INNER)).flex().flex_col().children(rows);
    let (handle, rails, style) = (self.listed.clone(), self.rails.clone(), t.bars());
    scroll_area(self, "apps", &handle, &rails, &style, cx, rows)
  }

  pub(crate) fn picture(&self, id: &str, side: f32, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let known = self.state.read(cx).known.get(id);
    let picture = known.and_then(|k| k.icon.at(side, self.monitor.scale));
    let picture = picture.map_or_else(
      || icon("program", side * 0.75, t.faint).into_any_element(),
      |p| img(p).size(px(side)).into_any_element(),
    );
    // As much room before it is known.
    let room = div().flex_none().size(px(side));
    let room = room.flex().items_center().justify_center();
    room.child(picture).into_any_element()
  }

  fn item(&mut self, app: &App, is: bool, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let key = format!("start:app:{}", app.id);
    let (hover, press) = hp(self, &key);
    let lit = if is { 1.0 } else { hover.clamp(0.0, 1.0) };
    let content = div()
      .size_full()
      .px(px(10.))
      .flex()
      .items_center()
      .gap(px(12.))
      .text_size(px(NAME))
      .child(self.picture(&app.id, ICON, t, cx))
      .child(div().flex_1().min_w_0().truncate().child(app.name.clone()))
      .children(app.ours().then(|| {
        let whose = div().text_size(px(SMALL)).text_color(t.faint);
        whose.child("Winoxide")
      }));
    let (id, right) = (app.id.clone(), app.clone());
    let held = app.id.clone();
    let el = div()
      .id(SharedString::from(key.clone()))
      .flex_none()
      .w(px(INNER))
      .h(px(ITEM))
      .rounded(px(8.))
      .bg(t.row.opacity(lit))
      .child(layer(content).scale(press_scale(press, 0.02)))
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |v, e: &MouseDownEvent, _, cx| v.take_app(&held, e.position, cx)),
      )
      .on_click(cx.listener(move |v, _, _, cx| {
        if !std::mem::take(&mut v.landed) {
          v.start_app(&id, cx);
        }
      }))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |v, e: &MouseDownEvent, window, cx| {
          cx.stop_propagation();
          v.start_menu(&right, e.position, window, cx);
        }),
      );
    interactive(&key, el, cx).into_any_element()
  }

  pub(crate) fn pinned_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<Row> {
    let head = div().h(px(HEAD)).pl(px(10.)).flex().items_center();
    let head = head.text_size(px(NAME + 2.0)).child("Pinned");
    let grid = self.pinned_grid(t, cx);
    vec![
      row("pinned", HEAD, head.into_any_element()),
      row("cells", GRID, grid),
      ruled("start.end", LINE, self.endings(t, cx), t),
    ]
  }

  /// Windows' own Start, and the power button, which becomes the ways to end
  /// the session: none of them is one slip away.
  fn endings(&mut self, t: &Theme, cx: &Context<Self>) -> AnyElement {
    let reduced = self.m.reduced();
    let layers = self.m.swap("ending", u64::from(self.ending));
    let mut drawn = Vec::new();
    for l in layers {
      let style = swap_style(l, reduced);
      let mut row = div().absolute().inset_0().flex().items_center();
      if l.id == 0 {
        let windows = self.word("start:windows", "Windows' own Start", t, cx, |v, _, cx| {
          v.leave_for(|| sys::open_panel(Panel::Start), cx);
        });
        let (hover, press) = hp(self, "start:power");
        let sign = icon("power", 16.0, mix(t.dim, t.text, hover));
        let power = div()
          .id("start:power")
          .size(px(30.))
          .rounded(px(8.))
          .flex()
          .items_center()
          .justify_center()
          .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
          .child(layer(sign).scale(press_scale(press, 0.12)))
          .on_click(cx.listener(|v, _, _, cx| {
            v.ending = true;
            v.state.update(cx, |_, cx| State::learn_power(cx));
            cx.notify();
          }));
        let power = interactive("start:power", power, cx);
        row = row.child(windows).child(div().flex_1()).child(power);
      } else {
        let hibernate = self.state.read(cx).can_hibernate;
        // Six ways fit beside the close button only closer together.
        let side = if hibernate { 4.0 } else { 8.0 };
        let all = [
          ("start:lock", "Lock", End::Lock),
          ("start:out", "Sign out", End::SignOut),
          ("start:sleep", "Sleep", End::Sleep),
          ("start:hibernate", "Hibernate", End::Hibernate),
          ("start:restart", "Restart", End::Restart),
          ("start:down", "Shut down", End::ShutDown),
        ];
        for (key, name, how) in all
          .into_iter()
          .filter(|e| e.2 != End::Hibernate || hibernate)
        {
          row = row.child(self.word_in(key, name, side, t, cx, move |v, _, cx| {
            v.set_panel(None, cx);
            v.state.update(cx, |s, cx| s.end_session(how, cx));
          }));
        }
        let (hover, press) = hp(self, "start:stay");
        let sign = icon("close", 12.0, mix(t.dim, t.text, hover));
        let stay = div()
          .id("start:stay")
          .size(px(26.))
          .rounded(px(8.))
          .flex()
          .items_center()
          .justify_center()
          .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
          .child(layer(sign).scale(press_scale(press, 0.12)))
          .on_click(cx.listener(|v, _, _, cx| {
            v.ending = false;
            cx.notify();
          }));
        let stay = interactive("start:stay", stay, cx);
        row = row.child(div().flex_1()).child(stay);
      }
      let way = if l.id == 0 { -1.0 } else { 1.0 };
      let off = if reduced {
        0.0
      } else {
        way * (1.0 - l.presence) * 12.0
      };
      let el = layer(row).opacity(style.opacity).blur(style.blur * 0.4);
      drawn.push(el.offset(off, 0.0));
    }
    div()
      .relative()
      .w(px(INNER))
      .h(px(LINE))
      .children(drawn)
      .into_any_element()
  }

  fn word(
    &mut self,
    key: &'static str,
    name: &'static str,
    t: &Theme,
    cx: &Context<Self>,
    act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
  ) -> AnyElement {
    self.word_in(key, name, 8.0, t, cx, act)
  }

  /// The same, with as much room on its sides as is given.
  fn word_in(
    &mut self,
    key: &'static str,
    name: &'static str,
    side: f32,
    t: &Theme,
    cx: &Context<Self>,
    act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
  ) -> AnyElement {
    let (hover, press) = hp(self, key);
    let button = div()
      .id(key)
      .h(px(28.))
      .px(px(side))
      .rounded(px(7.))
      .flex()
      .items_center()
      .text_size(px(SMALL))
      .text_color(mix(t.dim, t.text, hover))
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(layer(div().child(name)).scale(press_scale(press, 0.05)))
      .on_click(cx.listener(move |v, _, window, cx| act(v, window, cx)));
    interactive(key, button, cx).into_any_element()
  }

  /// What can be done with an app in Start.
  pub(crate) fn start_menu(
    &mut self,
    app: &App,
    at: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let app = app.clone();
    let (name, program) = (app.window(), app.program.clone());
    self.with_jumps(name, program, window, cx, move |v, jumps, window, cx| {
      let s = v.state.read(cx);
      let (id, name) = (app.id.clone(), app.window());
      let mut rows = v.jump_rows(&app.window(), jumps, cx);
      let apart = !rows.is_empty();
      let open = MenuItem::new("window", "Open", Do::Start(id.clone()));
      rows.push(if apart { open.apart() } else { open });
      let ours = ours(&id).is_some();
      if !app.program.is_empty() && !ours {
        let admin = MenuItem::new("", "Run as administrator", Do::Admin(id.clone()));
        rows.push(MenuItem {
          mark: Mark::None,
          ..admin
        });
      }
      let here = s.board.has(&id);
      let folders = v.folder_rows(&id, cx);
      let on_bar = s.pins.iter().any(|p| p.app == name);
      let row = |on: bool, words: [&'static str; 2], act| {
        let (glyph, label) = if on {
          ("unpin", words[1])
        } else {
          ("pin", words[0])
        };
        MenuItem::new(glyph, label, act)
      };
      let words = ["Pin to Start", "Unpin from Start"];
      rows.push(row(here, words, Do::Starter(id, !here)).apart());
      rows.extend(folders);
      // The bar is for programs: what else is in Start has no windows.
      if !(is_file(&app.id) && app.program.is_empty()) {
        let words = ["Pin to the taskbar", "Unpin from the taskbar"];
        rows.push(row(on_bar, words, Do::PinApp(name, app.program, !on_bar)));
      }
      v.asked = None;
      let contents = Contents {
        strip: Vec::new(),
        rows,
      };
      v.menus().open(at, contents, 0);
      window.focus(&v.focus, cx);
      cx.notify();
    });
  }

  /// Other folders for an app that is in Start, and out of its own.
  fn folder_rows(&self, app: &str, cx: &Context<Self>) -> Vec<MenuItem<Do>> {
    let board = &self.state.read(cx).board;
    if !board.has(app) {
      return Vec::new();
    }
    let is = board.around(app);
    let plain = |label: String, act| MenuItem {
      mark: Mark::None,
      ..MenuItem::new("", label, act)
    };
    let others = board.folders().filter(|f| Some(f.id) != is);
    let others = others.map(|f| plain(f.name.clone(), Do::Into(app.into(), Some(f.id))));
    let others: Vec<_> = others.collect();
    let mut rows = Vec::new();
    if !others.is_empty() {
      rows.push(MenuItem::leading("Put into", others));
    }
    if is.is_some() {
      rows.push(plain(
        "Take out of the folder".into(),
        Do::Into(app.into(), None),
      ));
    }
    rows
  }

  /// The keyboard is for the search again, if Start is open.
  pub(crate) fn search_again(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let open = self.panel == Some(START);
    if open {
      let focus = gpui::Focusable::focus_handle(self.search.field.read(cx), cx);
      window.focus(&focus, cx);
    }
    open
  }

  /// Start is open here.
  pub(crate) fn starts(&self) -> bool {
    self.panel == Some(START)
  }

  /// A click on Start: ours, or Windows' own, as the user wants it.
  pub(crate) fn toggle_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.state.read(cx).theirs {
      return Self::aside(cx, || sys::open_panel(Panel::Start));
    }
    self.toggle_panel(START, window, cx);
    if self.panel == Some(START) {
      self.fresh_start(window, cx);
    }
  }
}

fn height(line: &Line) -> f32 {
  match line {
    Line::Letter(_) => LETTER,
    Line::App(_) => ITEM,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::panel::{INSET, RULE};

  #[test]
  fn both_columns_are_as_tall_and_fit() {
    let left = FIND + LIST;
    let right = HEAD + GRID + RULE + LINE;
    assert!((left - right).abs() < 0.01);
    assert!(left + INSET * 2.0 < 480.0);
  }
}
