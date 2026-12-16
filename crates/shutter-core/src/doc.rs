//! Annotations: what is drawn over the frozen screen, in capture space.
//! The document is plain data; the app draws it with gpui and `export`
//! renders it into the picture, from the same geometry helpers.

use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

use crate::geom::{Grip, Pt, Rect};

/// Straight RGBA, serialised as `#RRGGBBAA`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub [u8; 4]);

impl Color {
  pub const WHITE: Color = Color([255, 255, 255, 255]);
  pub const INK: Color = Color([0x15, 0x15, 0x15, 255]);
  pub const MARKER: Color = Color([0xF2, 0x49, 0x3B, 255]);
  pub const SAFELIGHT: Color = Color([0xFF, 0xB5, 0x47, 255]);

  /// The annotation inks offered in every style panel.
  pub const INKS: [Color; 8] = [
    Color::MARKER,
    Color::SAFELIGHT,
    Color([0x34, 0xC7, 0x7B, 255]),
    Color([0x3B, 0x8B, 0xF6, 255]),
    Color([0x8E, 0x6C, 0xF0, 255]),
    Color([0xE9, 0x48, 0x9D, 255]),
    Color::WHITE,
    Color::INK,
  ];

  #[must_use]
  pub fn hex(self) -> String {
    let [r, g, b, a] = self.0;
    if a == 255 {
      format!("#{r:02X}{g:02X}{b:02X}")
    } else {
      format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
  }

  #[must_use]
  pub fn parse(s: &str) -> Option<Color> {
    let h = s.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
      6 => Some(Color([byte(0)?, byte(2)?, byte(4)?, 255])),
      8 => Some(Color([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
      _ => None,
    }
  }

  #[must_use]
  pub fn with_alpha(self, a: u8) -> Color {
    let [r, g, b, _] = self.0;
    Color([r, g, b, a])
  }

  /// Relative luminance 0..1 (sRGB, WCAG).
  #[must_use]
  pub fn luminance(self) -> f32 {
    let lin = |c: u8| {
      let c = f32::from(c) / 255.0;
      if c <= 0.04045 {
        c / 12.92
      } else {
        ((c + 0.055) / 1.055).powf(2.4)
      }
    };
    0.2126 * lin(self.0[0]) + 0.7152 * lin(self.0[1]) + 0.0722 * lin(self.0[2])
  }

  /// White or ink, whichever reads better on this colour.
  #[must_use]
  pub fn on(self) -> Color {
    if self.luminance() > 0.42 {
      Color::INK
    } else {
      Color::WHITE
    }
  }
}

impl Serialize for Color {
  fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&self.hex())
  }
}

impl<'de> Deserialize<'de> for Color {
  fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
    let s = String::deserialize(d)?;
    Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not a colour: {s}")))
  }
}

/// The drawing tools (and the kinds of annotation they make).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum Tool {
  Rect,
  Ellipse,
  Line,
  Arrow,
  Pen,
  Marker,
  Text,
  Step,
  Blur,
  Pixelate,
  /// Smart erase: the box is rebuilt from what surrounds it.
  Erase,
  /// Cover: the box is filled with the colour where the drag began.
  Cover,
  Cursor,
  Measure,
}

impl Tool {
  pub const ALL: [Tool; 14] = [
    Tool::Rect,
    Tool::Ellipse,
    Tool::Line,
    Tool::Arrow,
    Tool::Pen,
    Tool::Marker,
    Tool::Text,
    Tool::Step,
    Tool::Blur,
    Tool::Pixelate,
    Tool::Erase,
    Tool::Cover,
    Tool::Cursor,
    Tool::Measure,
  ];

  #[must_use]
  pub fn name(self) -> &'static str {
    match self {
      Tool::Rect => "Rectangle",
      Tool::Ellipse => "Ellipse",
      Tool::Line => "Line",
      Tool::Arrow => "Arrow",
      Tool::Pen => "Pen",
      Tool::Marker => "Highlighter",
      Tool::Text => "Text",
      Tool::Step => "Steps",
      Tool::Blur => "Blur",
      Tool::Pixelate => "Pixelate",
      Tool::Erase => "Erase",
      Tool::Cover => "Cover",
      Tool::Cursor => "Cursor",
      Tool::Measure => "Measure",
    }
  }

  /// The one key that picks it.
  #[must_use]
  pub fn key(self) -> &'static str {
    match self {
      Tool::Rect => "r",
      Tool::Ellipse => "e",
      Tool::Line => "l",
      Tool::Arrow => "a",
      Tool::Pen => "p",
      Tool::Marker => "h",
      Tool::Text => "t",
      Tool::Step => "n",
      Tool::Blur => "b",
      Tool::Pixelate => "x",
      Tool::Erase => "w",
      Tool::Cover => "o",
      Tool::Cursor => "c",
      Tool::Measure => "m",
    }
  }

  /// The icon's asset name.
  #[must_use]
  pub fn icon(self) -> &'static str {
    match self {
      Tool::Rect => "rect",
      Tool::Ellipse => "ellipse",
      Tool::Line => "line",
      Tool::Arrow => "arrow",
      Tool::Pen => "pen",
      Tool::Marker => "marker",
      Tool::Text => "text",
      Tool::Step => "step",
      Tool::Blur => "blur",
      Tool::Pixelate => "pixelate",
      Tool::Erase => "erase",
      Tool::Cover => "cover",
      Tool::Cursor => "cursor",
      Tool::Measure => "measure",
    }
  }

  /// Which style controls make sense for it.
  #[must_use]
  pub fn controls(self) -> Controls {
    let c = Controls::default();
    match self {
      Tool::Rect => Controls {
        ink: true,
        width: true,
        radius: true,
        fill: true,
        ..c
      },
      Tool::Ellipse => Controls {
        ink: true,
        width: true,
        fill: true,
        ..c
      },
      Tool::Line | Tool::Arrow | Tool::Pen | Tool::Marker => Controls {
        ink: true,
        width: true,
        ..c
      },
      Tool::Text => Controls {
        ink: true,
        font: true,
        fill: true,
        ..c
      },
      Tool::Step => Controls {
        ink: true,
        font: true,
        ..c
      },
      Tool::Blur | Tool::Pixelate => Controls {
        amount: true,
        radius: true,
        ..c
      },
      Tool::Erase => Controls { radius: true, ..c },
      Tool::Cover => Controls {
        ink: true,
        radius: true,
        ..c
      },
      Tool::Cursor => Controls { look: true, ..c },
      Tool::Measure => Controls { ink: true, ..c },
    }
  }

  /// The style a fresh install starts with.
  #[must_use]
  pub fn default_style(self) -> Style {
    let s = Style::default();
    match self {
      Tool::Marker => Style {
        ink: Color::SAFELIGHT,
        width: 18.0,
        ..s
      },
      Tool::Text => Style {
        font_size: 28.0,
        ..s
      },
      Tool::Step => Style {
        font_size: 22.0,
        ..s
      },
      Tool::Blur => Style {
        amount: 12.0,
        radius: 6.0,
        ..s
      },
      Tool::Pixelate => Style {
        amount: 10.0,
        radius: 0.0,
        ..s
      },
      Tool::Measure => Style {
        ink: Color::SAFELIGHT,
        width: 1.0,
        ..s
      },
      _ => s,
    }
  }

  /// Rectangle-like: drawn by dragging a box, resized by eight grips.
  #[must_use]
  pub fn is_boxy(self) -> bool {
    matches!(
      self,
      Tool::Rect
        | Tool::Ellipse
        | Tool::Blur
        | Tool::Pixelate
        | Tool::Erase
        | Tool::Cover
        | Tool::Measure
    )
  }
}

/// Which controls a tool's style panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
  clippy::struct_excessive_bools,
  reason = "one switch per control in a panel"
)]
pub struct Controls {
  pub ink: bool,
  pub width: bool,
  pub radius: bool,
  pub fill: bool,
  pub font: bool,
  pub amount: bool,
  pub look: bool,
}

/// What a cursor annotation looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CursorLook {
  /// The cursor the user had when the screen was captured.
  #[default]
  Own,
  Arrow,
  Hand,
  Beam,
}

impl CursorLook {
  pub const ALL: [CursorLook; 4] = [
    CursorLook::Own,
    CursorLook::Arrow,
    CursorLook::Hand,
    CursorLook::Beam,
  ];

  #[must_use]
  pub fn name(self) -> &'static str {
    match self {
      CursorLook::Own => "Yours",
      CursorLook::Arrow => "Arrow",
      CursorLook::Hand => "Hand",
      CursorLook::Beam => "Text",
    }
  }
}

/// How an annotation is drawn. One struct for every tool keeps presets and
/// the panel simple; each tool reads what it needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
  pub ink: Color,
  /// Stroke width in capture px.
  pub width: f32,
  /// Corner radius in capture px (rectangles, blur and pixelate boxes).
  pub radius: f32,
  /// Filled shapes; for text, a label behind it.
  pub fill: bool,
  pub font_size: f32,
  pub font_family: String,
  /// Blur strength / pixel block size.
  pub amount: f32,
  /// A soft shadow under strokes, so they read on any background.
  pub shadow: bool,
  pub look: CursorLook,
}

impl Default for Style {
  fn default() -> Self {
    Self {
      ink: Color::MARKER,
      width: 4.0,
      radius: 6.0,
      fill: false,
      font_size: 24.0,
      font_family: "Inter".into(),
      amount: 10.0,
      shadow: true,
      look: CursorLook::Own,
    }
  }
}

/// The geometry of one annotation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
  Rect(Rect),
  Ellipse(Rect),
  Line(Pt, Pt),
  Arrow(Pt, Pt),
  Pen(Vec<Pt>),
  Marker(Vec<Pt>),
  Text {
    at: Pt,
    text: String,
  },
  /// A numbered marker; the number comes from its order among steps.
  Step {
    at: Pt,
    tail: Option<Pt>,
  },
  Blur(Rect),
  Pixelate(Rect),
  /// Rebuilt from its surroundings (hides text on any background).
  Erase(Rect),
  /// A flat patch in the style's ink.
  Cover(Rect),
  /// The cursor, its hot spot at `at`, drawn `scale` times its captured size.
  Cursor {
    at: Pt,
    scale: f32,
  },
  Measure(Rect),
}

impl Shape {
  #[must_use]
  pub fn tool(&self) -> Tool {
    match self {
      Shape::Rect(_) => Tool::Rect,
      Shape::Ellipse(_) => Tool::Ellipse,
      Shape::Line(..) => Tool::Line,
      Shape::Arrow(..) => Tool::Arrow,
      Shape::Pen(_) => Tool::Pen,
      Shape::Marker(_) => Tool::Marker,
      Shape::Text { .. } => Tool::Text,
      Shape::Step { .. } => Tool::Step,
      Shape::Blur(_) => Tool::Blur,
      Shape::Pixelate(_) => Tool::Pixelate,
      Shape::Erase(_) => Tool::Erase,
      Shape::Cover(_) => Tool::Cover,
      Shape::Cursor { .. } => Tool::Cursor,
      Shape::Measure(_) => Tool::Measure,
    }
  }

  /// The box a boxy shape occupies.
  #[must_use]
  pub fn boxed(&self) -> Option<Rect> {
    match self {
      Shape::Rect(r)
      | Shape::Ellipse(r)
      | Shape::Blur(r)
      | Shape::Pixelate(r)
      | Shape::Erase(r)
      | Shape::Cover(r)
      | Shape::Measure(r) => Some(*r),
      _ => None,
    }
  }

  /// The same shape with its box replaced (boxy shapes only).
  #[must_use]
  pub fn with_box(&self, r: Rect) -> Shape {
    match self {
      Shape::Rect(_) => Shape::Rect(r),
      Shape::Ellipse(_) => Shape::Ellipse(r),
      Shape::Blur(_) => Shape::Blur(r),
      Shape::Pixelate(_) => Shape::Pixelate(r),
      Shape::Erase(_) => Shape::Erase(r),
      Shape::Cover(_) => Shape::Cover(r),
      Shape::Measure(_) => Shape::Measure(r),
      other => other.clone(),
    }
  }

  #[must_use]
  pub fn translate(&self, dx: f32, dy: f32) -> Shape {
    let d = Pt::new(dx, dy);
    match self {
      Shape::Line(a, b) => Shape::Line(a.add(d), b.add(d)),
      Shape::Arrow(a, b) => Shape::Arrow(a.add(d), b.add(d)),
      Shape::Pen(p) => Shape::Pen(p.iter().map(|q| q.add(d)).collect()),
      Shape::Marker(p) => Shape::Marker(p.iter().map(|q| q.add(d)).collect()),
      Shape::Text { at, text } => Shape::Text {
        at: at.add(d),
        text: text.clone(),
      },
      Shape::Step { at, tail } => Shape::Step {
        at: at.add(d),
        tail: tail.map(|t| t.add(d)),
      },
      Shape::Cursor { at, scale } => Shape::Cursor {
        at: at.add(d),
        scale: *scale,
      },
      boxy => boxy.with_box(boxy.boxed().unwrap_or_default().translate(dx, dy)),
    }
  }
}

/// One annotation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
  pub id: u64,
  pub shape: Shape,
  pub style: Style,
}

/// Sizes the app measures and the document cannot know by itself: text
/// extents (from the text system) and the captured cursor's size.
pub trait Measure {
  /// Width and height of `text` (lines split by `\n`) in this style, in capture px.
  fn text(&self, text: &str, style: &Style) -> (f32, f32);
  /// The cursor image's size and hot spot, in capture px, at scale 1.
  fn cursor(&self, look: CursorLook) -> ((f32, f32), Pt);
}

/// Padding of a text label (its filled box), relative to the font size.
pub const LABEL_PAD: f32 = 0.3;

impl Item {
  /// Where the item lies (for selection, hit tests, snapping), in capture px.
  #[must_use]
  pub fn bounds(&self, m: &dyn Measure) -> Rect {
    let pad = self.style.width / 2.0 + if self.style.shadow { 1.0 } else { 0.0 };
    match &self.shape {
      Shape::Line(a, b) | Shape::Arrow(a, b) => Rect::from_corners(*a, *b).inset(-pad),
      Shape::Pen(p) | Shape::Marker(p) => p
        .iter()
        .map(|q| Rect::new(q.x, q.y, 0.0, 0.0))
        .reduce(|a, b| a.union(&b))
        .unwrap_or_default()
        .inset(-pad),
      Shape::Text { at, text } => {
        let (w, h) = m.text(text, &self.style);
        let r = Rect::new(at.x, at.y, w, h);
        if self.style.fill {
          r.inset(-self.style.font_size * LABEL_PAD)
        } else {
          r
        }
      }
      Shape::Step { at, tail } => {
        let rr = step_radius(&self.style);
        let disc = Rect::new(at.x - rr, at.y - rr, rr * 2.0, rr * 2.0);
        tail.map_or(disc, |t| disc.union(&Rect::new(t.x, t.y, 0.0, 0.0)))
      }
      Shape::Cursor { at, scale } => {
        let ((w, h), hot) = m.cursor(self.style.look);
        Rect::new(
          at.x - hot.x * scale,
          at.y - hot.y * scale,
          w * scale,
          h * scale,
        )
      }
      boxy => boxy.boxed().unwrap_or_default(),
    }
  }

  /// Whether a press at `p` (with `tol` capture px of reach) takes this item.
  #[must_use]
  #[expect(
    clippy::many_single_char_names,
    reason = "geometry reads best as x, y, w, h"
  )]
  pub fn hit(&self, p: Pt, tol: f32, m: &dyn Measure) -> bool {
    let reach = tol + self.style.width / 2.0;
    match &self.shape {
      Shape::Line(a, b) | Shape::Arrow(a, b) => seg_dist(p, *a, *b) <= reach,
      Shape::Pen(pts) | Shape::Marker(pts) => {
        pts.windows(2).any(|w| seg_dist(p, w[0], w[1]) <= reach)
          || pts.first().is_some_and(|q| q.dist(p) <= reach)
      }
      Shape::Rect(r) if !self.style.fill => {
        r.inset(-reach).contains(p) && !r.inset(reach).contains(p)
      }
      Shape::Ellipse(r) if !self.style.fill => {
        let c = r.center();
        let (rx, ry) = (r.w / 2.0, r.h / 2.0);
        if rx < 1.0 || ry < 1.0 {
          return r.inset(-reach).contains(p);
        }
        // Normalised radius; compare the distance to the outline approximately.
        let d = Pt::new((p.x - c.x) / rx, (p.y - c.y) / ry).len();
        (d - 1.0).abs() * rx.min(ry) <= reach
      }
      Shape::Ellipse(r) => {
        let c = r.center();
        let (rx, ry) = ((r.w / 2.0).max(1.0), (r.h / 2.0).max(1.0));
        Pt::new((p.x - c.x) / rx, (p.y - c.y) / ry).len() <= 1.0 + tol / rx.min(ry)
      }
      Shape::Step { at, tail } => {
        at.dist(p) <= step_radius(&self.style) + tol
          || tail.is_some_and(|t| seg_dist(p, *at, t) <= tol + 2.0)
      }
      _ => self.bounds(m).inset(-tol).contains(p),
    }
  }
}

/// The radius of a step marker's disc.
#[must_use]
pub fn step_radius(style: &Style) -> f32 {
  style.font_size * 0.78
}

/// Distance from `p` to the segment `a`–`b`.
#[must_use]
pub fn seg_dist(p: Pt, a: Pt, b: Pt) -> f32 {
  let ab = b.sub(a);
  let len2 = ab.x * ab.x + ab.y * ab.y;
  if len2 < 1e-6 {
    return p.dist(a);
  }
  let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
  p.dist(a.add(ab.scale(t)))
}

/// An arrow's parts: the shaft ends where the head begins; the head is a
/// triangle (tip, left, right). Shared by the screen and the export.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn arrow_parts(a: Pt, b: Pt, width: f32) -> (Pt, [Pt; 3]) {
  let d = b.sub(a);
  let len = d.len().max(1e-3);
  let u = d.scale(1.0 / len);
  let n = Pt::new(-u.y, u.x);
  let head = (width * 3.6 + 8.0).min(len * 0.6);
  let half = head * 0.52;
  let base = b.sub(u.scale(head));
  // The shaft stops inside the head, so its round cap never shows past it.
  let shaft_end = b.sub(u.scale(head * 0.6));
  (
    shaft_end,
    [b, base.add(n.scale(half)), base.sub(n.scale(half))],
  )
}

/// The label a measurement shows: `W × H` (and the diagonal for slanted boxes).
#[must_use]
pub fn measure_label(r: &Rect) -> String {
  let (w, h) = (r.w.round() as i64, r.h.round() as i64);
  format!("{w} × {h}")
}

/// The document: annotations in paint order, plus where steps start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
  pub items: Vec<Item>,
  pub next_id: u64,
  pub first_step: u32,
}

impl Doc {
  pub fn add(&mut self, shape: Shape, style: Style) -> u64 {
    self.next_id += 1;
    let id = self.next_id;
    self.items.push(Item { id, shape, style });
    id
  }

  #[must_use]
  pub fn get(&self, id: u64) -> Option<&Item> {
    self.items.iter().find(|i| i.id == id)
  }

  pub fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
    self.items.iter_mut().find(|i| i.id == id)
  }

  pub fn remove(&mut self, ids: &[u64]) -> bool {
    let before = self.items.len();
    self.items.retain(|i| !ids.contains(&i.id));
    before != self.items.len()
  }

  /// The number a step shows: its place among the steps, from `first_step`.
  #[must_use]
  pub fn step_number(&self, id: u64) -> u32 {
    let n = self
      .items
      .iter()
      .filter(|i| matches!(i.shape, Shape::Step { .. }))
      .take_while(|i| i.id != id)
      .count();
    self.first_step.max(1) + n as u32
  }

  /// The number the next step will get.
  #[must_use]
  pub fn next_step(&self) -> u32 {
    let n = self
      .items
      .iter()
      .filter(|i| matches!(i.shape, Shape::Step { .. }))
      .count();
    self.first_step.max(1) + n as u32
  }

  /// The topmost item under `p`.
  #[must_use]
  pub fn hit(&self, p: Pt, tol: f32, m: &dyn Measure) -> Option<u64> {
    self
      .items
      .iter()
      .rev()
      .find(|i| i.hit(p, tol, m))
      .map(|i| i.id)
  }

  /// Move an item one step up or down the paint order.
  pub fn restack(&mut self, id: u64, up: bool) {
    let Some(i) = self.items.iter().position(|it| it.id == id) else {
      return;
    };
    let j = if up { i + 1 } else { i.wrapping_sub(1) };
    if j < self.items.len() {
      self.items.swap(i, j);
    }
  }
}

/// A handle on an item that can be dragged to reshape it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
  /// One of a box's eight grips.
  Box(Grip),
  /// A line's or arrow's start / end.
  Start,
  End,
  /// A step's tail tip.
  Tail,
  /// A cursor's scale (its bottom-right corner).
  Scale,
}

/// The handles an item offers, with their positions.
#[must_use]
pub fn handles(item: &Item, m: &dyn Measure) -> Vec<(Handle, Pt)> {
  match &item.shape {
    Shape::Line(a, b) | Shape::Arrow(a, b) => vec![(Handle::Start, *a), (Handle::End, *b)],
    Shape::Step { at, tail } => {
      let rr = step_radius(&item.style);
      let t = tail.unwrap_or(Pt::new(at.x + rr * 1.9, at.y + rr * 1.9));
      vec![(Handle::Tail, t)]
    }
    Shape::Cursor { .. } => {
      let b = item.bounds(m);
      vec![(Handle::Scale, Pt::new(b.right(), b.bottom()))]
    }
    s => s.boxed().map_or_else(Vec::new, |r| {
      [
        Grip::NW,
        Grip::N,
        Grip::NE,
        Grip::E,
        Grip::SE,
        Grip::S,
        Grip::SW,
        Grip::W,
      ]
      .into_iter()
      .map(|g| (Handle::Box(g), grip_point(&r, g)))
      .collect()
    }),
  }
}

/// Where a grip sits on a rectangle.
#[must_use]
pub fn grip_point(r: &Rect, g: Grip) -> Pt {
  let c = r.center();
  match g {
    Grip::NW => Pt::new(r.x, r.y),
    Grip::N => Pt::new(c.x, r.y),
    Grip::NE => Pt::new(r.right(), r.y),
    Grip::E => Pt::new(r.right(), c.y),
    Grip::SE => Pt::new(r.right(), r.bottom()),
    Grip::S => Pt::new(c.x, r.bottom()),
    Grip::SW => Pt::new(r.x, r.bottom()),
    Grip::W => Pt::new(r.x, c.y),
    Grip::Inside => c,
  }
}

/// Undo and redo as whole-document snapshots (documents are small).
#[derive(Clone, Debug, Default)]
pub struct History {
  undo: Vec<Doc>,
  redo: Vec<Doc>,
}

impl History {
  /// Remember `before` as the state to return to; a new change drops redo.
  pub fn record(&mut self, before: Doc) {
    if self.undo.last() == Some(&before) {
      return;
    }
    self.undo.push(before);
    if self.undo.len() > 200 {
      self.undo.remove(0);
    }
    self.redo.clear();
  }

  pub fn undo(&mut self, now: &mut Doc) -> bool {
    let Some(prev) = self.undo.pop() else {
      return false;
    };
    self.redo.push(std::mem::replace(now, prev));
    true
  }

  pub fn redo(&mut self, now: &mut Doc) -> bool {
    let Some(next) = self.redo.pop() else {
      return false;
    };
    self.undo.push(std::mem::replace(now, next));
    true
  }

  #[must_use]
  pub fn can_undo(&self) -> bool {
    !self.undo.is_empty()
  }

  #[must_use]
  pub fn can_redo(&self) -> bool {
    !self.redo.is_empty()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Fixed;
  impl Measure for Fixed {
    fn text(&self, text: &str, style: &Style) -> (f32, f32) {
      (
        text.len() as f32 * style.font_size * 0.5,
        style.font_size * 1.25,
      )
    }
    fn cursor(&self, _: CursorLook) -> ((f32, f32), Pt) {
      ((32.0, 32.0), Pt::new(2.0, 1.0))
    }
  }

  #[test]
  fn colours_round_trip_and_pick_readable_text() {
    assert_eq!(Color::parse("#F2493B"), Some(Color::MARKER));
    assert_eq!(
      Color::parse(&Color::MARKER.with_alpha(0x80).hex()),
      Some(Color::MARKER.with_alpha(0x80))
    );
    assert_eq!(Color::parse("F2493B"), None);
    assert_eq!(Color::WHITE.on(), Color::INK);
    assert_eq!(Color::INK.on(), Color::WHITE);
    let json = serde_json::to_string(&Style::default()).expect("a style serialises");
    let back: Style = serde_json::from_str(&json).expect("and comes back");
    assert_eq!(back, Style::default());
  }

  #[test]
  fn steps_number_by_order_and_renumber_on_delete() {
    let mut d = Doc::default();
    let a = d.add(
      Shape::Step {
        at: Pt::new(0.0, 0.0),
        tail: None,
      },
      Style::default(),
    );
    d.add(Shape::Rect(Rect::new(0.0, 0.0, 5.0, 5.0)), Style::default());
    let b = d.add(
      Shape::Step {
        at: Pt::new(9.0, 0.0),
        tail: None,
      },
      Style::default(),
    );
    let c = d.add(
      Shape::Step {
        at: Pt::new(19.0, 0.0),
        tail: None,
      },
      Style::default(),
    );
    assert_eq!(
      (d.step_number(a), d.step_number(b), d.step_number(c)),
      (1, 2, 3)
    );
    d.remove(&[b]);
    assert_eq!(d.step_number(c), 2);
    assert_eq!(d.next_step(), 3);
  }

  #[test]
  fn hits_follow_the_outline_unless_filled() {
    let m = Fixed;
    let mut d = Doc::default();
    let r = d.add(
      Shape::Rect(Rect::new(10.0, 10.0, 100.0, 100.0)),
      Style::default(),
    );
    assert_eq!(d.hit(Pt::new(11.0, 50.0), 3.0, &m), Some(r));
    assert_eq!(d.hit(Pt::new(60.0, 60.0), 3.0, &m), None);
    d.get_mut(r).expect("just added").style.fill = true;
    assert_eq!(d.hit(Pt::new(60.0, 60.0), 3.0, &m), Some(r));
    let l = d.add(
      Shape::Arrow(Pt::new(0.0, 200.0), Pt::new(100.0, 200.0)),
      Style::default(),
    );
    assert_eq!(d.hit(Pt::new(50.0, 203.0), 3.0, &m), Some(l));
    assert_eq!(d.hit(Pt::new(50.0, 215.0), 3.0, &m), None);
  }

  #[test]
  fn history_undoes_and_redoes_whole_states() {
    let mut d = Doc::default();
    let mut h = History::default();
    h.record(d.clone());
    d.add(Shape::Rect(Rect::new(0.0, 0.0, 1.0, 1.0)), Style::default());
    assert!(h.undo(&mut d));
    assert_eq!(d.items, [] as [Item; 0]);
    assert!(h.redo(&mut d));
    assert_eq!(d.items.len(), 1);
    assert!(!h.redo(&mut d));
  }

  #[test]
  fn arrow_heads_sit_on_the_tip_and_shrink_on_short_arrows() {
    let (shaft, head) = arrow_parts(Pt::new(0.0, 0.0), Pt::new(100.0, 0.0), 4.0);
    assert_eq!(head[0], Pt::new(100.0, 0.0));
    assert!(shaft.x < 100.0 && shaft.x > 80.0);
    let (_, small) = arrow_parts(Pt::new(0.0, 0.0), Pt::new(10.0, 0.0), 4.0);
    assert!(
      (small[1].x - 4.0).abs() < 1e-3,
      "head is at most 60 % of the arrow"
    );
  }
}
