//! One overlay window per monitor. It shows its part of the session (the
//! frozen screen, veil, brackets, annotations, the dock) and turns input
//! into session calls in capture space. Windows are kept between sessions
//! (hidden), so Print Screen never waits for a window to be made.

use std::collections::HashMap;

use gpui::{
  AnyElement, App, AppContext, Bounds, Context, CursorStyle, Entity, FocusHandle, Focusable,
  InteractiveElement, IntoElement, KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton,
  MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollDelta,
  ScrollEvent, SharedString, Styled, Subscription, Window, canvas, div, point,
  prelude::FluentBuilder, px,
};
use lithe::{Anchors, Host, Motion, Pointer, SpringCfg, TextField, TextFieldEvent, TextFieldStyle};
use shutter_core::constrain::Mods;
use shutter_core::doc::{CursorLook, Handle, Measure, Shape, Style, Tool};
use shutter_core::export::LINE;
use shutter_core::targets::Kind;
use shutter_core::{Grip, Pt, Rect};

use crate::paint::{self, ItemArt, Xf};
use crate::platform::Monitor;
use crate::session::{Drag, PatchView, Phase, Purpose, Reading, Session};
use crate::theme::{Theme, VEIL, darkroom, filming, ink};

/// Zoom about a fixed point: `q` (capture) stays under `c` (window px).
#[derive(Clone, Copy, Debug)]
struct Zoom {
  target: f32,
  q: Pt,
  c: (f32, f32),
}

pub struct Overlay {
  pub monitor: Monitor,
  pub session: Option<Entity<Session>>,
  pub m: Motion,
  pub ptr: Pointer,
  pub anchors: Anchors,
  pub bars: lithe::Scrollbars,
  pub focus: FocusHandle,
  pub theme: Theme,
  zoom: Zoom,
  /// Panning by hand: the last window position.
  pan: Option<Point<Pixels>>,
  space: bool,
  seen_taken: u32,
  field: Option<(u64, Entity<TextField>, Subscription)>,
  observing: Vec<Subscription>,
  /// Which select (font family) is open, and its state.
  pub font_select: lithe::Select,
  pub fonts: Vec<SharedString>,
  /// The brackets as last drawn (they fade from there when cancelled).
  last_br: Option<Rect>,
  /// The hint strip as last shown (it fades out when leaving).
  /// The lines of text read last, also while they go out.
  lines: Vec<Rect>,
  pub last_hint: Vec<(&'static str, &'static str, bool)>,
  /// When a session was attached, until its first frame is drawn (traced).
  attached: Option<std::time::Instant>,
}

/// Size of measured things the paint closure needs (it can't borrow the session).
struct Frozen {
  cursors: HashMap<CursorLook, ((f32, f32), Pt)>,
  texts: HashMap<(String, u32), (f32, f32)>,
}

impl Measure for Frozen {
  fn text(&self, text: &str, style: &Style) -> (f32, f32) {
    self
      .texts
      .get(&(text.to_string(), style.font_size.to_bits()))
      .copied()
      .unwrap_or_else(|| {
        let longest = text
          .split('\n')
          .map(|l| l.chars().count())
          .max()
          .unwrap_or(0) as f32;
        (
          longest * style.font_size * 0.56,
          text.split('\n').count() as f32 * style.font_size * LINE,
        )
      })
  }

  fn cursor(&self, look: CursorLook) -> ((f32, f32), Pt) {
    self
      .cursors
      .get(&look)
      .copied()
      .unwrap_or(((32.0, 32.0), Pt::default()))
  }
}

impl Host for Overlay {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Focusable for Overlay {
  fn focus_handle(&self, _: &App) -> FocusHandle {
    self.focus.clone()
  }
}

impl Overlay {
  pub fn new(monitor: Monitor, fonts: Vec<SharedString>, cx: &mut Context<Self>) -> Self {
    let c = (
      monitor.rect.w / monitor.scale / 2.0,
      monitor.rect.h / monitor.scale / 2.0,
    );
    Overlay {
      zoom: Zoom {
        target: 1.0,
        q: monitor.rect.center(),
        c,
      },
      monitor,
      session: None,
      m: Motion::new(),
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      bars: lithe::Scrollbars::default(),
      focus: cx.focus_handle(),
      theme: darkroom(),
      pan: None,
      space: false,
      seen_taken: 0,
      field: None,
      observing: Vec::new(),
      font_select: lithe::Select::default(),
      fonts,
      last_br: None,
      lines: Vec::new(),
      last_hint: Vec::new(),
      attached: None,
    }
  }

  /// Show a new session (or none: draw nothing, ready to be hidden).
  pub fn attach(
    &mut self,
    session: Option<Entity<Session>>,
    reduced: bool,
    cx: &mut Context<Self>,
  ) {
    self.attached = session.as_ref().map(|_| std::time::Instant::now());
    self.m = Motion::new();
    self.m.set_reduced(reduced);
    self.ptr = Pointer::default();
    self.pan = None;
    self.space = false;
    self.seen_taken = 0;
    self.field = None;
    self.last_br = None;
    self.last_hint.clear();
    self.zoom = Zoom {
      target: 1.0,
      q: self.monitor.rect.center(),
      c: self.half(),
    };
    self.observing.clear();
    if let Some(s) = &session {
      self.observing.push(cx.observe(s, |_, _, cx| cx.notify()));
    }
    self.session = session;
    cx.notify();
  }

  fn half(&self) -> (f32, f32) {
    (
      self.monitor.rect.w / self.monitor.scale / 2.0,
      self.monitor.rect.h / self.monitor.scale / 2.0,
    )
  }

  /// The current transform (zoom as it is drawn now).
  fn xf(&mut self) -> Xf {
    let z = self
      .m
      .spring("zoom", self.zoom.target, SpringCfg::DEFAULT)
      .max(0.05);
    let s = self.monitor.scale;
    let r = self.monitor.rect;
    let mut o = Pt::new(
      self.zoom.q.x - self.zoom.c.0 * s / z,
      self.zoom.q.y - self.zoom.c.1 * s / z,
    );
    // Never show past the monitor's edges.
    let (vw, vh) = (r.w / z, r.h / z);
    o.x = o.x.clamp(r.x.min(r.right() - vw), r.x.max(r.right() - vw));
    o.y = o
      .y
      .clamp(r.y.min(r.bottom() - vh), r.y.max(r.bottom() - vh));
    if z <= 1.0 + 1e-3 {
      o = Pt::new(r.x, r.y);
    }
    Xf {
      origin: o,
      k: z / s,
    }
  }

  /// The transform without driving springs (input handlers).
  fn xf_now(&self) -> Xf {
    let z = self.m.value("zoom").unwrap_or(self.zoom.target).max(0.05);
    let s = self.monitor.scale;
    let r = self.monitor.rect;
    let mut o = Pt::new(
      self.zoom.q.x - self.zoom.c.0 * s / z,
      self.zoom.q.y - self.zoom.c.1 * s / z,
    );
    let (vw, vh) = (r.w / z, r.h / z);
    o.x = o.x.clamp(r.x.min(r.right() - vw), r.x.max(r.right() - vw));
    o.y = o
      .y
      .clamp(r.y.min(r.bottom() - vh), r.y.max(r.bottom() - vh));
    if z <= 1.0 + 1e-3 {
      o = Pt::new(r.x, r.y);
    }
    Xf {
      origin: o,
      k: z / s,
    }
  }

  fn to_capture(&self, p: Point<Pixels>) -> Pt {
    self.xf_now().back(p)
  }

  fn unit(&self) -> f32 {
    1.0 / self.xf_now().k
  }

  fn mods(&self, m: gpui::Modifiers) -> Mods {
    Mods {
      shift: m.shift,
      alt: m.alt,
      ctrl: m.control,
      space: self.space,
    }
  }

  /// Zoom by `steps` (positive: in) about window point `at`.
  fn zoom_by(&mut self, steps: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
    let q = self.to_capture(at);
    let t = (self.zoom.target * 1.25f32.powf(steps)).clamp(1.0, 32.0);
    self.zoom = Zoom {
      target: t,
      q,
      c: (f32::from(at.x), f32::from(at.y)),
    };
    cx.notify();
  }

  fn zoom_reset(&mut self, cx: &mut Context<Self>) {
    self.zoom.target = 1.0;
    cx.notify();
  }

  fn with_session(
    &self,
    cx: &mut Context<Self>,
    f: impl FnOnce(&mut Session, &mut Context<Session>),
  ) {
    if let Some(s) = &self.session {
      s.update(cx, f);
    }
  }

  // -------------------------------------------------------------------------
  // Input

  fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    if ev.button == MouseButton::Middle
      || (ev.button == MouseButton::Left && self.space && !self.drawing(cx))
    {
      self.pan = Some(ev.position);
      return;
    }
    let p = self.to_capture(ev.position);
    let unit = self.unit();
    let mods = self.mods(ev.modifiers);
    match ev.button {
      MouseButton::Left => {
        self.with_session(cx, |s, cx| s.press(p, ev.click_count, unit, mods, cx));
      }
      MouseButton::Right => self.with_session(cx, super::session::Session::back),
      _ => {}
    }
  }

  fn drawing(&self, cx: &App) -> bool {
    self
      .session
      .as_ref()
      .is_some_and(|s| s.read(cx).drag.is_some())
  }

  fn on_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
    // A drag's moves come through `lithe::captured` (over the dock too).
    if !self.held(cx) {
      self.moved(ev, cx);
    }
  }

  /// Whether a drag (or a pan, or a press that may become one) is under way.
  fn held(&self, cx: &App) -> bool {
    self.pan.is_some() || self.session.as_ref().is_some_and(|s| s.read(cx).held())
  }

  fn moved(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
    if let Some(last) = self.pan {
      let d = ev.position - last;
      let z = self.m.value("zoom").unwrap_or(self.zoom.target).max(0.05);
      let s = self.monitor.scale;
      self.zoom.q = Pt::new(
        self.zoom.q.x - f32::from(d.x) * s / z,
        self.zoom.q.y - f32::from(d.y) * s / z,
      );
      self.pan = Some(ev.position);
      cx.notify();
      return;
    }
    let p = self.to_capture(ev.position);
    let unit = self.unit();
    let mods = self.mods(ev.modifiers);
    self.with_session(cx, |s, cx| s.pointer_moved(p, unit, mods, cx));
  }

  fn on_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
    if self.pan.take().is_some() {
      return;
    }
    if ev.button == MouseButton::Left {
      let p = self.to_capture(ev.position);
      self.with_session(cx, |s, cx| s.release(p, cx));
    }
  }

  fn on_wheel(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
    let lines = match ev.delta {
      ScrollDelta::Lines(l) => l.y,
      ScrollDelta::Pixels(p) => f32::from(p.y) / 40.0,
    };
    if lines.abs() < 1e-3 {
      return;
    }
    let framed = self
      .session
      .as_ref()
      .is_some_and(|s| s.read(cx).phase == Phase::Framed);
    if ev.modifiers.alt && framed {
      self.with_session(cx, |s, cx| s.resize_style(lines > 0.0, cx));
    } else if ev.modifiers.control || framed {
      self.zoom_by(lines.signum() * lines.abs().min(3.0), ev.position, cx);
    } else {
      self.with_session(cx, |s, cx| s.wheel(lines, cx));
    }
  }

  fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let Some(session) = self.session.clone() else {
      return;
    };
    let k = ev.keystroke.key.as_str();
    let m = ev.keystroke.modifiers;
    if session.read(cx).editing.is_some() {
      if k == "escape" {
        session.update(cx, |s, cx| s.edit(None, cx));
        window.focus(&self.focus, cx);
      }
      return;
    }
    let step = if m.shift { 10.0 } else { 1.0 };
    let pointer = window.mouse_position();
    session.update(cx, |s, cx| match (k, m.control, m.shift) {
      ("escape", ..) => s.back(cx),
      ("enter", ..) => s.confirm(cx),
      ("z", true, false) => s.undo(cx),
      ("z", true, true) | ("y", true, _) => s.redo(cx),
      ("c", true, _) => cx.emit(crate::session::SessionEvent::Copy),
      ("t", true, _) => cx.emit(crate::session::SessionEvent::Read),
      ("r", true, _) => s.record(cx),
      ("s", true, _) => cx.emit(crate::session::SessionEvent::SaveAs),
      ("a", true, _) => s.select_all(cx),
      ("d", true, _) => s.duplicate(cx),
      ("delete" | "backspace", ..) => s.delete(cx),
      ("left", ..) => s.nudge(-step, 0.0, cx),
      ("right", ..) => s.nudge(step, 0.0, cx),
      ("up", ..) => s.nudge(0.0, -step, cx),
      ("down", ..) => s.nudge(0.0, step, cx),
      ("tab", ..) => s.wheel(if m.shift { 1.0 } else { -1.0 }, cx),
      ("[", ..) => s.resize_style(false, cx),
      ("]", ..) => s.resize_style(true, cx),
      ("k", false, _) => s.copy_color(cx),
      ("v", false, _) => s.set_tool(None, cx),
      ("f", false, _) => {
        if let Some(t) = s.tool.filter(|t| t.controls().fill) {
          let mut st = s.settings.style(t);
          st.fill = !st.fill;
          s.set_style(t, st, cx);
        }
      }
      (d, false, false)
        if d.len() == 1 && ('1'..='8').contains(&d.chars().next().unwrap_or(' ')) =>
      {
        s.pick_ink(
          d.chars().next().and_then(|c| c.to_digit(10)).unwrap_or(1) as usize - 1,
          cx,
        );
      }
      (key, false, _) => {
        if let Some(t) = Tool::ALL.iter().find(|t| t.key() == key) {
          s.set_tool(Some(*t), cx);
        }
      }
      _ => {}
    });
    match (k, m.control) {
      ("space", _) => {
        self.space = true;
        let mods = self.mods(m);
        session.update(cx, |s, cx| s.modifiers(mods, cx));
      }
      ("0", true) => self.zoom_reset(cx),
      ("=" | "+", true) => self.zoom_by(1.0, pointer, cx),
      ("-", true) => self.zoom_by(-1.0, pointer, cx),
      _ => {}
    }
  }

  fn on_key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
    if ev.keystroke.key == "space" {
      self.space = false;
      let mods = self.mods(ev.keystroke.modifiers);
      self.with_session(cx, |s, cx| s.modifiers(mods, cx));
    }
  }

  fn on_mods(&mut self, ev: &ModifiersChangedEvent, _: &mut Window, cx: &mut Context<Self>) {
    let mods = self.mods(ev.modifiers);
    self.with_session(cx, |s, cx| s.modifiers(mods, cx));
  }

  // -------------------------------------------------------------------------
  // Text editing

  fn sync_field(
    &mut self,
    window: &mut Window,
    cx: &mut Context<Self>,
    xf: Xf,
  ) -> Option<AnyElement> {
    let session = self.session.clone()?;
    let s = session.read(cx);
    let Some(id) = s.editing else {
      if self.field.take().is_some() {
        window.focus(&self.focus, cx);
      }
      return None;
    };
    let item = s.doc.get(id)?.clone();
    let Shape::Text { at, text } = &item.shape else {
      return None;
    };
    if !self.monitor.rect.contains(*at) {
      self.field = None;
      return None;
    }
    let st = item.style.clone();
    let fs = st.font_size * xf.k;
    let color = if st.fill {
      ink(st.ink.on())
    } else {
      ink(st.ink)
    };
    let style = TextFieldStyle {
      text: color,
      placeholder: gpui::Hsla { a: 0.5, ..color },
      selection: gpui::Hsla {
        a: 0.35,
        ..self.theme.accent
      },
      caret: self.theme.accent,
      font: gpui::Font {
        weight: gpui::FontWeight::SEMIBOLD,
        ..gpui::font(st.font_family.clone())
      },
      font_size: fs,
      line_height: fs * LINE,
      min_lines: 1,
      max_lines: 400,
      padding_x: 0.0,
      padding_y: 0.0,
      scrollbar: lithe::ScrollbarStyle::default(),
    };
    if self.field.as_ref().is_none_or(|(fid, ..)| *fid != id) {
      let initial = text.clone();
      let field = cx.new(|cx| {
        let mut f = TextField::new(style.clone(), window, cx)
          .multiline()
          .placeholder(crate::i18n::tr().type_here);
        f.set_text(&initial, cx);
        f
      });
      let sess = session.clone();
      let sub = cx.subscribe(&field, move |_, field, e: &TextFieldEvent, cx| {
        let text = field.read(cx).text().to_string();
        match e {
          TextFieldEvent::Changed => sess.update(cx, |s, cx| s.set_text(id, &text, cx)),
          TextFieldEvent::Submitted => sess.update(cx, |s, cx| s.edit(None, cx)),
        }
      });
      let fh = field.read(cx).focus_handle(cx);
      window.focus(&fh, cx);
      self.field = Some((id, field, sub));
    } else if let Some((_, f, _)) = &self.field {
      f.update(cx, |f, cx| f.set_style(style, cx));
    }
    let (_, field, _) = self.field.as_ref()?;
    let s = session.read(cx);
    let (w, _) = s.text(text, &st);
    let at_w = xf.p(*at);
    let width = (w * xf.k + fs * 1.5).max(fs * 3.0);
    Some(
      div()
        .absolute()
        .left(at_w.x)
        .top(at_w.y)
        .w(px(width))
        .occlude()
        .cursor(CursorStyle::IBeam)
        .child(field.clone())
        .into_any_element(),
    )
  }
}

/// A cursor for what is under the pointer.
fn cursor_for(s: &Session) -> CursorStyle {
  if s.phase != Phase::Framed {
    return CursorStyle::Crosshair;
  }
  if s.picking {
    return CursorStyle::Crosshair;
  }
  match &s.drag {
    Some(Drag::Items { .. }) => return CursorStyle::ClosedHand,
    Some(Drag::Frame { grip, .. }) => return grip_cursor(*grip),
    Some(Drag::Handle { handle, .. }) => return handle_cursor(*handle, true),
    Some(_) => return CursorStyle::Crosshair,
    None => {}
  }
  // Handles and box edges answer before any tool: they resize what is there.
  if let Some((_, h)) = s.handle_at(s.pointer) {
    return handle_cursor(h, false);
  }
  match s.tool {
    Some(Tool::Text) => CursorStyle::IBeam,
    Some(_) => CursorStyle::Crosshair,
    None => {
      let reach = 7.0 * s.unit;
      if s.doc.hit(s.pointer, reach, s).is_some() {
        CursorStyle::OpenHand
      } else if let Some(g) = s.frame.and_then(|f| Grip::at(&f, s.pointer, reach)) {
        grip_cursor(g)
      } else {
        CursorStyle::Crosshair
      }
    }
  }
}

/// The cursor over (or dragging) an item's handle: a box's sides and
/// corners resize, a cursor's corner scales, a line's ends and a step's tail
/// move.
fn handle_cursor(h: Handle, held: bool) -> CursorStyle {
  match h {
    Handle::Box(g) => grip_cursor(g),
    Handle::Scale => CursorStyle::ResizeUpLeftDownRight,
    Handle::Start | Handle::End | Handle::Tail if held => CursorStyle::ClosedHand,
    Handle::Start | Handle::End | Handle::Tail => CursorStyle::OpenHand,
  }
}

fn grip_cursor(g: Grip) -> CursorStyle {
  match g {
    Grip::N | Grip::S => CursorStyle::ResizeUpDown,
    Grip::E | Grip::W => CursorStyle::ResizeLeftRight,
    Grip::NW | Grip::SE => CursorStyle::ResizeUpLeftDownRight,
    Grip::NE | Grip::SW => CursorStyle::ResizeUpRightDownLeft,
    Grip::Inside => CursorStyle::OpenHand,
  }
}

impl Render for Overlay {
  #[expect(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
  )]
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let root = div()
      .size_full()
      .relative()
      .font_family(crate::theme::UI_FONT)
      .key_context("Overlay");
    let Some(session) = self.session.clone() else {
      return root.into_any_element();
    };
    if let Some(at) = self.attached.take() {
      let index = self.monitor.index;
      crate::platform::trace(|| {
        format!(
          "overlay {index}: first frame {:?} after attach",
          at.elapsed()
        )
      });
    }
    let films = session.read(cx).purpose == Purpose::Film;
    self.theme = if films { filming() } else { darkroom() };
    let t = self.theme;
    let xf = self.xf();
    let win = Bounds {
      origin: point(px(0.), px(0.)),
      size: window.viewport_size(),
    };

    // Measure text for the document (the export uses the same sizes).
    {
      let s = session.read(cx);
      let mut sizes = s.sizes.borrow_mut();
      for it in &s.doc.items {
        if let Shape::Text { text, .. } = &it.shape
          && sizes.get(text, &it.style).is_none()
        {
          sizes.put(
            text,
            &it.style,
            paint::measure_text(window, text, &it.style),
          );
        }
      }
    }

    let s = session.read(cx);
    let phase = s.phase;
    let leaving = self.m.spring(
      "leave",
      f32::from(u8::from(phase == Phase::Leaving)),
      SpringCfg::MORPH,
    );
    if s.taken > self.seen_taken {
      self.seen_taken = s.taken;
      self.m.kick("iris", 7.0);
    }
    let iris = self
      .m
      .spring("iris", 0.0, SpringCfg::PLAYFUL)
      .clamp(-0.5, 1.0);
    let veil_a = self.m.spring_from("veil", 0.0, VEIL, SpringCfg::DEFAULT) + iris.max(0.0) * 0.28;

    // The brackets: a rect spring in capture space (so zooming keeps them on the picture).
    let held = s.drag.is_some();
    let shown = s.shown_frame();
    let cfg = if held || s.phase == Phase::Framed {
      SpringCfg::SNAPPY
    } else {
      SpringCfg::DEFAULT
    };
    let br = shown
      .or(self.last_br.filter(|_| phase == Phase::Leaving))
      .map(|f| {
        let m = &mut self.m;
        let mr = self.monitor.rect;
        let x = m.px_from("br.x", mr.x, f.x, cfg);
        let y = m.px_from("br.y", mr.y, f.y, cfg);
        let r = m.px_from("br.r", mr.right(), f.right(), cfg);
        let b = m.px_from("br.b", mr.bottom(), f.bottom(), cfg);
        let inset = -iris.max(0.0) * 5.0 / xf.k;
        Rect::new(
          x - inset,
          y - inset,
          (r - x + 2.0 * inset).max(0.0),
          (b - y + 2.0 * inset).max(0.0),
        )
      });

    if shown.is_some() {
      self.last_br = shown;
    }
    let fade = (1.0 - leaving).clamp(0.0, 1.0);

    // Snapshot what the canvas needs.
    let shot = s.shot.clone();
    let items = s.doc.items.clone();
    let doc = s.doc.clone();
    let selected = s.selected.clone();
    let editing = s.editing;
    let guides = s.guides.clone();
    let rays = s.rays;
    let pointer = s.pointer;
    let frozen = std::rc::Rc::new(Frozen {
      cursors: s.looks.keys().map(|k| (*k, s.cursor(*k))).collect(),
      texts: s
        .doc
        .items
        .iter()
        .filter_map(|i| match &i.shape {
          Shape::Text { text, .. } => Some((
            (text.clone(), i.style.font_size.to_bits()),
            s.text(text, &i.style),
          )),
          _ => None,
        })
        .collect(),
    });
    // Effect patches, with how far each has "developed": a smart erase
    // shows the colour around it until its fill is ready, then the colour
    // fades off the result.
    let patches: HashMap<u64, (PatchView, f32)> = items
      .iter()
      .filter_map(|i| {
        let p = s.patch_for(i)?;
        let developed = self.m.spring(
          format!("develop:{}", i.id),
          f32::from(u8::from(p.fresh)),
          SpringCfg::DEFAULT,
        );
        Some((i.id, (p, developed)))
      })
      .collect();
    let looks: HashMap<CursorLook, (std::sync::Arc<gpui::RenderImage>, Pt)> = s
      .looks
      .iter()
      .map(|(k, l)| (*k, (l.image.clone(), l.hot)))
      .collect();
    let show_loupe = s.settings.loupe
      && self.monitor.rect.contains(pointer)
      && (phase == Phase::Framing
        || matches!(s.drag, Some(Drag::NewFrame { .. } | Drag::Frame { .. }))
        || s.picking
        || s.tool == Some(Tool::Measure))
      && leaving <= 0.01;
    let hint_target = (phase == Phase::Framed
      && s.tool.is_none()
      && s.drag.is_none()
      && s.frame.is_some_and(|f| !f.contains(pointer)))
    .then(|| s.chain.first().map(|t| t.rect))
    .flatten();
    let target_label = (phase == Phase::Framing)
      .then(|| s.target().map(|t| (t.kind, t.label.clone())))
      .flatten();
    let frame = s.frame;
    let cursor = cursor_for(s);
    let tray = crate::platform::tray_rect();

    // Leaving: the picture flies to the tray, the rest fades. A recording
    // has only begun.
    let flight = frame.filter(|_| leaving > 0.001 && !films).map(|f| {
      let to = tray.unwrap_or(Rect::new(
        self.monitor.work.right() - 40.0,
        self.monitor.work.bottom() - 30.0,
        24.0,
        24.0,
      ));
      let fb = xf.r(f);
      let tb = xf.r(to);
      let now = lithe::lerp_bounds(fb, tb, leaving.clamp(0.0, 1.0));
      lithe::expansion::zoom(fb, now)
    });

    // What was read lights up, line by line, for as long as it is said.
    let glow = match &s.reading {
      Reading::Copied(lines, _) if phase == Phase::Framed => {
        self.lines.clone_from(lines);
        1.0
      }
      _ => 0.0,
    };
    let glow = self.m.spring("read.glow", glow, SpringCfg::DEFAULT);
    let lines = if glow > 0.01 {
      self.lines.clone()
    } else {
      Vec::new()
    };

    let theme = t;
    let base_items = items.clone();
    let base_doc = doc.clone();
    let base_patches = patches.clone();
    let base_looks = looks.clone();
    let measured = frozen.clone();
    let paint_items = move |window: &mut Window,
                            cx: &mut App,
                            xf: Xf,
                            clip: Option<Bounds<Pixels>>| {
      let draw = |window: &mut Window, cx: &mut App| {
        for it in &base_items {
          let art = ItemArt {
            doc: &base_doc,
            measure: &*measured,
            patch: base_patches.get(&it.id).cloned(),
            look: base_looks.get(&it.style.look).cloned(),
            editing: editing == Some(it.id),
          };
          paint::item(window, cx, xf, it, &art);
        }
      };
      match clip {
        Some(c) => window.with_content_mask(Some(gpui::ContentMask { bounds: c }), |w| draw(w, cx)),
        None => draw(window, cx),
      }
    };
    let paint_items = std::rc::Rc::new(paint_items);
    let pi = paint_items.clone();
    let shot2 = shot.clone();
    let sel_items = items.clone();
    let fly = flight.is_some();
    let gone = phase == Phase::Leaving;
    let scene = canvas(
      |_, _, _| {},
      move |bounds, (), window, cx| {
        // Leaving, the live screen shows through: only the closing motion
        // is drawn over it.
        if !gone {
          paint::screen(window, xf, &shot2);
        }
        if !fly {
          pi(window, cx, xf, None);
        }
        let hole = br.map(|r| xf.r(r));
        paint::veil(
          window,
          bounds,
          hole,
          veil_a * (1.0 - leaving.clamp(0.0, 1.0)),
        );
        if fly {
          return;
        }
        if let Some(h) = hint_target {
          paint::brackets(window, xf.r(h), 1.5, 0.55);
        }
        if let Some(b) = br {
          let weight = if held { 3.0 } else { 2.5 };
          paint::brackets(window, xf.r(b), weight, fade);
        }
        for it in sel_items
          .iter()
          .filter(|i| selected.contains(&i.id) && editing != Some(i.id))
        {
          paint::selection(window, xf, it, &*frozen, &theme);
        }
        paint::found(window, xf, &lines, glow, &theme);
        paint::guides(window, bounds, xf, &guides, &theme);
        if let Some(r) = &rays {
          paint::rays(window, cx, xf, pointer, r, &theme);
        }
        if show_loupe {
          let (lw, lh) = paint::loupe_size();
          let c = xf.p(pointer);
          let mut at = point(c.x + px(22.0), c.y + px(22.0));
          if f32::from(at.x) + lw > f32::from(bounds.size.width) - 8.0 {
            at.x = c.x - px(22.0 + lw);
          }
          if f32::from(at.y) + lh > f32::from(bounds.size.height) - 8.0 {
            at.y = c.y - px(22.0 + lh);
          }
          paint::loupe(window, cx, at, &shot2, pointer, &theme);
        }
      },
    )
    // Out of the flow: the dock and readouts must never take its room.
    .absolute()
    .inset_0();

    // The picture in flight: the frame's pixels and annotations as one layer.
    let picture = flight.zip(frame).map(|((scale, origin), f)| {
      let shot3 = shot.clone();
      let pi = paint_items.clone();
      let clip = xf.r(f);
      let vel = self.m.velocity("leave").unwrap_or(0.0);
      let el = canvas(
        |_, _, _| {},
        move |_, (), window, cx| {
          window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |w| {
            paint::screen(w, xf, &shot3);
          });
          pi(window, cx, xf, Some(clip));
        },
      )
      .size_full();
      lithe::layer(div().absolute().inset_0().child(el))
        .scale(scale)
        .origin(origin)
        .zoom_blur(lithe::streak(vel) * 0.3)
        .opacity((1.0 - (leaving - 0.75).max(0.0) * 4.0).clamp(0.0, 1.0))
    });

    // Readouts: the frame's size (rolling digits), the target's name.
    let readout_here =
      br.and_then(|b| session.read(cx).readout_monitor(&b)) == Some(self.monitor.index);
    let readout = br.filter(|_| fade > 0.01 && readout_here).map(|b| {
      let wb = xf.r(b);
      let dims = format!("{} × {}", b.w.round(), b.h.round());
      let digits = lithe::widgets::rolling_text(
        self,
        "dims",
        &dims,
        12.0,
        t.text,
        crate::theme::MONO_FONT,
        SpringCfg::SNAPPY,
      );
      let label = target_label.as_ref().map(|(k, l)| match k {
        Kind::Element => crate::i18n::tr().part.to_string(),
        Kind::Window if l.is_empty() => crate::i18n::tr().window.to_string(),
        Kind::Window => l.clone(),
        Kind::Screen => crate::i18n::tr().screen.to_string(),
        Kind::Desktop => crate::i18n::tr().all_screens.to_string(),
      });
      let below = f32::from(wb.bottom()) + 34.0 < f32::from(win.size.height);
      let top = if below {
        f32::from(wb.bottom()) + 8.0
      } else {
        (f32::from(wb.origin.y) - 30.0).max(6.0)
      };
      // It follows the brackets, which are drawn sub-pixel: layout takes the
      // whole pixels, a layer offset the rest.
      let (left, dx) = crate::dock::split_px(f32::from(wb.origin.x).max(6.0));
      let (top, dy) = crate::dock::split_px(top);
      let pill = div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .opacity(fade * fade)
        .flex()
        .gap_1p5()
        .items_center()
        .h(px(22.0))
        .px_2()
        .rounded(px(7.0))
        .bg(t.surface)
        .text_color(t.text)
        .child(digits)
        .when_some(label, |d, l| {
          d.child(
            div()
              .text_size(px(11.5))
              .text_color(t.text_dim)
              .max_w(px(260.0))
              .truncate()
              .child(l),
          )
        });
      lithe::layer(pill).offset(dx, dy)
    });

    // Compute the patches asked for while reading them (in the background).
    session.update(cx, Session::run_patches);
    let field = self.sync_field(window, cx, xf);
    let dock = crate::dock::dock(self, &session, xf, win, window, cx);
    let hint = crate::dock::hint(self, &session, win, cx);

    let root = root
      .cursor(cursor)
      .child(lithe::press_guard(cx))
      .child(lithe::captured(
        cx,
        self.held(cx),
        |v: &mut Self, ev, cx| v.moved(ev, cx),
        |v: &mut Self, ev, cx| {
          if v.pan.take().is_none() && ev.button == MouseButton::Left {
            let p = v.to_capture(ev.position);
            v.with_session(cx, |s, cx| s.release(p, cx));
          }
        },
      ))
      .child(div().size_0().track_focus(&self.focus))
      .on_key_down(cx.listener(Self::on_key))
      .on_key_up(cx.listener(Self::on_key_up))
      .on_modifiers_changed(cx.listener(Self::on_mods))
      .on_mouse_down(MouseButton::Left, cx.listener(Self::on_down))
      .on_mouse_down(MouseButton::Right, cx.listener(Self::on_down))
      .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_down))
      .on_mouse_move(cx.listener(Self::on_move))
      .on_mouse_up(MouseButton::Left, cx.listener(Self::on_up))
      .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_up))
      .on_scroll(cx.listener(Self::on_wheel))
      .child(scene)
      .children(picture)
      .children(readout)
      .children(field)
      .children(dock)
      .children(hint);
    if self.m.wants_frame() {
      window.request_animation_frame();
    }
    root.into_any_element()
  }
}
