//! Each resource as a card with its last minute, the chosen one large.

use std::fmt::Write as _;
use std::time::Duration;

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
  ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div,
  prelude::FluentBuilder as _, px,
};
use lithe::{SegmentedStyle, hp, interactive, layer, press_scale, scroll_area, segmented};
use tasks_core::format;
use tasks_core::history::{History, round_top};

use crate::app::{Resource, Tasks, on_press};
use crate::graph::{GraphStyle, graph};

/// Everything known about one resource.
struct Sheet {
  resource: Resource,
  title: String,
  /// What it is exactly: a model, a drive letter.
  model: String,
  now: String,
  history: History,
  /// The graph's top, and how it reads.
  full: f32,
  top: String,
  facts: Vec<(&'static str, String)>,
}

/// Between frames of the running graphs. A sample is a few pixels wide and
/// takes a second to pass: more frames than this can't be told from these.
const FRAME: Duration = Duration::from_millis(45);

impl Sheet {
  /// All it says, to be copied.
  fn text(&self) -> String {
    let mut out = format!("{} {}\n{}", self.title, self.now, self.model);
    for (name, value) in &self.facts {
      let _ = write!(out, "\n{name}: {value}");
    }
    out
  }
}

fn percent_sheet(
  resource: Resource,
  title: String,
  model: String,
  history: History,
  facts: Vec<(&'static str, String)>,
) -> Sheet {
  Sheet {
    resource,
    title,
    model,
    now: format::percent(history.latest()),
    history,
    full: 100.0,
    top: "100%".into(),
    facts,
  }
}

impl Tasks {
  fn cpu_sheet(&self) -> Sheet {
    let mut facts = Vec::new();
    if self.counters.cpu_mhz > 0.0 {
      facts.push((
        "Speed",
        format!("{:.2} GHz", self.counters.cpu_mhz / 1000.0),
      ));
    }
    if let Some(s) = &self.snapshot {
      let threads: u32 = s.procs.iter().map(|p| p.raw.threads).sum();
      let handles: u32 = s.procs.iter().map(|p| p.raw.handles).sum();
      facts.extend([
        ("Processes", s.procs.len().to_string()),
        ("Threads", threads.to_string()),
        ("Handles", handles.to_string()),
        ("Logical processors", s.cores.len().to_string()),
        ("Up time", format::uptime(s.uptime_secs)),
      ]);
    }
    percent_sheet(
      Resource::Cpu,
      "CPU".into(),
      self.machine.cpu_name.clone(),
      self.past.cpu.clone(),
      facts,
    )
  }

  fn memory_sheet(&self) -> Sheet {
    let m = self.snapshot.as_ref().map(|s| s.memory).unwrap_or_default();
    let mut sheet = percent_sheet(
      Resource::Memory,
      "Memory".into(),
      format!("{} in total", format::bytes(m.total)),
      self.past.memory.clone(),
      vec![
        ("In use", format::bytes(m.used())),
        ("Available", format::bytes(m.available)),
        ("Cached", format::bytes(m.cached)),
        (
          "Committed",
          format!(
            "{} of {}",
            format::bytes(m.committed),
            format::bytes(m.commit_limit)
          ),
        ),
        ("Paged pool", format::bytes(m.paged_pool)),
        ("Non-paged pool", format::bytes(m.nonpaged_pool)),
      ],
    );
    sheet.now = format!(
      "{} ({})",
      format::bytes(m.used()),
      format::percent(m.percent())
    );
    sheet
  }

  fn sheets(&self) -> Vec<Sheet> {
    let mut out = vec![self.cpu_sheet(), self.memory_sheet()];
    for d in &self.counters.disks {
      // Windows names them `0 C: D:`.
      let (number, letters) = d.name.split_once(' ').unwrap_or((&d.name, ""));
      out.push(percent_sheet(
        Resource::Disk(d.name.clone()),
        format!("Disk {number}"),
        letters.to_string(),
        self.past.disks.get(&d.name).cloned().unwrap_or_default(),
        vec![
          ("Read", format::rate(d.read)),
          ("Write", format::rate(d.write)),
        ],
      ));
    }
    for n in &self.counters.nets {
      let Some(history) = self.past.nets.get(&n.name) else {
        continue;
      };
      let full = round_top(history.peak());
      out.push(Sheet {
        resource: Resource::Net(n.name.clone()),
        title: "Network".into(),
        // Counters can't hold parentheses and write brackets instead.
        model: n.name.replace('[', "(").replace(']', ")"),
        now: format::bits(n.received + n.sent),
        history: history.clone(),
        full,
        top: format::bits(full),
        facts: vec![
          ("Receiving", format::bits(n.received)),
          ("Sending", format::bits(n.sent)),
        ],
      });
    }
    for (i, g) in self.counters.gpus.iter().enumerate() {
      let mut facts = vec![("Memory in use", format::bytes(g.memory_used))];
      if g.memory_total > 0 {
        facts.push(("Dedicated memory", format::bytes(g.memory_total)));
      }
      out.push(percent_sheet(
        Resource::Gpu(g.name.clone()),
        format!("GPU {i}"),
        g.name.clone(),
        self.past.gpus.get(&g.name).cloned().unwrap_or_default(),
        facts,
      ));
    }
    out
  }

  /// How far behind the latest sample a resource's graph is now.
  fn behind(&self, r: &Resource) -> f32 {
    if self.m.reduced() {
      return 0.0;
    }
    let counters = !matches!(r, Resource::Cpu | Resource::Memory);
    self.past.behind(counters)
  }

  /// Draws the next frame of the graphs while they run, and only then: they
  /// are only drawn while this page is.
  fn run_on(&mut self, cx: &mut Context<Self>) {
    let runs = self
      .behind(&Resource::Cpu)
      .max(self.behind(&Resource::Gpu(String::new())))
      > 0.0;
    if !runs || self.running.is_some() {
      return;
    }
    self.running = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(FRAME).await;
      let _ = this.update(cx, |this, cx| {
        this.running = None;
        cx.notify();
      });
    }));
  }

  /// A graph of a sheet as it is now. Its top glides when it changes, as
  /// that of a network does.
  fn curve(&mut self, s: &Sheet) -> Vec<(f32, f32)> {
    let key = lithe::Key::new("top:").join(&format!("{:?}", s.resource));
    // By ratio: rates run from thousands to billions.
    let top = self
      .m
      .spring(key, s.full.max(1.0).log2(), lithe::SpringCfg::DEFAULT);
    s.history.points(top.exp2(), self.behind(&s.resource))
  }

  pub fn performance(&mut self, cx: &mut Context<Self>) -> AnyElement {
    self.run_on(cx);
    let t = self.theme;
    let sheets = self.sheets();
    let mut cards = div().px(px(10.)).pb(px(12.)).flex().flex_col().gap(px(4.));
    for s in &sheets {
      cards = cards.child(self.card(s, cx));
    }
    let (handle, bars, style) = (self.cards.clone(), self.bars.clone(), t.bars());
    let cards = scroll_area(self, "cards", &handle, &bars, &style, cx, cards);
    let shown = sheets
      .iter()
      .find(|s| s.resource == self.resource)
      // An adapter may have been unplugged.
      .or(sheets.first());
    let sheet = shown.map(|s| self.sheet(s, cx));
    div()
      .size_full()
      .flex()
      .child(
        div()
          .relative()
          .flex_none()
          .w(px(250.))
          .h_full()
          .pt(px(14.))
          .child(cards),
      )
      .children(sheet)
      .into_any_element()
  }

  fn style(&self, small: bool) -> GraphStyle {
    let t = self.theme;
    GraphStyle {
      line: t.accent,
      area: t.accent.opacity(0.18),
      grid: if small { t.line.opacity(0.0) } else { t.line },
      width: if small { 1.25 } else { 1.75 },
    }
  }

  fn card(&mut self, s: &Sheet, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = format!("card:{:?}", s.resource);
    let (hover, press) = hp(self, &key);
    let chosen = s.resource == self.resource;
    let resource = s.resource.clone();
    let lit = self.m.spring(
      lithe::Key::new("lit:").join(&key),
      f32::from(u8::from(chosen)),
      lithe::SpringCfg::SNAPPY,
    );
    let asked = self.asked_about(&key);
    let body = look::row_fill(&t, lit, hover.max(asked));
    let points = self.curve(s);
    let (ask, about, text) = (key.clone(), s.resource.clone(), s.text());
    let card = interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h(px(64.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(8.))
        .bg(body),
      cx,
    )
    .on_click(on_press(cx, move |this, cx| {
      this.resource = resource.clone();
      cx.notify();
    }))
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &MouseDownEvent, _, cx| {
        this.ask_resource(ask.clone(), &about, text.clone(), e.position, cx);
      }),
    )
    .child(
      div()
        .flex_none()
        .w(px(70.))
        .h(px(42.))
        .rounded(px(5.))
        .overflow_hidden()
        .bg(t.field)
        .child(graph(points, self.style(true))),
    )
    .child(
      div()
        .flex_1()
        .min_w_0()
        .child(
          div()
            .flex()
            .gap(px(6.))
            .child(div().flex_none().child(s.title.clone()))
            .when(
              !matches!(s.resource, Resource::Cpu | Resource::Memory),
              |d| {
                d.child(
                  div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.faint)
                    .child(s.model.clone()),
                )
              },
            ),
        )
        .child(
          div()
            .truncate()
            .text_size(px(12.))
            .text_color(t.dim)
            .child(s.now.clone()),
        ),
    );
    layer(card)
      .scale(press_scale(press, 0.02))
      .into_any_element()
  }

  fn sheet(&mut self, s: &Sheet, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    let cpu = s.resource == Resource::Cpu;
    let switch = cpu.then(|| {
      segmented(
        self,
        "cores",
        &["Overall", "Each processor"],
        usize::from(self.each_core),
        &SegmentedStyle {
          behind: t.page,
          track: t.field,
          indicator: t.raised,
          indicator_shadow: Vec::new(),
          text: t.dim,
          text_selected: t.text,
          width: 216.0,
          height: 28.0,
          radius: 7.0,
          inset: 2.0,
          font_size: 12.0,
        },
        cx,
        |this, i, cx| {
          this.each_core = i == 1;
          cx.notify();
        },
      )
    });
    let graphs = self.large(s, cx);
    let facts = s.facts.iter().map(|(name, value)| {
      div()
        .min_w(px(112.))
        .child(div().text_size(px(12.)).text_color(t.dim).child(*name))
        .child(div().text_size(px(17.)).child(value.clone()))
    });
    let caption = |text: String| div().text_size(px(12.)).text_color(t.faint).child(text);
    div()
      .flex_1()
      .min_w_0()
      .h_full()
      .px(px(20.))
      .pt(px(16.))
      .pb(px(18.))
      .flex()
      .flex_col()
      .gap(px(8.))
      .child(
        div()
          .flex_none()
          .flex()
          .items_center()
          .justify_between()
          .gap(px(16.))
          .child(
            div()
              .min_w_0()
              .child(
                div()
                  .text_size(px(24.))
                  .font_weight(gpui::FontWeight::SEMIBOLD)
                  .child(format!("{}  {}", s.title, s.now)),
              )
              .child(div().truncate().text_color(t.dim).child(s.model.clone())),
          )
          .children(switch),
      )
      .child(
        div()
          .flex_none()
          .flex()
          .justify_between()
          .child(caption("Last 60 seconds".into()))
          .child(caption(s.top.clone())),
      )
      .child(graphs)
      .child(
        div()
          .flex_none()
          .pt(px(8.))
          .flex()
          .flex_wrap()
          .gap_x(px(28.))
          .gap_y(px(12.))
          .children(facts),
      )
      .into_any_element()
  }

  /// The graph of the chosen resource, or one of each processor.
  fn large(&mut self, s: &Sheet, cx: &Context<Self>) -> impl IntoElement + use<> {
    let points = self.curve(s);
    let graphs = if s.resource == Resource::Cpu && self.each_core {
      self.core_graphs()
    } else {
      div()
        .size_full()
        .rounded(px(8.))
        .overflow_hidden()
        .border_1()
        .border_color(self.theme.line)
        .child(graph(points, self.style(false)))
        .into_any_element()
    };
    let (about, text) = (s.resource.clone(), s.text());
    div()
      .flex_1()
      .min_h(px(120.))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
          this.ask_resource(String::new(), &about, text.clone(), e.position, cx);
        }),
      )
      .child(graphs)
  }

  fn core_graphs(&self) -> AnyElement {
    let t = self.theme;
    let cores = &self.past.cores;
    let behind = self.behind(&Resource::Cpu);
    let columns = columns(cores.len());
    let rows = cores.chunks(columns).map(|row| {
      let missing = columns - row.len();
      div()
        .flex_1()
        .min_h_0()
        .flex()
        .gap(px(5.))
        .children(row.iter().map(|h| {
          div()
            .flex_1()
            .min_w_0()
            .rounded(px(5.))
            .overflow_hidden()
            .bg(t.heat(h.passing(behind) / 100.0 * 0.6))
            .border_1()
            .border_color(t.line)
            .child(graph(h.points(100.0, behind), self.style(true)))
        }))
        // A last row that isn't full keeps its cells the same size.
        .children((0..missing).map(|_| div().flex_1()))
    });
    div()
      .size_full()
      .flex()
      .flex_col()
      .gap(px(5.))
      .children(rows)
      .into_any_element()
  }
}

/// Columns that make a grid of `n` cells about twice as wide as it is tall.
fn columns(n: usize) -> usize {
  ((n as f32 * 2.0).sqrt().round() as usize).clamp(1, n.max(1))
}

#[cfg(test)]
mod tests {
  use super::columns;

  #[test]
  fn processors_fill_a_wide_grid() {
    assert_eq!(columns(0), 1);
    assert_eq!(columns(1), 1);
    assert_eq!(columns(8), 4);
    assert_eq!(columns(32), 8);
  }
}
