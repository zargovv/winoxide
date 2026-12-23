//! The dock hangs off the frame and travels with it. Each tool button is
//! also its style panel (anchored expansion): inks, sizes, fill, font, the
//! cursor's look, and the tool's presets.

use crate::i18n::tr;
use gpui::{
  AnyElement, Bounds, Context, Entity, Hsla, InteractiveElement, IntoElement, MouseButton,
  ParentElement, Pixels, ScrollDelta, ScrollEvent, SharedString, StatefulInteractiveElement,
  Styled, Window, div, prelude::FluentBuilder, px, size,
};
use lithe::{Expansion, Hit, Pin, SpringCfg, hp, interactive, mix, press_scale};
use shutter_core::doc::{Color, CursorLook, Style, Tool};

use crate::overlay::Overlay;
use crate::paint::Xf;
use crate::session::{Drag, Phase, Purpose, Reading, Session, SessionEvent};
use crate::theme::{Theme, float_shadow, ink};

const BTN: f32 = 34.0;
const PAD: f32 = 5.0;
const DOCK_H: f32 = BTN + PAD * 2.0;
const PANEL_W: f32 = 252.0;

/// What sits in the dock, left to right.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
  Adjust,
  Tool(Tool),
  Gap,
  Undo,
  Redo,
  Record,
  Read,
  Copy,
  Save,
  Done,
}

fn slots() -> Vec<Slot> {
  let mut v = vec![Slot::Adjust];
  v.extend(Tool::ALL.iter().map(|t| Slot::Tool(*t)));
  v.extend([
    Slot::Gap,
    Slot::Undo,
    Slot::Redo,
    Slot::Gap,
    Slot::Record,
    Slot::Read,
    Slot::Copy,
    Slot::Save,
    Slot::Done,
  ]);
  v
}

fn slot_w(s: Slot) -> f32 {
  if s == Slot::Gap { 9.0 } else { BTN }
}

/// The dock's place: under the frame, else over it, else inside its bottom.
fn place(frame: Bounds<Pixels>, win: Bounds<Pixels>, w: f32) -> (f32, f32, bool) {
  let (ww, wh) = (f32::from(win.size.width), f32::from(win.size.height));
  let below = f32::from(frame.bottom()) + 10.0;
  let above = f32::from(frame.origin.y) - 10.0 - DOCK_H;
  let (y, down) = if below + DOCK_H <= wh - 8.0 {
    (below, true)
  } else if above >= 8.0 {
    (above, false)
  } else {
    (f32::from(frame.bottom()) - DOCK_H - 12.0, false)
  };
  let x = (f32::from(frame.center().x) - w / 2.0).clamp(8.0, (ww - w - 8.0).max(8.0));
  (x, y.clamp(8.0, (wh - DOCK_H - 8.0).max(8.0)), down)
}

/// The dock for this window, if the frame's foot is on its monitor.
#[expect(
  clippy::many_single_char_names,
  clippy::too_many_lines,
  reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
)]
pub fn dock(
  v: &mut Overlay,
  session: &Entity<Session>,
  xf: Xf,
  win: Bounds<Pixels>,
  window: &mut Window,
  cx: &mut Context<Overlay>,
) -> Option<AnyElement> {
  let s = session.read(cx);
  if s.phase == Phase::Framing {
    return None;
  }
  let leaving = s.phase == Phase::Leaving;
  let whole = s.frame?;
  if s.home_monitor(&whole).map(|m| m.index) != Some(v.monitor.index) {
    return None;
  }
  // The part of the frame on this screen (a frame may span screens).
  let frame = whole.intersect(&v.monitor.rect).unwrap_or(whole);
  let t = v.theme;
  let tool = s.tool;
  let panel = s.panel;
  // Hover follows the pointer (not enter/leave events): surfaces grow and
  // shrink under a still pointer. An open panel covers what is below it but
  // leaves hover inside to its own controls.
  let keys: Vec<(Tool, String, String)> = Tool::ALL
    .iter()
    .map(|t| {
      (
        *t,
        format!("btn:{}", t.icon()),
        format!("surface:{}", t.icon()),
      )
    })
    .collect();
  let mut stack: Vec<(Hit<'_>, Option<Bounds<Pixels>>)> = Vec::new();
  for (t, _, surface) in &keys {
    if panel == Some(*t) {
      stack.push((Hit::Cover, v.anchors.get(surface)));
    }
  }
  for (t, key, surface) in &keys {
    if panel != Some(*t) {
      stack.push((Hit::Key(key), v.anchors.get(surface)));
    }
  }
  v.ptr.sync_hover(window.mouse_position(), &stack);
  let reading = s.reading.clone();
  let reads = reading == Reading::Busy;
  let can_undo = s.history.can_undo();
  let can_redo = s.history.can_redo();
  let list = slots();
  let width = list.iter().map(|s| slot_w(*s)).sum::<f32>() + PAD * 2.0;
  let (x, y, down) = place(xf.r(frame), win, width);
  // Laid out on whole pixels, the remainder as a layer offset: the last
  // pixels of the slide in (and of every move) don't step.
  let (x, y) = (x.round(), y.round());
  let (x, dx) = split_px(v.m.px("dock.x", x, SpringCfg::DEFAULT));
  let (y, dy) = split_px(v.m.px_from("dock.y", y + 14.0, y, SpringCfg::DEFAULT));
  // It steps aside while the frame is reshaped (the drag may cross it).
  let reshaping = matches!(s.drag, Some(Drag::Frame { .. } | Drag::NewFrame { .. }));
  let shown = v.m.spring_from(
    "dock.in",
    0.0,
    f32::from(u8::from(!leaving && !reshaping)),
    SpringCfg::DEFAULT,
  );
  if leaving && shown < 0.01 {
    return None;
  }

  // The selected tool's pill slides under the buttons.
  let index = |want: Option<Tool>| {
    let mut at = PAD;
    for sl in &list {
      let hit = match (sl, want) {
        (Slot::Adjust, None) => true,
        (Slot::Tool(t), Some(w)) => *t == w,
        _ => false,
      };
      if hit {
        return at;
      }
      at += slot_w(*sl);
    }
    PAD
  };
  let pill_x = split_px(v.m.px("dock.pill", index(tool), SpringCfg::DEFAULT));

  // Which way panels open, and the priority of the latest opened.
  let opens_up = !down || y + DOCK_H + 360.0 > f32::from(win.size.height);
  v.font_select.within(window.viewport_size());
  let mut row = div().flex().flex_row().items_center().h(px(BTN));
  let mut at = PAD;
  for sl in list {
    let w = slot_w(sl);
    let el: AnyElement = match sl {
      Slot::Gap => div()
        .w(px(w))
        .h(px(18.))
        .flex()
        .justify_center()
        .child(div().w(px(1.)).h_full().bg(t.hairline))
        .into_any_element(),
      Slot::Adjust => button(v, "adjust", "frame", tool.is_none(), true, cx, |s, cx| {
        s.set_tool(None, cx);
      }),
      Slot::Tool(tl) => tool_button(
        v,
        session,
        tl,
        tool == Some(tl),
        panel == Some(tl),
        x + at,
        opens_up,
        win,
        cx,
      ),
      Slot::Undo => button(
        v,
        "undo",
        "undo",
        false,
        can_undo,
        cx,
        super::session::Session::undo,
      ),
      Slot::Redo => button(
        v,
        "redo",
        "redo",
        false,
        can_redo,
        cx,
        super::session::Session::redo,
      ),
      Slot::Record => button(v, "record", "record", false, true, cx, Session::record),
      Slot::Read => button(v, "read", "read", reads, true, cx, |_, cx| {
        cx.emit(SessionEvent::Read);
      }),
      Slot::Copy => button(v, "copy", "copy", false, true, cx, |_, cx| {
        cx.emit(SessionEvent::Copy);
      }),
      Slot::Save => button(v, "save", "save", false, true, cx, |_, cx| {
        cx.emit(SessionEvent::SaveAs);
      }),
      Slot::Done => done_button(v, cx),
    };
    row = row.child(el);
    at += w;
  }

  let caption = caption(v, &reading, width, down);
  Some(
    lithe::layer(
      div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(DOCK_H))
        .opacity(shown.clamp(0.0, 1.0))
        .child(
          div()
            .id("dock")
            .absolute()
            .inset_0()
            .rounded(px(12.))
            .bg(t.surface)
            .shadow(float_shadow(1.0))
            .occlude()
            .child(
              div()
                .absolute()
                .inset_0()
                .rounded(px(12.))
                .border_1()
                .border_color(t.hairline),
            )
            .child(
              lithe::layer(
                div()
                  .absolute()
                  .top(px(PAD))
                  .left(px(pill_x.0))
                  .w(px(BTN))
                  .h(px(BTN))
                  .rounded(px(8.))
                  .bg(Hsla {
                    a: 0.18,
                    ..t.accent
                  }),
              )
              .offset(pill_x.1, 0.0),
            ),
        )
        .child(div().absolute().top(px(PAD)).left(px(PAD)).child(row))
        .children(caption),
    )
    .offset(dx, dy)
    .into_any_element(),
  )
}

/// A position split into whole pixels (for layout) and the rest (for a
/// layer offset), so motion that ends in layout still lands sub-pixel.
pub fn split_px(v: f32) -> (f32, f32) {
  let w = v.floor();
  (w, v - w)
}

/// The hovered button's name and key, above (or below) the dock.
fn caption(v: &mut Overlay, reading: &Reading, width: f32, down: bool) -> Option<AnyElement> {
  let said = match reading {
    Reading::No => None,
    Reading::Busy => Some(tr().reading.to_string()),
    Reading::Copied(_, words) => Some(crate::i18n::words_copied(*words)),
    Reading::None(why) => Some(why.clone()),
  };
  let text = said.or_else(|| named(v.ptr.hovered.as_ref()?.strip_prefix("btn:")?))?;
  let t = v.theme;
  let top = if down { px(DOCK_H + 6.0) } else { px(-28.0) };
  Some(
    div()
      .absolute()
      .top(top)
      .left_0()
      .w(px(width))
      .flex()
      .justify_center()
      .child(
        div()
          .px_2()
          .h(px(22.))
          .flex()
          .items_center()
          .rounded(px(7.))
          .bg(t.surface)
          .text_size(px(11.5))
          .text_color(t.text)
          .child(text),
      )
      .into_any_element(),
  )
}

/// What a button does, with its key.
fn named(key: &str) -> Option<String> {
  Some(match key {
    "adjust" => format!("{}  ·  V", tr().adjust),
    "undo" => format!("{}  ·  Ctrl+Z", tr().undo),
    "redo" => format!("{}  ·  Ctrl+Y", tr().redo),
    "record" => format!("{}  ·  Ctrl+R", tr().record_this),
    "read" => format!("{}  ·  Ctrl+T", tr().copy_words),
    "copy" => format!("{}  ·  Ctrl+C", tr().copy_and_close),
    "save" => format!("{}  ·  Ctrl+S", tr().save_as),
    "done" => format!("{}  ·  Enter", tr().done),
    k => {
      let tl = Tool::ALL.iter().find(|t| t.icon() == k)?;
      format!(
        "{}  ·  {}   ({})",
        crate::i18n::tool(*tl),
        tl.key().to_uppercase(),
        tr().right_click_style
      )
    }
  })
}

fn icon_color(t: &Theme, on: bool, enabled: bool, hover: f32) -> Hsla {
  if !enabled {
    Hsla {
      a: 0.35,
      ..t.text_dim
    }
  } else if on {
    t.accent
  } else {
    mix(t.text_dim, t.text, hover)
  }
}

/// A plain dock button.
fn button(
  v: &mut Overlay,
  key: &str,
  icon: &str,
  on: bool,
  enabled: bool,
  cx: &mut Context<Overlay>,
  act: impl Fn(&mut Session, &mut Context<Session>) + 'static,
) -> AnyElement {
  let k = format!("btn:{key}");
  let (hover, press) = hp(v, &k);
  let t = v.theme;
  let session = v.session.clone();
  let face = div()
    .id(SharedString::from(k.clone()))
    .w(px(BTN))
    .h(px(BTN))
    .flex()
    .items_center()
    .justify_center()
    .rounded(px(8.))
    .bg(Hsla {
      a: t.hover.a * hover,
      ..t.hover
    })
    .child(lithe::widgets::icon(
      icon,
      18.0,
      icon_color(&t, on, enabled, hover),
    ))
    .on_click(move |_, _, cx| {
      if enabled && let Some(s) = &session {
        s.update(cx, |s, cx| act(s, cx));
      }
    });
  lithe::layer(interactive(&k, face, cx))
    .scale(press_scale(press, 0.08))
    .into_any_element()
}

fn done_button(v: &mut Overlay, cx: &mut Context<Overlay>) -> AnyElement {
  let k = "btn:done";
  let (hover, press) = hp(v, k);
  let t = v.theme;
  let session = v.session.clone();
  let face = div()
    .id(k)
    .w(px(BTN))
    .h(px(BTN))
    .flex()
    .items_center()
    .justify_center()
    .rounded(px(8.))
    .bg(mix(
      t.accent,
      Hsla {
        l: (t.accent.l + 0.06).min(1.0),
        ..t.accent
      },
      hover,
    ))
    .child(lithe::widgets::icon("check", 18.0, t.on_accent))
    .on_click(move |_, _, cx| {
      if let Some(s) = &session {
        s.update(cx, |_, cx| cx.emit(SessionEvent::Done));
      }
    });
  lithe::layer(interactive(k, face, cx))
    .scale(press_scale(press, 0.08))
    .into_any_element()
}

/// Where a tool's panel is pinned: below or above the dock (`up`), growing
/// leftward near the window's right edge.
fn pin_for(up: bool, right: bool) -> Pin {
  match (up, right) {
    (false, false) => Pin::TopLeft,
    (false, true) => Pin::TopRight,
    (true, false) => Pin::BottomLeft,
    (true, true) => Pin::BottomRight,
  }
}

/// A tool button's face, riding its surface as it grows (from the slot to
/// the surface now), fading and blurring out.
fn riding_face(
  ex: &Expansion,
  pin: Pin,
  slot_now: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
  tool: Tool,
  color: Hsla,
) -> gpui::Div {
  let face = div()
    .size(px(BTN))
    .flex()
    .items_center()
    .justify_center()
    .child(lithe::widgets::icon(tool.icon(), 18.0, color));
  let (k, about) = slot_now.map_or((1.0, gpui::point(px(0.), px(0.))), |(r, n)| {
    ex.face_zoom(r, n)
  });
  pin.apply(div().absolute()).child(
    lithe::layer(face)
      .scale(k)
      .origin(about)
      .opacity(ex.face_opacity())
      .blur(ex.face_blur()),
  )
}

/// The button's body as it looks now (the selection pill under it, its hover
/// tint): what becomes the panel. Opaque while it moves, so the pill below
/// doesn't show twice; at rest the plain tint over the pill looks the same.
fn body_now(t: &Theme, on: bool, hover: f32, at_rest: bool) -> Hsla {
  let tint = Hsla {
    a: t.hover.a * hover,
    ..t.hover
  };
  if at_rest {
    return tint;
  }
  let base = if on {
    mix(t.surface, Hsla { a: 1.0, ..t.accent }, 0.18)
  } else {
    t.surface
  };
  mix(base, Hsla { a: 1.0, ..t.hover }, tint.a)
}

/// The panel's height for a tool (its rows).
fn panel_h(tool: Tool) -> f32 {
  let c = tool.controls();
  let mut h = 14.0 + 22.0; // padding + title
  if c.ink {
    h += 38.0;
  }
  for on in [c.width, c.radius, c.font, c.amount] {
    if on {
      h += 40.0;
    }
  }
  if c.font && tool == Tool::Text {
    h += 40.0;
  }
  if c.fill || c.ink {
    h += 36.0;
  }
  if c.look {
    h += 64.0;
  }
  h + 44.0 // presets
}

/// A tool button that becomes its style panel.
#[expect(
  clippy::too_many_arguments,
  reason = "the button's place decides how its panel opens"
)]
fn tool_button(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  on: bool,
  open: bool,
  abs_x: f32,
  up: bool,
  win: Bounds<Pixels>,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let key = format!("btn:{}", tool.icon());
  let ex = Expansion::at(v.m.spring(
    format!("pop:{}", tool.icon()),
    f32::from(u8::from(open)),
    SpringCfg::MORPH,
  ));
  let (hover, press) = hp(v, &key);
  let t = v.theme;
  let right = abs_x + PANEL_W > f32::from(win.size.width) - 8.0;
  let pin = pin_for(up, right);
  let (pw, ph) = (PANEL_W, panel_h(tool));
  let slot_key = format!("slot:{}", tool.icon());
  let surface_key = format!("surface:{}", tool.icon());
  let s2 = session.clone();
  let s3 = session.clone();
  // The surface now and open, in window coordinates (computed: no lag).
  let open_size = size(px(pw), px(ph));
  let slot = v.anchors.get(&slot_key);
  let now = slot.map(|r| ex.bounds(pin, r, open_size));
  let full = slot.map(|r| pin.bounds(r, open_size));
  let zero = gpui::point(px(0.), px(0.));
  let face_el = riding_face(
    &ex,
    pin,
    slot.zip(now),
    tool,
    icon_color(&t, on, true, hover),
  );
  let rest = body_now(&t, on, hover, ex.at_rest());
  let surface = pin.apply(div().id(SharedString::from(surface_key.clone())).absolute());
  let surface = ex
    .size(surface, slot.map(|b| b.size), open_size)
    .rounded(px(ex.radius(8., 12.)))
    .bg(ex.body(rest, t.raised))
    .when(ex.lift > 0., |d| d.shadow(float_shadow(ex.lift)))
    .overflow_hidden()
    .child(v.anchors.track(surface_key.clone()))
    .child(face_el)
    .when(ex.content_in > 0.0, |d| {
      // Laid out open, drawn at the surface: it comes out of the button.
      let (k, about) = full
        .zip(now)
        .map_or((1.0, zero), |(f, n)| ex.content_zoom(f, n));
      d.child(
        lithe::layer(
          pin
            .apply(div().absolute())
            .w(px(pw))
            .h(px(ph))
            .occlude()
            .child(panel(v, session, tool, cx)),
        )
        .scale(k)
        .origin(about)
        .opacity(ex.content_in),
      )
    })
    .when(ex.fill > 0.0, |d| {
      d.child(
        div()
          .absolute()
          .inset_0()
          .rounded(px(ex.radius(8., 12.)))
          .border_1()
          .border_color(Hsla {
            a: t.hairline.a * ex.fill,
            ..t.hairline
          }),
      )
    })
    .on_click(move |_, _, cx| {
      // A click picks the tool; its style is a right-click away.
      s2.update(cx, |s, cx| {
        if s.tool != Some(tool) {
          s.set_tool(Some(tool), cx);
        }
      });
    })
    .on_mouse_down(MouseButton::Right, move |_, _, cx| {
      // Not the overlay's own right-click (a step back).
      cx.stop_propagation();
      s3.update(cx, |s, cx| s.toggle_style(tool, cx));
    });
  let surface = interactive(&key, surface, cx);
  let surface = lithe::layer(surface).scale(if ex.at_rest() {
    press_scale(press, 0.08)
  } else {
    1.0
  });
  let raise = if open { 20 } else { 10 };
  ex.slot(
    div().size(px(BTN)),
    v.anchors.track(slot_key),
    surface,
    raise,
  )
  .into_any_element()
}

/// Section title + rows of controls for a tool's style.
fn panel(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let st = session.read(cx).settings.style(tool);
  let c = tool.controls();
  let mut col = div()
    .flex()
    .flex_col()
    .gap_1()
    .p(px(12.))
    .pt(px(10.))
    .w(px(PANEL_W));
  col = col.child(
    div()
      .flex()
      .justify_between()
      .items_center()
      .h(px(22.))
      .child(
        div()
          .text_size(px(13.))
          .text_color(t.text)
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .child(crate::i18n::tool(tool)),
      )
      .child(
        div()
          .text_size(px(11.))
          .text_color(t.text_dim)
          .child(format!("{} {}", tr().key, tool.key().to_uppercase())),
      ),
  );
  if c.ink {
    col = col.child(inks(v, session, tool, &st, cx));
  }
  if c.width {
    col = col.child(slider(v, session, tool, Knob::Width, &st, cx));
  }
  if c.font {
    col = col.child(slider(v, session, tool, Knob::Font, &st, cx));
  }
  if c.amount {
    col = col.child(slider(v, session, tool, Knob::Amount, &st, cx));
  }
  if c.radius {
    col = col.child(slider(v, session, tool, Knob::Radius, &st, cx));
  }
  if c.font && tool == Tool::Text {
    col = col.child(font_row(v, session, &st, cx));
  }
  if c.fill || c.ink {
    let mut r = div().flex().gap_2().h(px(32.)).items_center();
    if c.fill {
      let label = if tool == Tool::Text {
        tr().label
      } else {
        tr().fill
      };
      r = r.child(switch(v, session, tool, label, st.fill, cx, |st| {
        st.fill = !st.fill;
      }));
    }
    r = r.child(switch(v, session, tool, tr().shadow, st.shadow, cx, |st| {
      st.shadow = !st.shadow;
    }));
    col = col.child(r);
  }
  if c.look {
    col = col.child(looks(v, session, &st, cx));
  }
  col = col.child(presets(v, session, tool, cx));
  col.into_any_element()
}

fn inks(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  st: &Style,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let mut row = div().flex().items_center().gap(px(5.)).h(px(34.));
  for (i, c) in Color::INKS.iter().enumerate() {
    let k = format!("ink:{i}");
    let (hover, press) = hp(v, &k);
    let chosen = st.ink.with_alpha(255) == *c;
    let ring = v.m.spring(
      format!("ink.ring:{i}"),
      f32::from(u8::from(chosen)),
      SpringCfg::SNAPPY,
    );
    let s2 = session.clone();
    let c2 = *c;
    let dot = div()
      .id(SharedString::from(k.clone()))
      .size(px(22.))
      .rounded_full()
      .flex()
      .items_center()
      .justify_center()
      .border_2()
      .border_color(Hsla {
        a: ring,
        ..t.accent
      })
      .child(
        // Hover grows the dot as a picture (sub-pixel), not by its size.
        lithe::layer(
          div()
            .size(px(14.))
            .rounded_full()
            .bg(ink(*c))
            .border_1()
            .border_color(t.hairline),
        )
        .scale(1.0 + hover * 2.0 / 14.0),
      )
      .on_click(move |_, _, cx| {
        s2.update(cx, |s, cx| {
          let mut st = s.settings.style(tool);
          st.ink = c2.with_alpha(st.ink.0[3]);
          s.set_style(tool, st, cx);
        });
      });
    row = row.child(lithe::layer(interactive(&k, dot, cx)).scale(press_scale(press, 0.15)));
  }
  let s3 = session.clone();
  let (hover, _) = hp(v, "ink:dropper");
  let picking = session.read(cx).picking;
  let dropper = div()
    .id("ink:dropper")
    .size(px(24.))
    .rounded(px(6.))
    .flex()
    .items_center()
    .justify_center()
    .bg(Hsla {
      a: t.hover.a * hover,
      ..t.hover
    })
    .child(lithe::widgets::icon(
      "dropper",
      16.0,
      if picking { t.accent } else { t.text_dim },
    ))
    .on_click(move |_, _, cx| {
      s3.update(cx, |s, cx| {
        s.picking = !s.picking;
        cx.notify();
      });
    });
  row
    .child(interactive("ink:dropper", dropper, cx))
    .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Knob {
  Width,
  Radius,
  Font,
  Amount,
}

impl Knob {
  fn range(self) -> (f32, f32) {
    match self {
      Knob::Width => (1.0, 40.0),
      Knob::Radius => (0.0, 48.0),
      Knob::Font => (8.0, 160.0),
      Knob::Amount => (2.0, 48.0),
    }
  }

  fn name(self, tool: Tool) -> &'static str {
    match (self, tool) {
      (Knob::Width, Tool::Marker) => tr().width,
      (Knob::Width, _) => tr().stroke,
      (Knob::Radius, _) => tr().corners,
      (Knob::Font, _) => tr().size,
      (Knob::Amount, Tool::Pixelate) => tr().cell_size,
      (Knob::Amount, _) => tr().strength,
    }
  }

  pub fn get(self, st: &Style) -> f32 {
    match self {
      Knob::Width => st.width,
      Knob::Radius => st.radius,
      Knob::Font => st.font_size,
      Knob::Amount => st.amount,
    }
  }

  pub fn set(self, st: &mut Style, v: f32) {
    let (lo, hi) = self.range();
    let v = v.clamp(lo, hi).round();
    match self {
      Knob::Width => st.width = v,
      Knob::Radius => st.radius = v,
      Knob::Font => st.font_size = v,
      Knob::Amount => st.amount = v,
    }
  }

  /// Position along the track (0..1) — square-root scaled, so small values get room.
  pub fn share(self, v: f32) -> f32 {
    let (lo, hi) = self.range();
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0).sqrt()
  }

  pub fn at_share(self, s: f32) -> f32 {
    let (lo, hi) = self.range();
    lo + (hi - lo) * s.clamp(0.0, 1.0).powi(2)
  }
}

/// A slider: drag the knob or anywhere on the track, or turn the wheel over it.
#[expect(
  clippy::too_many_lines,
  reason = "one view or one dispatch, built in order"
)]
fn slider(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  knob: Knob,
  st: &Style,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let key = format!("slider:{}:{}", tool.icon(), knob.name(tool));
  let value = knob.get(st);
  let share = v
    .m
    .spring(format!("{key}.share"), knob.share(value), SpringCfg::SNAPPY);
  let (hover, press) = hp(v, &key);
  let readout = lithe::widgets::rolling_text(
    v,
    &format!("{key}.v"),
    &format!("{}", value.round()),
    11.5,
    t.text,
    crate::theme::MONO_FONT,
    SpringCfg::SNAPPY,
  );
  let track_w = PANEL_W - 24.0 - 90.0;
  let s_down = session.clone();
  let s_wheel = session.clone();
  let track_key = key.clone();
  let anchors = v.anchors.clone();
  let anchors2 = v.anchors.clone();
  let k2 = key.clone();
  let set_from =
    move |x: Pixels, anchors: &lithe::Anchors, s: &Entity<Session>, cx: &mut gpui::App| {
      if let Some(b) = anchors.get(&track_key) {
        let share = (f32::from(x - b.origin.x) / f32::from(b.size.width)).clamp(0.0, 1.0);
        s.update(cx, |s, cx| {
          let mut st = s.settings.style(tool);
          knob.set(&mut st, knob.at_share(share));
          s.set_style(tool, st, cx);
        });
      }
    };
  let set_down = set_from.clone();
  let set_move = set_from;
  let s_move = session.clone();
  let knob_d = 12.0 + press * 4.0 + hover * 1.0;
  let track = div()
    .id(SharedString::from(key.clone()))
    .relative()
    .w(px(track_w))
    .h(px(24.))
    .flex()
    .items_center()
    .child(v.anchors.track(key.clone()))
    .child(
      div()
        .absolute()
        .left_0()
        .right_0()
        .h(px(4.))
        .rounded_full()
        .bg(t.hairline),
    )
    .child({
      // The fill is painted at its exact (sub-pixel) width, not laid out.
      let accent = t.accent;
      gpui::canvas(
        |_, _, _| {},
        move |b, (), window, _| {
          let y = b.origin.y + (b.size.height - px(4.)) / 2.0;
          window.paint_quad(
            gpui::fill(
              Bounds::new(
                gpui::point(b.origin.x, y),
                size(px(track_w * share), px(4.)),
              ),
              accent,
            )
            .corner_radii(px(2.)),
          );
        },
      )
      .absolute()
      .inset_0()
    })
    .child({
      // The knob slides and grows as a picture: laid out on whole pixels,
      // the rest an offset; hover and press scale it.
      let (x, dx) = split_px(track_w * share - 8.0);
      lithe::layer(
        div()
          .absolute()
          .left(px(x))
          .top(px(4.))
          .size(px(16.))
          .flex()
          .items_center()
          .justify_center()
          .child(
            div()
              .size(px(12.))
              .rounded_full()
              .bg(gpui::white())
              .shadow(float_shadow(0.5)),
          ),
      )
      .offset(dx, 0.0)
      .scale(knob_d / 12.0)
    })
    .on_mouse_down(MouseButton::Left, move |ev, _, cx| {
      set_down(ev.position.x, &anchors, &s_down, cx);
    })
    .on_mouse_move(move |ev, _, cx| {
      if ev.pressed_button == Some(MouseButton::Left) {
        set_move(ev.position.x, &anchors2, &s_move, cx);
      }
    })
    .on_scroll(move |ev: &ScrollEvent, _, cx| {
      let lines = match ev.delta {
        ScrollDelta::Lines(l) => l.y,
        ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
      };
      s_wheel.update(cx, |s, cx| {
        let mut st = s.settings.style(tool);
        let v = knob.get(&st) + lines.signum() * if knob == Knob::Font { 2.0 } else { 1.0 };
        knob.set(&mut st, v);
        s.set_style(tool, st, cx);
      });
      cx.stop_propagation();
    });
  let _ = k2;
  div()
    .flex()
    .items_center()
    .justify_between()
    .h(px(36.))
    .child(
      div()
        .w(px(62.))
        .text_size(px(12.))
        .text_color(t.text_dim)
        .child(knob.name(tool)),
    )
    .child(interactive(&key, track, cx))
    .child(div().w(px(26.)).flex().justify_end().child(readout))
    .into_any_element()
}

fn switch(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  label: &'static str,
  on: bool,
  cx: &mut Context<Overlay>,
  flip: fn(&mut Style),
) -> AnyElement {
  let t = v.theme;
  let key = format!("switch:{}:{label}", tool.icon());
  let style = lithe::widgets::ToggleStyle {
    off: t.hairline,
    on: t.accent,
    knob: gpui::white(),
    knob_shadow: float_shadow(0.4),
  };
  let tg = lithe::widgets::toggle(v, &key, on, style);
  let s2 = session.clone();
  let el = div()
    .id(SharedString::from(key.clone()))
    .flex()
    .items_center()
    .gap_2()
    .pr_2()
    .child(tg)
    .child(div().text_size(px(12.)).text_color(t.text).child(label))
    .on_click(move |_, _, cx| {
      s2.update(cx, |s, cx| {
        let mut st = s.settings.style(tool);
        flip(&mut st);
        s.set_style(tool, st, cx);
      });
    });
  interactive(&key, el, cx).into_any_element()
}

/// The font family of text, chosen from the installed ones.
fn font_row(
  v: &mut Overlay,
  session: &Entity<Session>,
  st: &Style,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let chosen = v.fonts.iter().position(|f| f.as_ref() == st.font_family);
  let style = lithe::SelectStyle {
    field: t.hover,
    field_hover: Hsla {
      a: t.hover.a * 2.0,
      ..t.hover
    },
    panel: t.raised,
    row_hover: t.hover,
    text: t.text,
    dim: t.text_dim,
    mark: t.accent,
    hairline: t.hairline,
    font_size: 12.5,
    row: 28.0,
    radius: 7.0,
    panel_radius: 10.0,
    max_rows: 10,
    opens: lithe::Opens::Around,
    scrollbar: lithe::ScrollbarStyle::default(),
  };
  let names = v.fonts.clone();
  let state = v.font_select.clone();
  let anchors = v.anchors.clone();
  let s2 = session.clone();
  let sel = lithe::select(
    v,
    "font",
    &state,
    &anchors,
    &v.bars.clone(),
    &names,
    chosen,
    tr().font.into(),
    &style,
    40,
    cx,
    |this, cx| {
      this.font_select.toggle();
      cx.notify();
    },
    move |this, i, cx| {
      if let Some(name) = this.fonts.get(i).cloned() {
        s2.update(cx, |s, cx| {
          let mut st = s.settings.style(Tool::Text);
          st.font_family = name.to_string();
          s.set_style(Tool::Text, st, cx);
        });
      }
      this.font_select.close();
      cx.notify();
    },
  );
  div()
    .flex()
    .items_center()
    .justify_between()
    .h(px(36.))
    .child(
      div()
        .w(px(62.))
        .text_size(px(12.))
        .text_color(t.text_dim)
        .child(tr().font),
    )
    .child(div().w(px(PANEL_W - 24.0 - 66.0)).child(sel))
    .into_any_element()
}

fn looks(
  v: &mut Overlay,
  session: &Entity<Session>,
  st: &Style,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let images = session.read(cx).looks.clone();
  let mut row = div().flex().gap(px(6.)).h(px(60.)).items_center();
  for look in CursorLook::ALL {
    let k = format!("look:{}", look.name());
    let (hover, press) = hp(v, &k);
    let on = st.look == look;
    let s2 = session.clone();
    let img = images.get(&look).map(|l| l.image.clone());
    let chip = div()
      .id(SharedString::from(k.clone()))
      .w(px(52.))
      .h(px(56.))
      .rounded(px(8.))
      .flex()
      .flex_col()
      .items_center()
      .justify_center()
      .gap_1()
      .bg(if on {
        Hsla {
          a: 0.18,
          ..t.accent
        }
      } else {
        Hsla {
          a: t.hover.a * hover,
          ..t.hover
        }
      })
      .children(img.map(|i| gpui::img(i).size(px(24.))))
      .child(
        div()
          .text_size(px(10.5))
          .text_color(if on { t.accent } else { t.text_dim })
          .child(crate::i18n::look(look)),
      )
      .on_click(move |_, _, cx| {
        s2.update(cx, |s, cx| {
          let mut st = s.settings.style(Tool::Cursor);
          st.look = look;
          s.set_style(Tool::Cursor, st, cx);
        });
      });
    row = row.child(lithe::layer(interactive(&k, chip, cx)).scale(press_scale(press, 0.06)));
  }
  row.into_any_element()
}

/// Saved styles: click to use, right-click to forget, + to save the current one.
fn presets(
  v: &mut Overlay,
  session: &Entity<Session>,
  tool: Tool,
  cx: &mut Context<Overlay>,
) -> AnyElement {
  let t = v.theme;
  let list = session.read(cx).settings.presets(tool).to_vec();
  let current = session.read(cx).settings.style(tool);
  let mut row = div()
    .flex()
    .items_center()
    .gap(px(5.))
    .h(px(40.))
    .border_t_1()
    .border_color(t.hairline)
    .pt(px(6.))
    .child(
      div()
        .w(px(52.))
        .text_size(px(12.))
        .text_color(t.text_dim)
        .child(tr().presets),
    );
  for (i, p) in list.iter().enumerate() {
    let k = format!("preset:{}:{i}", tool.icon());
    let (hover, press) = hp(v, &k);
    let on = *p == current;
    let s2 = session.clone();
    let s3 = session.clone();
    let p2 = p.clone();
    let dot = (p.width.clamp(2.0, 14.0)).max(if tool.controls().font { 10.0 } else { 0.0 });
    let chip = div()
      .id(SharedString::from(k.clone()))
      .size(px(26.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .border_1()
      .border_color(if on { t.accent } else { t.hairline })
      .bg(Hsla {
        a: t.hover.a * hover,
        ..t.hover
      })
      .child(div().size(px(dot)).rounded_full().bg(ink(p.ink)))
      .on_click(move |_, _, cx| {
        let p = p2.clone();
        s2.update(cx, |s, cx| s.set_style(tool, p, cx));
      })
      .on_mouse_down(MouseButton::Right, move |_, _, cx| {
        s3.update(cx, |s, cx| s.remove_preset(tool, i, cx));
        cx.stop_propagation();
      });
    row = row.child(lithe::layer(interactive(&k, chip, cx)).scale(press_scale(press, 0.1)));
  }
  let k = format!("preset:{}:add", tool.icon());
  let (hover, _) = hp(v, &k);
  let s4 = session.clone();
  let add = div()
    .id(SharedString::from(k.clone()))
    .size(px(26.))
    .rounded(px(7.))
    .flex()
    .items_center()
    .justify_center()
    .bg(Hsla {
      a: t.hover.a * (0.6 + hover),
      ..t.hover
    })
    .child(lithe::widgets::icon("plus", 14.0, t.text_dim))
    .on_click(move |_, _, cx| s4.update(cx, |s, cx| s.save_preset(tool, cx)));
  row.child(interactive(&k, add, cx)).into_any_element()
}

/// A quiet strip of hints at the bottom of the screen under the pointer.
pub fn hint(
  v: &mut Overlay,
  session: &Entity<Session>,
  win: Bounds<Pixels>,
  cx: &mut Context<Overlay>,
) -> Option<AnyElement> {
  let s = session.read(cx);
  if !v.monitor.rect.contains(s.pointer) {
    return None;
  }
  let t = v.theme;
  let leaving = s.phase == Phase::Leaving;
  let take = if s.purpose == Purpose::Film {
    tr().record_it
  } else {
    tr().take_it
  };
  let items: Vec<(&'static str, &'static str, bool)> = match (&s.phase, &s.drag) {
    (Phase::Leaving, _) => v.last_hint.clone(),
    (Phase::Framing, _) if s.drag.is_none() => vec![
      (tr().click, take, false),
      (tr().drag, tr().own_frame, false),
      (tr().scroll, tr().bigger_smaller, false),
      (tr().ctrl_scroll, tr().zoom, false),
      ("Esc", tr().cancel, false),
    ],
    (_, Some(_)) => vec![
      ("Shift", tr().constrain, s.mods.shift),
      ("Alt", tr().from_centre, s.mods.alt),
      (tr().space, tr().move_it, s.mods.space),
      (
        "Ctrl",
        if s.settings.snap_always {
          tr().no_snapping
        } else {
          tr().snap
        },
        s.mods.ctrl,
      ),
    ],
    _ => return None,
  };
  v.last_hint.clone_from(&items);
  let shown = v
    .m
    .spring("hint.in", f32::from(u8::from(!leaving)), SpringCfg::DEFAULT);
  if items.is_empty() || (leaving && shown < 0.01) {
    return None;
  }
  let mut row = div()
    .flex()
    .items_center()
    .gap_3()
    .px_3()
    .h(px(28.))
    .rounded(px(9.))
    .bg(t.surface)
    .shadow(float_shadow(0.6));
  for (key, what, held) in items {
    let lit = v.m.spring(
      format!("hint.held:{key}"),
      f32::from(u8::from(held)),
      SpringCfg::SNAPPY,
    );
    row = row.child(
      div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(
          div()
            .px_1p5()
            .h(px(18.))
            .flex()
            .items_center()
            .rounded(px(5.))
            .bg(mix(t.hover, t.accent, lit))
            .text_size(px(11.))
            .text_color(mix(t.text, t.on_accent, lit))
            .child(key.to_string()),
        )
        .child(
          div()
            .text_size(px(11.5))
            .text_color(t.text_dim)
            .child(what.to_string()),
        ),
    );
  }
  Some(
    div()
      .absolute()
      .bottom(px(18.))
      .left_0()
      .w(win.size.width)
      .flex()
      .justify_center()
      .opacity(shown.clamp(0.0, 1.0) * 0.96)
      .child(row)
      .into_any_element(),
  )
}
