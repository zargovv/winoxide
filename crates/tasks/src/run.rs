//! Running something new: a button that becomes a line to type it in.

use gpui::{
  AnyElement, AppContext as _, Bounds, Context, Entity, Focusable as _, InteractiveElement as _,
  IntoElement, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _,
  Subscription, Window, div, point, px, size,
};
use lithe::expansion::{Body, Pin};
use lithe::widgets::{ToggleStyle, icon, toggle};
use lithe::{
  Anchors, Expansion, SpringCfg, TextField, TextFieldEvent, hp, interactive, layer, mix,
  press_scale, pressable,
};
use look::{Face, Theme, Tone};
use tasks_core::sys;

use crate::app::Tasks;

const KEY: &str = "run";
const LABEL: &str = "Run new task";
const WIDE: f32 = 380.0;
const HIGH: f32 = 148.0;
/// The button's height, as the one beside it.
const FACE: f32 = 30.0;
const PAD: f32 = 14.0;

/// What is typed to be run, and how.
pub struct Running {
  pub open: bool,
  as_admin: bool,
  /// The keys go back to the list with the next frame.
  pub is_over: bool,
  field: Entity<TextField>,
  anchors: Anchors,
  _typed: Subscription,
}

impl Running {
  pub fn new(theme: &Theme, window: &mut Window, cx: &mut Context<Tasks>) -> Self {
    let field = cx.new(|cx| {
      TextField::new(theme.search(), window, cx)
        .placeholder("A program, document, folder or address")
    });
    let typed = cx.subscribe(&field, |this, _, e: &TextFieldEvent, cx| {
      if *e == TextFieldEvent::Submitted {
        this.run_typed(cx);
      }
    });
    Self {
      open: false,
      as_admin: false,
      is_over: false,
      field,
      anchors: Anchors::default(),
      _typed: typed,
    }
  }

  pub fn restyle(&self, theme: &Theme, cx: &mut Context<Tasks>) {
    let style = theme.search();
    self.field.update(cx, |f, cx| f.set_style(style, cx));
  }

  /// Whether a press is on it.
  pub fn holds(&self, at: gpui::Point<Pixels>) -> bool {
    self.anchors.contains("run:surface", at)
  }
}

impl Tasks {
  /// Opens or shuts the line; it has the keys while it is open.
  pub fn ask_to_run(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
    if self.run.open == open {
      return;
    }
    self.run.open = open;
    if open {
      self.menus.shut();
      window.focus(&self.run.field.focus_handle(cx), cx);
      self.run.field.update(cx, TextField::select_everything);
    } else {
      window.focus(&self.focus, cx);
    }
    cx.notify();
  }

  /// Runs what is typed. What was typed stays for the next time.
  fn run_typed(&mut self, cx: &mut Context<Self>) {
    let line = self.run.field.read(cx).text().trim().to_string();
    if line.is_empty() {
      return;
    }
    self.run.open = false;
    self.run.is_over = true;
    let as_admin = self.run.as_admin;
    Self::ask_system(cx, move || sys::run(&line, as_admin));
    cx.notify();
  }

  /// The button, or what it has become.
  pub fn run_button(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    let open = f32::from(u8::from(self.run.open));
    let ex = Expansion::at(self.m.spring("run:open", open, SpringCfg::MORPH));
    let (hover, press) = hp(self, KEY);
    let face = || {
      div()
        .h(px(FACE))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(7.))
        .text_color(t.text)
        .child(icon("play", 16.0, t.text))
        .child(LABEL)
    };
    let pin = Pin::TopRight;
    let full_size = size(px(WIDE), px(HIGH));
    let slot = self.run.anchors.get("run:slot");
    let now = slot.map(|r| ex.bounds(pin, r, full_size));
    let zero = (1.0, point(px(0.), px(0.)));
    let ride = slot.zip(now).map_or(zero, |(r, n)| ex.face_zoom(r, n));
    let (scale, about) = slot
      .map(|r| pin.bounds(r, full_size))
      .zip(now)
      .map_or(zero, |(f, n)| ex.content_zoom(f, n));
    let content = (ex.content_in > 0.0).then(|| {
      let content = pin
        .apply(div().absolute())
        .w(px(WIDE))
        .h(px(HIGH))
        .occlude()
        .child(self.run_panel(cx));
      layer(content)
        .scale(scale)
        .origin(about)
        .opacity(ex.content_in)
    });
    let rest = mix(t.field, t.field.opacity(0.16), hover);
    let shadow = look::shadow(t.shadow, ex.lift);
    let body = Body {
      fill: ex.body(rest, t.raised),
      radius: ex.radius(7.0, 12.0),
      shadow: if ex.lift > 0.0 {
        vec![shadow]
      } else {
        Vec::new()
      },
      hairline: t.edge.opacity(ex.fill),
    };
    let laid = slot.map(|b: Bounds<Pixels>| b.size);
    let surface = pin.apply(div().id("run:surface").absolute());
    let surface = pressable(KEY, ex.size(surface, laid, full_size).occlude(), cx)
      .on_click(cx.listener(|this, _, window, cx| this.ask_to_run(true, window, cx)))
      .child(self.run.anchors.track("run:surface"))
      .child(ex.paint(pin, laid, full_size, body))
      .child(
        div()
          .absolute()
          .inset_0()
          .overflow_hidden()
          .child(
            pin.apply(div().absolute()).child(
              layer(face())
                .scale(ride.0)
                .origin(ride.1)
                .blur(ex.face_blur())
                .opacity(ex.face_opacity()),
            ),
          )
          .children(content),
      );
    let sinks = if ex.at_rest() {
      press_scale(press, 0.035)
    } else {
      1.0
    };
    let tracker = self.run.anchors.track("run:slot");
    ex.slot(face(), tracker, layer(surface).scale(sinks), 20)
      .into_any_element()
  }

  fn run_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    let ready = !self.run.field.read(cx).text().trim().is_empty();
    let admin = self.run.as_admin;
    let (hover, _) = hp(self, "run:admin");
    let style = ToggleStyle {
      off: t.faint.opacity(0.5),
      on: t.accent,
      knob: gpui::white(),
      knob_shadow: vec![look::shadow(t.shadow, 0.2)],
    };
    let knob = toggle(self, "run:admin", admin, style);
    let rights = div()
      .id("run:admin")
      .flex()
      .items_center()
      .gap(px(9.))
      .text_color(mix(t.dim, t.text, hover))
      .child(knob)
      .child("As administrator")
      .on_click(cx.listener(|this, _, _, cx| {
        this.run.as_admin = !this.run.as_admin;
        cx.notify();
      }));
    let rights = interactive("run:admin", rights, cx);
    let run = look::button(
      self,
      &t,
      "run:go",
      Face {
        glyph: None,
        label: "Run",
        tone: Tone::Primary,
        enabled: ready,
      },
      cx,
      Self::run_typed,
    );
    div()
      .size_full()
      .p(px(PAD))
      .flex()
      .flex_col()
      .justify_between()
      .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(LABEL))
      .child(
        div()
          .h(px(34.))
          .px(px(10.))
          .flex()
          .items_center()
          .rounded(px(8.))
          .bg(t.field)
          .child(div().flex_1().min_w_0().child(self.run.field.clone())),
      )
      .child(
        div()
          .flex()
          .items_center()
          .justify_between()
          .child(rights)
          .child(run),
      )
      .into_any_element()
  }
}
