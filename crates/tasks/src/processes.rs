//! The process list: grouped, heat-tinted, still under the pointer.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
  ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, img,
  prelude::FluentBuilder as _, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, scroll_area};
use look::{Face, Tone};
use tasks_core::format;
use tasks_core::tree::{self, Column, Kind, Row, Usage};

use crate::app::{Ending, Fold, Tasks, on_press};

pub const ROW: f32 = 32.0;
const CELL: f32 = 92.0;
const HEAD: f32 = 50.0;

const COLUMNS: [(Column, &str); 4] = [
  (Column::Cpu, "CPU"),
  (Column::Memory, "Memory"),
  (Column::Io, "I/O"),
  (Column::Gpu, "GPU"),
];

/// How hot each figure is, 0 to 1. A process needs far less than the whole
/// machine to stand out, so each scale tops out where one is clearly heavy.
fn loads(u: Usage, total_memory: u64) -> [f32; 4] {
  [
    u.cpu / 50.0,
    (u.memory as f64 / (total_memory.max(1) as f64 * 0.25)) as f32,
    u.io / 100e6,
    u.gpu / 80.0,
  ]
}

fn figures(u: Usage) -> [String; 4] {
  [
    format::percent(u.cpu),
    format::bytes(u.memory),
    format::rate(u.io),
    format::percent(u.gpu),
  ]
}

/// What a line shows.
struct Line {
  key: String,
  name: SharedString,
  detail: SharedString,
  picture: Option<String>,
  usage: Usage,
  inset: f32,
  /// Whether it can unfold, and has.
  fold: Option<bool>,
  hung: bool,
  suspended: bool,
}

impl Tasks {
  pub fn processes(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let chosen = self.chosen;
    let armed = chosen.is_some_and(|c| self.is_armed(c));
    let ending = chosen.map(|c| self.ending(c));
    let (glyph, label) = match ending {
      Some(Ending::Shell(_)) => ("restart", "Restart"),
      Some(Ending::Us) if armed => ("end", "This is Winoxide. Quit it?"),
      _ if armed => ("end", "Windows may need this. End anyway?"),
      _ => ("end", "End task"),
    };
    let tone = if armed { Tone::Danger } else { Tone::Quiet };
    let end = look::button(
      self,
      &self.theme.clone(),
      "end",
      Face {
        glyph: Some(glyph),
        label,
        tone,
        enabled: chosen.is_some(),
      },
      cx,
      move |this, cx| {
        if let Some(c) = chosen {
          this.end(c, cx);
        }
      },
    );
    let note = if let Some(held) = self.held.as_ref().filter(|_| !self.rows.is_empty()) {
      held.says()
    } else if self.holds_order() && self.sort.column != Column::Name {
      "Order held while you point".into()
    } else {
      String::new()
    };
    let run = self.run_button(cx);
    let end = div().flex().gap(px(8.)).child(run).child(end);
    let heading = self.heading("Processes", note.into(), Some(end.into_any_element()));
    let head = self.column_heads(cx);
    let list = self.list(cx);
    div()
      .size_full()
      .flex()
      .flex_col()
      .child(heading)
      .child(head)
      .child(
        div()
          .id("over-list")
          .relative()
          .flex_1()
          .min_h_0()
          .on_hover(cx.listener(|this, over: &bool, _, cx| this.hover_list(*over, cx)))
          .on_mouse_down(MouseButton::Right, cx.listener(Self::list_asked))
          .child(list),
      )
      .into_any_element()
  }

  fn list_asked(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    self.ask_list(e.position, cx);
  }

  fn column_heads(&mut self, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let (cpu, memory) = self
      .snapshot
      .as_ref()
      .map_or((0.0, 0.0), |s| (s.cpu, s.memory.percent()));
    let gpu = self
      .counters
      .gpus
      .iter()
      .map(|g| g.busy)
      .fold(0.0, f32::max);
    let io = self
      .snapshot
      .as_ref()
      .map_or(0.0, |s| s.procs.iter().map(|p| p.io).sum());
    let totals = [
      (format::percent(cpu), cpu / 100.0),
      (format::percent(memory), memory / 100.0),
      (format::rate(io), io / 1e9),
      (format::percent(gpu), gpu / 100.0),
    ];
    let mut head = div()
      .flex_none()
      .h(px(HEAD))
      .flex()
      .border_b_1()
      .border_color(t.line)
      .on_mouse_down(MouseButton::Right, cx.listener(Self::list_asked))
      .child(self.head("Name", Column::Name, None, cx));
    for ((column, name), total) in COLUMNS.into_iter().zip(totals) {
      head = head.child(self.head(name, column, Some(total), cx));
    }
    head
  }

  fn head(
    &mut self,
    name: &'static str,
    column: Column,
    total: Option<(String, f32)>,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key = format!("head:{name}");
    let (hover, _) = hp(self, &key);
    let sorted = self.sort.column == column;
    let shown = self.m.spring(
      Key::new("sorted:").join(name),
      f32::from(u8::from(sorted)),
      SpringCfg::SNAPPY,
    );
    let turn = self.m.spring(
      Key::new("turn:").join(name),
      if sorted && self.sort.descending {
        0.5
      } else {
        0.0
      },
      SpringCfg::DEFAULT,
    );
    let arrow = icon("arrow", 12.0, t.accent.opacity(shown.clamp(0.0, 1.0))).with_transformation(
      gpui::Transformation::rotate(gpui::percentage(turn.clamp(0.0, 1.0))),
    );
    let numeric = total.is_some();
    let (figure, load) = total.unwrap_or_default();
    let label = div()
      .flex()
      .items_center()
      .gap(px(3.))
      .text_size(px(12.))
      .text_color(t.dim)
      // Beside a figure the arrow comes first: the name keeps the edge.
      .map(|d| {
        if numeric {
          d.child(arrow).child(name)
        } else {
          d.child(name).child(arrow)
        }
      });
    interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .relative()
        .h_full()
        .px(px(10.))
        .flex()
        .flex_col()
        .justify_center()
        .bg(t.heat(load)),
      cx,
    )
    .when(numeric, |d| d.flex_none().w(px(CELL)).items_end())
    .when(!numeric, |d| {
      d.flex_1().min_w_0().pl(px(20.)).pb(px(6.)).justify_end()
    })
    .on_click(on_press(cx, move |this, cx| this.sort_by(column, cx)))
    .child(div().absolute().inset_0().bg(t.hover.opacity(hover)))
    .when(numeric, |d| d.child(div().text_size(px(15.)).child(figure)))
    .child(label)
    .into_any_element()
  }

  fn list(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    let unfolding = self.unfolding();
    let rows = self.drawn_rows(&unfolding);
    if rows.is_empty() {
      let text = if self.snapshot.is_none() {
        String::new()
      } else if let Some(held) = &self.held {
        held.says()
      } else {
        format!("No process matches “{}”", self.query)
      };
      return div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.dim)
        .child(text)
        .into_any_element();
    }
    let view = f32::from(self.list.bounds().size.height).max(720.0);
    let scrolled = -f32::from(self.list.offset().y);
    let (places, height) = tree::places(&rows, ROW, |row| {
      let fold = match row {
        Row::Section(k) => Some(Fold::Section(k)),
        Row::Group(g) => self.groups.get(g).map(|g| Fold::Group(g.id)),
        Row::Member(..) => None,
      };
      fold.and_then(|f| unfolding.get(&f).copied()).unwrap_or(1.0)
    });
    let mut content = div().relative().w_full().h(px(height + 12.0));
    let chosen = self.chosen.and_then(|c| {
      places
        .iter()
        .find(|p| p.y < p.end && self.chosen_at(p.row) == Some(c))
        .map(|p| (self.row_key(p.row), p.y))
    });
    let seen = (scrolled - 4.0 * ROW)..(scrolled + view + 4.0 * ROW);
    let near = places
      .into_iter()
      .filter(|p| seen.contains(&p.y) && p.y < p.end);
    let before = self.before.take().unwrap_or_default();
    self.drawn.clear();
    for (i, p) in near.enumerate() {
      let (row, y) = (p.row, p.y);
      let el = match row {
        Row::Section(kind) => self.section(kind, cx),
        _ => match self.line(row) {
          Some(line) => self.process(row, line, cx),
          None => continue,
        },
      };
      // From where it was before the sort to where it is now, whatever folds
      // meanwhile: only the way that is left is on a spring.
      let way = self.row_key(row);
      if let Some(was) = before.get(&way) {
        self.m.set(way, was - y);
      }
      let at = y + self.m.px(way, 0.0, SpringCfg::DEFAULT);
      self.drawn.insert(way, at);
      let el = if self.arriving() {
        self.wave_in(i, el)
      } else {
        el
      };
      content = content.child(look::uncover(el, at, ROW, p.end));
    }
    // The mark slides when another line is chosen, and rides on its line
    // when that moves.
    let mark = chosen.map(|(key, y)| self.drawn.get(&key).copied().unwrap_or(y));
    let slides = self.slides();
    content = content.children(look::marker(self, &t, mark, ROW, slides));
    let (handle, bars, style) = (self.list.clone(), self.bars.clone(), t.bars());
    scroll_area(self, "processes", &handle, &bars, &style, cx, content)
  }

  /// Lets a line come in after those above it, on a page just opened.
  pub fn wave_in(&mut self, i: usize, el: AnyElement) -> AnyElement {
    let wave = std::mem::take(&mut self.wave);
    let el = wave.carry(self, i, el);
    self.wave = wave;
    el
  }

  /// A row's identity for motion: the process, not the place.
  fn row_key(&self, row: Row) -> Key {
    match row {
      Row::Section(k) => Key::new("row:").join(k.title()),
      _ => self.chosen_at(row).map_or(Key::new("row:?"), |c| {
        let kind = if c.whole { "row:app" } else { "row:one" };
        Key::from((kind, c.id.pid as usize))
      }),
    }
  }

  fn section(&mut self, kind: Kind, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = format!("section:{}", kind.title());
    let (hover, _) = hp(self, &key);
    let turn = self.chevron(&key, !self.closed.contains(&kind));
    // A search counts what it found; a folded section, what it holds.
    let searching = !self.query.trim().is_empty();
    let count = if searching {
      let found = |r: &&Row| matches!(r, Row::Group(g) if self.groups[*g].kind == kind);
      self.rows.iter().filter(found).count()
    } else {
      self.groups.iter().filter(|g| g.kind == kind).count()
    };
    interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h(px(ROW))
        .pl(px(14.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(lithe::mix(t.dim, t.text, hover)),
      cx,
    )
    .on_click(on_press(cx, move |this, cx| {
      this.fold(Row::Section(kind), cx);
    }))
    .child(turn)
    .child(
      div()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(kind.title()),
    )
    .child(div().text_color(t.faint).child(count.to_string()))
    .into_any_element()
  }

  fn chevron(&mut self, key: &str, open: bool) -> impl IntoElement + use<> {
    let turn = self.m.spring(
      Key::new("chevron:").join(key),
      if open { 0.25 } else { 0.0 },
      SpringCfg::SNAPPY,
    );
    icon("chevron", 14.0, self.theme.dim).with_transformation(gpui::Transformation::rotate(
      gpui::percentage(turn.clamp(0.0, 1.0)),
    ))
  }

  fn line(&self, row: Row) -> Option<Line> {
    match row {
      Row::Section(_) => None,
      Row::Group(g) => {
        let g = self.groups.get(g)?;
        let leader = g.leader()?;
        let many = g.members.len() > 1;
        Some(Line {
          key: format!("app:{}", g.id.pid),
          name: g.name.clone().into(),
          detail: if many {
            g.members.len().to_string().into()
          } else {
            leader.detail_beside(&g.name).to_string().into()
          },
          picture: leader.path.clone(),
          usage: g.usage,
          inset: 14.0,
          // Who has a file open is shown as it is.
          fold: (many && self.held.is_none()).then(|| self.open.contains(&g.id)),
          hung: g.hung(),
          suspended: g.suspended(),
        })
      }
      Row::Member(g, m) => {
        let m = self.groups.get(g)?.members.get(m)?;
        Some(Line {
          key: format!("one:{}", m.id.pid),
          name: m.name.clone().into(),
          detail: if m.detail.is_empty() {
            format!("PID {}", m.id.pid).into()
          } else {
            m.detail.clone().into()
          },
          picture: m.path.clone(),
          usage: m.usage,
          inset: 38.0,
          fold: None,
          hung: m.hung,
          suspended: m.suspended,
        })
      }
    }
  }

  /// The icon and the words of a line, and what unfolds it.
  fn name_cell(&mut self, row: Row, line: Line, cx: &Context<Self>) -> gpui::Div {
    let t = self.theme;
    let toggle = match line.fold {
      Some(open) => {
        let chevron = self.chevron(&line.key, open);
        div()
          .id(SharedString::from(format!("fold:{}", line.key)))
          .flex_none()
          .size(px(22.))
          .flex()
          .items_center()
          .justify_center()
          .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.fold(row, cx);
          }))
          .child(chevron)
          .into_any_element()
      }
      None => div().flex_none().size(px(22.)).into_any_element(),
    };
    let picture = line
      .picture
      .as_ref()
      .and_then(|p| self.icons.get(p))
      .map_or_else(
        || icon("program", 16.0, t.faint).into_any_element(),
        |i| img(i.clone()).size(px(16.)).into_any_element(),
      );
    let state = if line.hung {
      Some(("Not responding", t.danger))
    } else if line.suspended {
      Some(("Suspended", t.faint))
    } else {
      None
    };
    div()
      .flex_1()
      .min_w_0()
      .h_full()
      .pl(px(line.inset - 4.0))
      .pr(px(10.))
      .flex()
      .items_center()
      .gap(px(7.))
      .child(toggle)
      .child(div().flex_none().size(px(16.)).child(picture))
      .child(
        div()
          .flex_none()
          .max_w(gpui::relative(0.6))
          .truncate()
          .child(line.name),
      )
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .text_color(t.faint)
          .child(line.detail),
      )
      .children(state.map(|(text, color)| {
        div()
          .flex_none()
          .text_size(px(12.))
          .text_color(color)
          .child(text)
      }))
  }

  fn process(&mut self, row: Row, line: Line, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let chosen = self.chosen_at(row);
    let is_chosen = chosen.is_some() && chosen == self.chosen;
    let (hover, _) = hp(self, &line.key);
    let lit = self.m.spring(
      Key::new("lit:").join(&line.key),
      f32::from(u8::from(is_chosen)),
      SpringCfg::SNAPPY,
    );
    let total = self.snapshot.as_ref().map_or(0, |s| s.memory.total);
    let usage = line.usage;
    let key = line.key.clone();
    let name = self.name_cell(row, line, cx);
    let mut el = interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .relative()
        .h(px(ROW))
        .flex()
        .items_center(),
      cx,
    )
    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, window, cx| {
      this.choose(chosen);
      window.focus(&this.focus, cx);
      if e.click_count() == 2 {
        this.fold(row, cx);
      }
      cx.notify();
    }))
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
        cx.stop_propagation();
        if let Some(c) = chosen {
          this.ask(c, e.position, cx);
        }
      }),
    )
    .child(name);
    for (text, load) in figures(usage).into_iter().zip(loads(usage, total)) {
      let quiet = load < 0.002;
      el = el.child(
        div()
          .flex_none()
          .w(px(CELL))
          .h_full()
          .px(px(10.))
          .flex()
          .items_center()
          .justify_end()
          .bg(t.heat(load))
          .text_color(if quiet { t.faint } else { t.text })
          .child(text),
      );
    }
    // Over the cells too, so that the whole line answers.
    el.child(
      div()
        .absolute()
        .inset_0()
        .bg(look::row_fill(&t, lit, hover)),
    )
    .into_any_element()
  }
}
