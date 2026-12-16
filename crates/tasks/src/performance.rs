//! Each resource as a card with its last minute, the chosen one large.

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::time::Duration;

use gpui::{
  AnyElement, Context, Div, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
  ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, canvas, div,
  prelude::FluentBuilder as _, px,
};
use lithe::widgets::rolling_text;
use lithe::{SegmentedStyle, hp, interactive, layer, press_scale, scroll_area, segmented};
use tasks_core::format;
use tasks_core::history::{History, round_top};

use crate::app::{Resource, Tasks, on_press};
use crate::graph::{GraphStyle, graph};
use crate::split::{self, Part};
use look::FONT;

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

/// How far what is written moves as another resource is chosen.
const DRIFT: f32 = 14.0;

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
    let sheet = self.chosen(&sheets, cx);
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

  /// The chosen resource. What is written of the one before leaves toward
  /// its card's side as the new comes from its own; the graph is the same
  /// one, with another curve.
  fn chosen(&mut self, sheets: &[Sheet], cx: &mut Context<Self>) -> Option<AnyElement> {
    let now = sheets
      .iter()
      .position(|s| s.resource == self.resource)
      // An adapter may have been unplugged.
      .unwrap_or(0);
    let shown = sheets.get(now)?;
    let reduced = self.m.reduced();
    let mut heads = Vec::new();
    let mut facts = Vec::new();
    for l in self.m.swap("sheet", shown.resource.id()) {
      let Some(i) = sheets.iter().position(|s| s.resource.id() == l.id) else {
        continue;
      };
      let side = match i.cmp(&now) {
        Ordering::Less => -DRIFT,
        Ordering::Equal => 0.0,
        Ordering::Greater => DRIFT,
      };
      let key = lithe::Key::new("sheet:y").id(l.id);
      let from = if i == now && l.presence < 1.0 {
        self.came(now)
      } else {
        side
      };
      let y = self
        .m
        .spring_from(key, from, side, lithe::SpringCfg::CONTENT);
      let st = lithe::swap_style(l, reduced);
      let place = |d: Div| {
        // The current one gives the place its size.
        let d = if l.current {
          d.relative().w_full()
        } else {
          d.absolute().top_0().left_0().right_0()
        };
        layer(d)
          .blur(st.blur)
          .offset(0.0, if reduced { 0.0 } else { y })
          .opacity(st.opacity)
      };
      heads.push(place(self.naming(&sheets[i])).into_any_element());
      facts.push(place(self.facts(&sheets[i], l.current)).into_any_element());
    }
    self.was = now;
    Some(self.sheet(shown, heads, facts, cx))
  }

  /// The side a resource that was just chosen comes from.
  fn came(&self, now: usize) -> f32 {
    if now < self.was { -DRIFT } else { DRIFT }
  }

  /// A resource by its place in the list.
  pub fn resource_at(&self, i: usize) -> Resource {
    self
      .sheets()
      .into_iter()
      .nth(i)
      .map_or(Resource::Cpu, |s| s.resource)
  }

  fn naming(&self, s: &Sheet) -> Div {
    div()
      .child(
        div()
          .truncate()
          .text_size(px(24.))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .child(format!("{}  {}", s.title, s.now)),
      )
      .child(
        div()
          .truncate()
          .text_color(self.theme.dim)
          .child(s.model.clone()),
      )
  }

  fn facts(&self, s: &Sheet, current: bool) -> Div {
    let t = self.theme;
    let tall = self.facts_tall.clone();
    div()
      .pt(px(8.))
      .flex()
      .flex_wrap()
      .gap_x(px(28.))
      .gap_y(px(12.))
      .children(s.facts.iter().map(|(name, value)| {
        div()
          .min_w(px(112.))
          .child(div().text_size(px(12.)).text_color(t.dim).child(*name))
          .child(div().text_size(px(17.)).child(value.clone()))
      }))
      .when(current, |d| {
        d.child(
          canvas(
            move |b, _, _| tall.set(f32::from(b.size.height)),
            |_, (), _, _| {},
          )
          .absolute()
          .inset_0(),
        )
      })
  }

  /// All processors, or each.
  fn cores_switch(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
    let t = self.theme;
    let cpu = self.resource == Resource::Cpu;
    let there = self.m.spring(
      "cores:there",
      f32::from(u8::from(cpu)),
      lithe::SpringCfg::CONTENT,
    );
    if there < 0.002 {
      return None;
    }
    let switch = segmented(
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
    );
    // On its way out it takes no more clicks.
    let shield = (!cpu).then(|| div().absolute().inset_0().occlude());
    Some(
      layer(div().relative().flex_none().child(switch).children(shield))
        .opacity(there.clamp(0.0, 1.0))
        .into_any_element(),
    )
  }

  fn sheet(
    &mut self,
    s: &Sheet,
    heads: Vec<AnyElement>,
    facts: Vec<AnyElement>,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let switch = self.cores_switch(cx);
    let graphs = self.large(s, cx);
    let top = rolling_text(
      self,
      "top",
      &s.top,
      12.0,
      t.faint,
      FONT,
      lithe::SpringCfg::DEFAULT,
    );
    // Known once they were drawn. The graph grows and shrinks with them.
    let tall = self.facts_tall.get();
    let tall = (tall > 0.0).then(|| self.m.px("facts", tall, lithe::SpringCfg::DEFAULT));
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
          .gap(px(16.))
          .child(div().relative().flex_1().min_w_0().children(heads))
          .children(switch),
      )
      .child(
        div()
          .flex_none()
          .flex()
          .items_center()
          .justify_between()
          .text_size(px(12.))
          .text_color(t.faint)
          .child("Last 60 seconds")
          .child(top),
      )
      .child(graphs)
      .child(
        div()
          .relative()
          .flex_none()
          .when_some(tall, |d, h| d.h(px(h)))
          .children(facts),
      )
      .into_any_element()
  }

  /// The graph of the chosen resource, or one of each processor.
  fn large(&mut self, s: &Sheet, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let curve = self.curve(s);
    let curve = self.flow.step(&mut self.m, &s.resource, curve);
    let each = s.resource == Resource::Cpu && self.each_core;
    let parting = split::parting(&mut self.m, self.past.cores.len(), each);
    let behind = self.behind(&Resource::Cpu);
    let parts = if parting.iter().all(|p| *p <= 0.0) {
      Vec::new()
    } else {
      self
        .past
        .cores
        .iter()
        .zip(parting)
        .map(|(h, apart)| Part {
          apart,
          curve: h.points(100.0, behind),
          fill: t.heat(h.passing(behind) / 100.0 * 0.6),
        })
        .collect()
    };
    let graphs = split::split(curve, parts, self.style(false), self.style(true), t.line);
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
}
