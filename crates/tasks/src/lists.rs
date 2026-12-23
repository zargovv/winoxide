//! What starts with Windows, and Windows services.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent,
  ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, img, px,
};
use lithe::widgets::{ToggleStyle, icon, toggle};
use lithe::{hp, interactive, interactive_in, layer, press_scale, scroll_area};
use tasks_core::action::{Action, Verb};
use tasks_core::startup::StartupItem;
use tasks_core::{Service, ServiceState};

use crate::app::{Tasks, found, on_press};

const LINE: f32 = 52.0;

/// The lines of a list near what is in view.
fn in_view(handle: &gpui::ScrollHandle, count: usize) -> std::ops::Range<usize> {
  let view = f32::from(handle.bounds().size.height).max(720.0);
  let scrolled = (-f32::from(handle.offset().y)).max(0.0);
  let first = ((scrolled / LINE) as usize).saturating_sub(3).min(count);
  let last = (((scrolled + view) / LINE) as usize + 4).min(count);
  first..last
}

impl Tasks {
  /// A page with a heading over a list of `count` lines.
  fn page_of(
    &mut self,
    title: &'static str,
    note: String,
    which: usize,
    count: usize,
    cx: &mut Context<Self>,
    mut line: impl FnMut(&mut Self, usize, &Context<Self>) -> AnyElement,
  ) -> AnyElement {
    let handle = self.lists[which].clone();
    let mut content = div().relative().w_full().h(px(count as f32 * LINE + 12.0));
    let near = in_view(&handle, count);
    let first = near.start;
    for i in near {
      let el = line(self, i, cx);
      let el = if self.arriving() {
        self.wave_in(i - first, el)
      } else {
        el
      };
      content = content.child(
        div()
          .absolute()
          .top(px(i as f32 * LINE))
          .left_0()
          .right_0()
          .h(px(LINE))
          .child(el),
      );
    }
    let (bars, style) = (self.bars.clone(), self.theme.bars());
    let list = scroll_area(self, title, &handle, &bars, &style, cx, content);
    let heading = self.heading(title, note.into(), None);
    div()
      .size_full()
      .flex()
      .flex_col()
      .child(heading)
      .child(div().relative().flex_1().min_h_0().child(list))
      .into_any_element()
  }

  /// Two lines of text, the second one quiet.
  fn words(&self, title: String, under: String) -> AnyElement {
    let t = self.theme;
    div()
      .flex_1()
      .min_w_0()
      .child(div().truncate().child(title))
      .child(
        div()
          .truncate()
          .text_size(px(12.))
          .text_color(t.faint)
          .child(under),
      )
      .into_any_element()
  }

  pub fn startup_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let shown: Vec<StartupItem> = self
      .startup
      .iter()
      .filter(|i| found(&self.query, &[&i.name, &i.command]))
      .cloned()
      .collect();
    let on = shown.iter().filter(|i| i.enabled).count();
    let note = format!("{on} of {} start when you sign in", shown.len());
    self.page_of("Startup apps", note, 0, shown.len(), cx, |this, i, cx| {
      this.startup_line(&shown[i], cx)
    })
  }

  fn startup_line(&mut self, item: &StartupItem, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = format!("startup:{}:{}", item.scope.code(), item.name);
    let (hover, _) = hp(self, &key);
    let hover = hover.max(self.asked_about(&key));
    let (ask, about) = (key.clone(), item.clone());
    let switch = toggle(
      self,
      &key,
      item.enabled,
      ToggleStyle {
        off: t.faint.opacity(0.45),
        on: t.accent,
        knob: gpui::white(),
        knob_shadow: Vec::new(),
      },
    );
    let picture = item
      .path
      .as_ref()
      .and_then(|p| self.icons.get(p))
      .map_or_else(
        || icon("program", 20.0, t.faint).into_any_element(),
        |i| img(i.clone()).size(px(20.)).into_any_element(),
      );
    let who = if item.scope.whole_machine() {
      "All users"
    } else {
      "Only you"
    };
    let action = Action::Startup {
      scope: item.scope,
      name: item.name.clone(),
      enable: !item.enabled,
    };
    interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h(px(LINE))
        .px(px(20.))
        .flex()
        .items_center()
        .gap(px(14.))
        .bg(t.row.opacity(hover)),
      cx,
    )
    .on_click(on_press(cx, move |this, cx| {
      this.act(action.clone(), false, cx);
    }))
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &MouseDownEvent, _, cx| {
        this.ask_startup(ask.clone(), &about, e.position, cx);
      }),
    )
    .child(picture)
    .child(self.words(
      item.name.trim_end_matches(".lnk").to_string(),
      item.command.clone(),
    ))
    .child(
      div()
        .flex_none()
        .text_size(px(12.))
        .text_color(t.dim)
        .child(who),
    )
    .child(switch)
    .into_any_element()
  }

  pub fn services_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let shown: Vec<Service> = self
      .services
      .iter()
      .filter(|s| found(&self.query, &[&s.name, &s.title, &s.pid.to_string()]))
      .cloned()
      .collect();
    let on = shown
      .iter()
      .filter(|s| s.state == ServiceState::Running)
      .count();
    let note = format!("{on} of {} running", shown.len());
    self.page_of("Services", note, 1, shown.len(), cx, |this, i, cx| {
      this.service_line(&shown[i], cx)
    })
  }

  fn service_line(&mut self, s: &Service, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = format!("service:{}", s.name);
    let (hover, _) = hp(self, &key);
    let hover = hover.max(self.asked_about(&key));
    let (ask, about) = (key.clone(), s.clone());
    let (color, word) = match s.state {
      _ if self.working.contains(&s.name) => (t.accent, "Working…"),
      ServiceState::Running => (t.good, "Running"),
      ServiceState::Stopped => (t.faint.opacity(0.6), "Stopped"),
      ServiceState::Paused => (t.faint, "Paused"),
      ServiceState::Between => (t.accent, "Changing"),
    };
    let verbs: &[(Verb, &str)] = match s.state {
      _ if self.working.contains(&s.name) => &[],
      ServiceState::Running => &[(Verb::Restart, "restart"), (Verb::Stop, "stop")],
      ServiceState::Stopped => &[(Verb::Start, "play")],
      ServiceState::Paused => &[(Verb::Start, "play"), (Verb::Stop, "stop")],
      ServiceState::Between => &[],
    };
    let mut buttons = div()
      .flex_none()
      .w(px(64.))
      .flex()
      .justify_end()
      .gap(px(4.));
    for (verb, glyph) in verbs {
      buttons = buttons.child(self.service_button(&s.name, *verb, glyph, cx));
    }
    let under = if s.pid == 0 {
      s.name.clone()
    } else {
      format!("{}  ·  PID {}", s.name, s.pid)
    };
    interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h(px(LINE))
        .px(px(20.))
        .flex()
        .items_center()
        .gap(px(14.))
        .bg(t.row.opacity(hover)),
      cx,
    )
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &MouseDownEvent, _, cx| {
        this.ask_service(ask.clone(), &about, e.position, cx);
      }),
    )
    .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
    .child(self.words(s.title.clone(), under))
    .child(
      div()
        .flex_none()
        .w(px(70.))
        .text_size(px(12.))
        .text_color(t.dim)
        .child(word),
    )
    .child(buttons)
    .into_any_element()
  }

  fn service_button(
    &mut self,
    name: &str,
    verb: Verb,
    glyph: &'static str,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key = format!("{}:{name}", verb.code());
    let (hover, press) = hp(self, &key);
    let action = Action::Service {
      name: name.to_string(),
      verb,
    };
    let button = interactive_in(
      &format!("service:{name}"),
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .size(px(28.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.row.opacity(hover)),
      cx,
    )
    .on_click(on_press(cx, move |this, cx| {
      this.act(action.clone(), false, cx);
    }))
    .child(icon(glyph, 16.0, lithe::mix(t.dim, t.text, hover)));
    layer(button)
      .scale(press_scale(press, 0.1))
      .into_any_element()
  }
}
