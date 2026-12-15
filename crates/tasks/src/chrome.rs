//! What surrounds the pages: title bar, navigation, footer, and buttons.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, div,
  prelude::FluentBuilder as _, px,
};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale};
use tasks_core::format;
use tasks_core::history::History;
use tasks_core::tree;

use crate::app::{Page, Tasks, on_press};

pub const SIDEBAR: f32 = 200.0;
const TITLE_BAR: f32 = 44.0;
const NAV: f32 = 36.0;

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
  Quiet,
  Danger,
}

/// What a button shows.
#[derive(Clone, Copy)]
pub struct Face {
  pub glyph: Option<&'static str>,
  pub label: &'static str,
  pub tone: Tone,
  pub enabled: bool,
}

impl Tasks {
  /// A button that sinks under the press.
  pub fn button(
    &mut self,
    key: &str,
    face: Face,
    cx: &Context<Self>,
    act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
  ) -> AnyElement {
    let t = self.theme;
    let Face {
      glyph,
      label,
      tone,
      enabled,
    } = face;
    let (hover, press) = if enabled { hp(self, key) } else { (0.0, 0.0) };
    let danger = self.m.spring(
      lithe::Key::new("danger:").join(key),
      f32::from(u8::from(tone == Tone::Danger)),
      SpringCfg::SNAPPY,
    );
    let rest = mix(t.field, t.field.opacity(0.16), hover);
    let body = mix(rest, mix(t.danger, t.text, hover * 0.12), danger);
    let ink = if enabled {
      mix(t.text, t.on_danger, danger)
    } else {
      t.faint
    };
    let button = div()
      .id(SharedString::from(key.to_string()))
      .flex_none()
      .h(px(30.))
      .px(px(12.))
      .flex()
      .items_center()
      .gap(px(7.))
      .rounded(px(7.))
      .bg(body)
      .text_color(ink)
      .children(glyph.map(|g| icon(g, 16.0, ink)))
      .child(label);
    let button = if enabled {
      interactive(key, button, cx).on_click(on_press(cx, act))
    } else {
      button
    };
    layer(button)
      .scale(press_scale(press, 0.035))
      .into_any_element()
  }

  /// The four loads as four warm cells: the app's icon, live.
  fn mark(&mut self) -> impl IntoElement + use<> {
    let t = self.theme;
    let busiest = |h: &std::collections::BTreeMap<String, History>| {
      h.values().map(History::latest).fold(0.0, f32::max)
    };
    let loads = [
      self.past.cpu.latest(),
      self.past.memory.latest(),
      busiest(&self.past.disks),
      busiest(&self.past.gpus),
    ];
    let mut cells = div().flex().flex_wrap().gap(px(2.)).size(px(18.));
    for load in loads {
      let warm = (load / 100.0).clamp(0.0, 1.0).sqrt();
      let cold = t.faint.opacity(0.35);
      cells = cells.child(
        div()
          .size(px(8.))
          .rounded(px(2.5))
          .bg(mix(cold, t.accent, warm)),
      );
    }
    cells
  }

  pub fn title_bar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let mark = self.mark();
    let captions = cfg!(target_os = "windows").then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
    let typed = !self.query.is_empty();
    let (clear_hover, _) = hp(self, "clear");
    let clear = typed.then(|| {
      interactive(
        "clear",
        div()
          .id("clear")
          .flex_none()
          .size(px(20.))
          .rounded(px(5.))
          .flex()
          .items_center()
          .justify_center()
          .bg(t.hover.opacity(t.hover.a * 2.0 * clear_hover)),
        cx,
      )
      .on_click(cx.listener(|this, _, _, cx| this.clear_search(cx)))
      .child(icon("close", 14.0, t.dim))
    });
    div()
      .relative()
      .flex_none()
      .h(px(TITLE_BAR))
      .child(
        div()
          .absolute()
          .inset_0()
          .window_control_area(WindowControlArea::Drag),
      )
      .child(
        div()
          .absolute()
          .left(px(18.))
          .top_0()
          .bottom_0()
          .flex()
          .items_center()
          .gap(px(10.))
          .child(mark)
          .child("Task Manager"),
      )
      .child(
        div()
          .absolute()
          .left(px(SIDEBAR))
          .right(px(caption_width() + 16.0))
          .top_0()
          .bottom_0()
          .flex()
          .items_center()
          .child(
            div()
              .w_full()
              .max_w(px(440.))
              .h(px(30.))
              .pl(px(10.))
              .pr(px(6.))
              .flex()
              .items_center()
              .gap(px(8.))
              .rounded(px(8.))
              .bg(t.field)
              .occlude()
              .child(icon("search", 15.0, t.dim))
              .child(div().flex_1().min_w_0().child(self.search.clone()))
              .children(clear),
          ),
      )
      .children(captions)
  }

  pub fn sidebar(&mut self, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let at = self.page as usize;
    let y = self
      .m
      .px("nav", at as f32 * (NAV + 2.0), SpringCfg::DEFAULT);
    let pill = lithe::distinct(t.page, t.base, t.base, 1.15).fill;
    let mut nav = div().relative().flex().flex_col().gap(px(2.)).child(
      // On whole pixels by layout, so that the labels stay over it; the rest
      // is a layer's.
      layer(
        div()
          .absolute()
          .top(px(y.round()))
          .left_0()
          .right_0()
          .h(px(NAV))
          .rounded(px(7.))
          .bg(pill)
          .child(
            div()
              .absolute()
              .left_0()
              .top(px(10.))
              .w(px(3.))
              .h(px(16.))
              .rounded_full()
              .bg(t.accent),
          ),
      )
      .offset(0.0, y - y.round()),
    );
    for page in Page::ALL {
      let key = format!("nav:{}", page.title());
      let (hover, press) = hp(self, &key);
      let here = self.m.spring(
        lithe::Key::new("here:").join(page.title()),
        f32::from(u8::from(page == self.page)),
        SpringCfg::SNAPPY,
      );
      let ink = mix(t.dim, t.text, here.max(hover));
      nav = nav.child(
        interactive(
          &key,
          div()
            .id(SharedString::from(key.clone()))
            .h(px(NAV))
            .px(px(12.))
            .rounded(px(7.))
            .bg(t.hover.opacity(t.hover.a * hover * (1.0 - here))),
          cx,
        )
        .on_click(on_press(cx, move |this, cx| this.go(page, cx)))
        .child(
          layer(
            div()
              .size_full()
              .flex()
              .items_center()
              .gap(px(11.))
              .text_color(ink)
              .child(icon(page.icon(), 18.0, mix(ink, t.accent, here)))
              .child(page.title()),
          )
          .scale(press_scale(press, 0.03)),
        ),
      );
    }
    let sentence = self
      .snapshot
      .as_ref()
      .map(|s| tree::busiest(&self.groups, s.cpu, s.memory.percent()));
    div()
      .flex_none()
      .w(px(SIDEBAR))
      .px(px(8.))
      .pt(px(4.))
      .pb(px(14.))
      .flex()
      .flex_col()
      .justify_between()
      .child(nav)
      .child(
        div()
          .px(px(10.))
          .text_size(px(12.))
          .line_height(px(17.))
          .text_color(t.dim)
          .children(sentence),
      )
  }

  /// One line: what just went wrong, or what is chosen.
  pub fn footer(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let notice = self
      .notice
      .as_ref()
      .map(|n| (n.text.clone(), n.retry.clone(), n.bad));
    let line = if let Some((text, retry, bad)) = notice {
      let retry = retry.map(|action| {
        self.button(
          "retry",
          Face {
            glyph: None,
            label: "Try as administrator",
            tone: Tone::Quiet,
            enabled: true,
          },
          cx,
          move |this, cx| this.act(action.clone(), true, cx),
        )
      });
      div()
        .flex()
        .items_center()
        .gap(px(12.))
        .when(bad, |d| {
          d.child(div().size(px(7.)).rounded_full().bg(t.danger))
        })
        .child(text)
        .children(retry)
    } else if let (Page::Processes, Some(c)) = (self.page, self.chosen) {
      let path = self.path_of(c).unwrap_or_default();
      let raw = self
        .snapshot
        .as_ref()
        .and_then(|s| s.procs.iter().find(|p| p.raw.id == c.id));
      let facts = raw.map(|p| {
        format!(
          "PID {}  ·  {} threads  ·  {} handles",
          c.id.pid, p.raw.threads, p.raw.handles
        )
      });
      div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .text_color(t.dim)
        .child(div().min_w_0().truncate().child(path))
        .child(div().flex_none().children(facts))
    } else {
      let facts = self.snapshot.as_ref().map(|s| {
        format!(
          "{} processes  ·  up {}",
          s.procs.len(),
          format::uptime(s.uptime_secs)
        )
      });
      div().text_color(t.dim).children(facts)
    };
    div()
      .flex_none()
      .h(px(40.))
      .px(px(20.))
      .flex()
      .items_center()
      .border_t_1()
      .border_color(t.line)
      .text_size(px(12.))
      .child(line)
      .into_any_element()
  }

  /// A page's name with what belongs beside it.
  pub fn heading(
    &self,
    title: &'static str,
    note: SharedString,
    end: Option<AnyElement>,
  ) -> impl IntoElement + use<> {
    let t = self.theme;
    div()
      .flex_none()
      .h(px(58.))
      .px(px(20.))
      .flex()
      .items_center()
      .justify_between()
      .child(
        div()
          .flex()
          .items_baseline()
          .gap(px(12.))
          .child(
            div()
              .text_size(px(20.))
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child(title),
          )
          .child(div().text_size(px(12.)).text_color(t.dim).child(note)),
      )
      .children(end)
  }

  fn clear_search(&mut self, cx: &mut Context<Self>) {
    self.search.update(cx, |s, cx| s.set_text("", cx));
    self.searched(cx);
  }
}
