//! Drawing the session into an overlay window: the frozen screen, the veil,
//! annotations (same geometry as the export), selection, brackets, guides,
//! auto-measure and the loupe. Everything is painted in one canvas.

use std::sync::Arc;

use gpui::{
  App, Bounds, Corners, Font, FontWeight, Hsla, PathBuilder, Pixels, Point, RenderImage,
  SharedString, TextAlign, TextRun, Window, fill, point, px, quad, size, transparent_black,
};
use gpui::{BorderStyle, PathStyle, StrokeOptions};
use lyon::tessellation::{LineCap, LineJoin};
use shutter_core::constrain::Guide;
use shutter_core::doc::{
  Doc, Handle, Item, Measure, Shape, Style, arrow_parts, handles, measure_label, step_radius,
};
use shutter_core::edges::Rays;
use shutter_core::export::{
  LABEL_RADIUS, LINE, MARKER_ALPHA, SHADOW_ALPHA, SHADOW_DY, SHADOW_GROW, label_box, measure_chip,
  measure_font, step_tail,
};
use shutter_core::pixels::{Pixels as _, hex};
use shutter_core::{Pt, Rect};

use crate::shot::Shot;
use crate::theme::{Theme, ink};

/// Capture space → this window's logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Xf {
  /// The capture-space point at the window's top-left.
  pub origin: Pt,
  /// Logical px per capture px (zoom / monitor scale).
  pub k: f32,
}

impl Xf {
  #[must_use]
  pub fn p(&self, p: Pt) -> Point<Pixels> {
    point(
      px((p.x - self.origin.x) * self.k),
      px((p.y - self.origin.y) * self.k),
    )
  }

  #[must_use]
  pub fn r(&self, r: Rect) -> Bounds<Pixels> {
    Bounds {
      origin: self.p(r.origin()),
      size: size(px(r.w * self.k), px(r.h * self.k)),
    }
  }

  #[must_use]
  pub fn back(&self, p: Point<Pixels>) -> Pt {
    Pt::new(
      self.origin.x + f32::from(p.x) / self.k,
      self.origin.y + f32::from(p.y) / self.k,
    )
  }
}

fn opts(width: f32) -> PathStyle {
  PathStyle::Stroke(StrokeOptions {
    line_width: width.max(0.1),
    line_cap: LineCap::Round,
    line_join: LineJoin::Round,
    ..StrokeOptions::default()
  })
}

fn stroke_path(window: &mut Window, pts: &[Point<Pixels>], closed: bool, width: f32, color: Hsla) {
  if pts.len() < 2 {
    if let Some(p) = pts.first() {
      let r = width / 2.0;
      window.paint_quad(
        fill(
          Bounds {
            origin: point(p.x - px(r), p.y - px(r)),
            size: size(px(width), px(width)),
          },
          color,
        )
        .corner_radii(px(r)),
      );
    }
    return;
  }
  let mut b = PathBuilder::stroke(px(width)).with_style(opts(width));
  b.add_polygon(pts, closed);
  if let Ok(path) = b.build() {
    window.paint_path(path, color);
  }
}

fn fill_polygon(window: &mut Window, pts: &[Point<Pixels>], color: Hsla) {
  let mut b = PathBuilder::fill();
  b.add_polygon(pts, true);
  if let Ok(path) = b.build() {
    window.paint_path(path, color);
  }
}

/// A rounded rectangle's outline as a polygon (corners in a few segments).
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
fn round_rect(b: Bounds<Pixels>, r: f32) -> Vec<Point<Pixels>> {
  let (x, y, w, h) = (
    f32::from(b.origin.x),
    f32::from(b.origin.y),
    f32::from(b.size.width),
    f32::from(b.size.height),
  );
  let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
  let mut out = Vec::with_capacity(40);
  let n = if r < 1.0 { 1 } else { 8 };
  for (cx, cy, a0) in [
    (x + w - r, y + r, -90.0f32),
    (x + w - r, y + h - r, 0.0),
    (x + r, y + h - r, 90.0),
    (x + r, y + r, 180.0),
  ] {
    for i in 0..=n {
      let a = (a0 + 90.0 * i as f32 / n as f32).to_radians();
      out.push(point(px(cx + r * a.cos()), px(cy + r * a.sin())));
    }
  }
  out
}

fn ellipse(b: Bounds<Pixels>) -> Vec<Point<Pixels>> {
  let c = b.center();
  let (rx, ry) = (
    f32::from(b.size.width) / 2.0,
    f32::from(b.size.height) / 2.0,
  );
  let n = ((rx.max(ry) * 0.6) as usize).clamp(24, 160);
  (0..n)
    .map(|i| {
      let a = std::f32::consts::TAU * i as f32 / n as f32;
      point(c.x + px(rx * a.cos()), c.y + px(ry * a.sin()))
    })
    .collect()
}

fn shadow() -> Hsla {
  Hsla {
    a: SHADOW_ALPHA,
    ..gpui::black()
  }
}

fn font(style: &Style, weight: FontWeight) -> Font {
  Font {
    family: SharedString::from(style.font_family.clone()),
    weight,
    ..gpui::font(style.font_family.clone())
  }
}

/// Paint text lines with their top-left at `at` (window px), line height `lh`.
fn paint_text(
  window: &mut Window,
  cx: &mut App,
  text: &str,
  at: Point<Pixels>,
  fs: f32,
  f: &Font,
  color: Hsla,
) {
  let lh = fs * LINE;
  for (i, line) in text.split('\n').enumerate() {
    if line.is_empty() {
      continue;
    }
    let run = TextRun {
      len: line.len(),
      font: f.clone(),
      color,
      background_color: None,
      underline: None,
      strikethrough: None,
    };
    let shaped =
      window
        .text_system()
        .shape_line(SharedString::from(line.to_string()), px(fs), &[run], None);
    let _ = shaped.paint(
      point(at.x, at.y + px(lh * i as f32)),
      px(lh),
      TextAlign::Left,
      None,
      window,
      cx,
    );
  }
}

/// Width of a single line of text (window px).
pub fn line_width(window: &Window, text: &str, fs: f32, f: &Font) -> f32 {
  if text.is_empty() {
    return 0.0;
  }
  let run = TextRun {
    len: text.len(),
    font: f.clone(),
    color: gpui::black(),
    background_color: None,
    underline: None,
    strikethrough: None,
  };
  f32::from(
    window
      .text_system()
      .shape_line(SharedString::from(text.to_string()), px(fs), &[run], None)
      .width,
  )
}

/// Measure text as the document does (capture px; `fs` is already in it).
pub fn measure_text(window: &Window, text: &str, style: &Style) -> (f32, f32) {
  let f = font(style, FontWeight::SEMIBOLD);
  let w = text
    .split('\n')
    .map(|l| line_width(window, l, style.font_size, &f))
    .fold(0.0, f32::max);
  let lines = text.split('\n').count().max(1) as f32;
  (w.max(style.font_size * 0.3), lines * style.font_size * LINE)
}

/// What drawing an item needs beyond the item itself.
pub struct ItemArt<'a> {
  pub doc: &'a Doc,
  pub measure: &'a dyn Measure,
  /// An effect's patch and how far it has developed (0: the stand-in).
  pub patch: Option<(crate::session::PatchView, f32)>,
  pub look: Option<(Arc<RenderImage>, Pt)>,
  /// Hide the text of the item being typed into (the field draws it).
  pub editing: bool,
}

/// Paint one annotation.
#[expect(
  clippy::many_single_char_names,
  clippy::too_many_lines,
  reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
)]
pub fn item(window: &mut Window, cx: &mut App, xf: Xf, it: &Item, art: &ItemArt<'_>) {
  let st = &it.style;
  let k = xf.k;
  let col = ink(st.ink);
  let w = st.width * k;
  let sh = st.shadow;
  let dy = px(SHADOW_DY * k);
  let off = |p: Point<Pixels>| point(p.x, p.y + dy);
  match &it.shape {
    Shape::Rect(r) => {
      let b = xf.r(*r);
      let poly = round_rect(b, st.radius * k);
      if st.fill {
        fill_polygon(window, &poly, col);
      } else {
        if sh {
          let p2: Vec<_> = poly.iter().map(|p| off(*p)).collect();
          stroke_path(window, &p2, true, w + SHADOW_GROW * k, shadow());
        }
        stroke_path(window, &poly, true, w, col);
      }
    }
    Shape::Ellipse(r) => {
      let poly = ellipse(xf.r(*r));
      if st.fill {
        fill_polygon(window, &poly, col);
      } else {
        if sh {
          let p2: Vec<_> = poly.iter().map(|p| off(*p)).collect();
          stroke_path(window, &p2, true, w + SHADOW_GROW * k, shadow());
        }
        stroke_path(window, &poly, true, w, col);
      }
    }
    Shape::Line(a, b) => {
      if sh {
        stroke_path(
          window,
          &[off(xf.p(*a)), off(xf.p(*b))],
          false,
          w + SHADOW_GROW * k,
          shadow(),
        );
      }
      stroke_path(window, &[xf.p(*a), xf.p(*b)], false, w, col);
    }
    Shape::Arrow(a, b) => {
      let (shaft, head) = arrow_parts(*a, *b, st.width);
      let head: Vec<_> = head.iter().map(|p| xf.p(*p)).collect();
      if sh {
        stroke_path(
          window,
          &[off(xf.p(*a)), off(xf.p(shaft))],
          false,
          w + SHADOW_GROW * k,
          shadow(),
        );
        let h2: Vec<_> = head.iter().map(|p| off(*p)).collect();
        fill_polygon(window, &h2, shadow());
        stroke_path(window, &h2, true, (SHADOW_GROW + 1.5) * k, shadow());
      }
      stroke_path(window, &[xf.p(*a), xf.p(shaft)], false, w, col);
      fill_polygon(window, &head, col);
      stroke_path(window, &head, true, 1.5 * k, col);
    }
    Shape::Pen(pts) | Shape::Marker(pts) => {
      let marker = matches!(it.shape, Shape::Marker(_));
      let p: Vec<_> = pts.iter().map(|q| xf.p(*q)).collect();
      if sh && !marker {
        let p2: Vec<_> = p.iter().map(|q| off(*q)).collect();
        stroke_path(window, &p2, false, w + SHADOW_GROW * k, shadow());
      }
      let c = if marker {
        Hsla {
          a: col.a * MARKER_ALPHA,
          ..col
        }
      } else {
        col
      };
      stroke_path(window, &p, false, w, c);
    }
    Shape::Text { at, text } => {
      let fs = st.font_size * k;
      let f = font(st, FontWeight::SEMIBOLD);
      if st.fill {
        let b = xf.r(label_box(*at, art.measure.text(text, st), st.font_size));
        window.paint_quad(fill(b, col).corner_radii(px(st.font_size * LABEL_RADIUS * k)));
      }
      if !art.editing {
        let tc = if st.fill { ink(st.ink.on()) } else { col };
        if sh && !st.fill {
          paint_text(window, cx, text, off(xf.p(*at)), fs, &f, shadow());
        }
        paint_text(window, cx, text, xf.p(*at), fs, &f, tc);
      }
    }
    Shape::Step { at, tail } => {
      let r = step_radius(st);
      let c = xf.p(*at);
      if sh {
        let rr = px((r + 1.0) * k);
        window.paint_quad(
          fill(
            Bounds {
              origin: point(c.x - rr, c.y - rr + dy),
              size: size(rr * 2.0, rr * 2.0),
            },
            shadow(),
          )
          .corner_radii(rr),
        );
      }
      if let Some(t) = tail {
        let wedge: Vec<_> = step_tail(*at, *t, r).iter().map(|p| xf.p(*p)).collect();
        fill_polygon(window, &wedge, col);
        stroke_path(window, &wedge, true, 1.5 * k, col);
      }
      let rr = px(r * k);
      window.paint_quad(
        fill(
          Bounds {
            origin: point(c.x - rr, c.y - rr),
            size: size(rr * 2.0, rr * 2.0),
          },
          col,
        )
        .corner_radii(rr),
      );
      let n = art.doc.step_number(it.id).to_string();
      let fs = st.font_size * k;
      let f = font(st, FontWeight::SEMIBOLD);
      let tw = line_width(window, &n, fs, &f);
      paint_text(
        window,
        cx,
        &n,
        point(c.x - px(tw / 2.0), c.y - px(fs * LINE / 2.0)),
        fs,
        &f,
        ink(st.ink.on()),
      );
    }
    Shape::Cover(r) => {
      window.paint_quad(fill(xf.r(r.round_out()), col).corner_radii(px(st.radius * k)));
    }
    Shape::Blur(r) | Shape::Pixelate(r) | Shape::Erase(r) => {
      let Some((view, developed)) = &art.patch else {
        return;
      };
      let b = xf.r(r.round_out());
      if let Some(img) = &view.image {
        let _ = window.paint_image(b, b, Corners::default(), img.clone(), 0, false);
      }
      // A smart erase's stand-in: the colour around it, fading off the
      // result as it develops (and back over it while it is reshaped).
      let cover = if view.image.is_some() {
        1.0 - developed.clamp(0.0, 1.0)
      } else {
        1.0
      };
      if let Some([r8, g8, b8, _]) = view.tint
        && cover > 0.001
      {
        let tint = Hsla::from(gpui::Rgba {
          r: f32::from(r8) / 255.0,
          g: f32::from(g8) / 255.0,
          b: f32::from(b8) / 255.0,
          a: cover,
        });
        window.paint_quad(fill(b, tint).corner_radii(px(st.radius * k)));
      }
    }
    Shape::Cursor { at, scale } => {
      if let Some((img, hot)) = &art.look {
        let size_px = img.size(0);
        let r = Rect::new(
          at.x - hot.x * scale,
          at.y - hot.y * scale,
          size_px.width.0 as f32 * scale,
          size_px.height.0 as f32 * scale,
        );
        let b = xf.r(r);
        let _ = window.paint_image(b, b, Corners::default(), img.clone(), 0, false);
      }
    }
    Shape::Measure(r) => {
      let b = xf.r(*r);
      let mut pb =
        PathBuilder::stroke(px(st.width.max(1.0) * k)).dash_array(&[px(6.0 * k), px(4.0 * k)]);
      pb.add_polygon(&round_rect(b, 0.0), true);
      if let Ok(p) = pb.build() {
        window.paint_path(p, col);
      }
      let label = measure_label(r);
      let fs = measure_font(st);
      let f = Font {
        weight: FontWeight::MEDIUM,
        ..gpui::font("Inter")
      };
      let lw = line_width(window, &label, fs, &f);
      let chip = measure_chip(r, lw, fs);
      let cb = xf.r(chip);
      window.paint_quad(fill(cb, col).corner_radii(cb.size.height / 2.0));
      paint_text(
        window,
        cx,
        &label,
        point(
          cb.center().x - px(lw * k / 2.0),
          cb.center().y - px(fs * k * LINE / 2.0),
        ),
        fs * k,
        &f,
        ink(st.ink.on()),
      );
    }
  }
}

/// The selection: a dashed outline and the handles.
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn selection(window: &mut Window, xf: Xf, it: &Item, m: &dyn Measure, t: &Theme) {
  let b = xf.r(it.bounds(m).inset(-3.0 / xf.k));
  let mut pb = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(3.0)]);
  pb.add_polygon(&round_rect(b, 4.0), true);
  if let Ok(p) = pb.build() {
    window.paint_path(p, t.accent);
  }
  for (h, at) in handles(it, m) {
    let c = xf.p(at);
    let round = matches!(h, Handle::Start | Handle::End | Handle::Tail);
    let s = px(9.0);
    let bounds = Bounds {
      origin: point(c.x - s / 2.0, c.y - s / 2.0),
      size: size(s, s),
    };
    window.paint_quad(quad(
      bounds,
      if round { s / 2.0 } else { px(2.5) },
      gpui::white(),
      px(1.5),
      t.accent,
      BorderStyle::Solid,
    ));
  }
}

/// Lines of text that were read, lit from the first to the last.
pub fn found(window: &mut Window, xf: Xf, lines: &[Rect], glow: f32, t: &Theme) {
  let last = lines.len().max(1) as f32;
  for (i, line) in lines.iter().enumerate() {
    let lit = (glow * 1.6 - i as f32 / last * 0.6).clamp(0.0, 1.0);
    let color = Hsla {
      a: 0.34 * lit,
      ..t.accent
    };
    let at = xf.r(line.inset(-3.0 / xf.k));
    window.paint_quad(gpui::fill(at, color).corner_radii(px(4.)));
  }
}

/// The darkroom veil around `hole` (none: everywhere), over `win`.
///
/// Drawn as bands that meet on whole device pixels: two translucent quads
/// sharing a fractional edge each cover part of that pixel row, and
/// together they darken it less than either alone (a faint light line
/// across the screen). Only the hole's own edges stay sub-pixel.
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn veil(window: &mut Window, win: Bounds<Pixels>, hole: Option<Bounds<Pixels>>, alpha: f32) {
  let c = Hsla {
    a: alpha,
    ..gpui::black()
  };
  let Some(h) = hole.filter(|h| !h.intersect(&win).is_empty()) else {
    window.paint_quad(fill(win, c));
    return;
  };
  let s = window.scale_factor();
  let down = |v: Pixels| px((f32::from(v) * s).floor() / s);
  let up = |v: Pixels| px((f32::from(v) * s).ceil() / s);
  let (l, t, r, b) = (win.origin.x, win.origin.y, win.right(), win.bottom());
  let (hl, ht, hr, hb) = (
    h.origin.x.max(l),
    h.origin.y.max(t),
    h.right().min(r),
    h.bottom().min(b),
  );
  // Whole rows above and below the hole's rows, the sides of its rows, and
  // the fractions of its first and last rows that the veil still covers.
  let (top, bottom) = (down(ht), up(hb));
  for (x0, y0, x1, y1) in [
    (l, t, r, top),
    (l, bottom, r, b),
    (l, top, hl, bottom),
    (hr, top, r, bottom),
    (hl, top, hr, ht),
    (hl, hb, hr, bottom),
  ] {
    if x1 > x0 && y1 > y0 {
      window.paint_quad(fill(Bounds::from_corners(point(x0, y0), point(x1, y1)), c));
    }
  }
}

/// Viewfinder brackets around `b`; `dashed` for a hint (not yet the target).
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn brackets(window: &mut Window, b: Bounds<Pixels>, weight: f32, alpha: f32) {
  let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
  let arm = (w.min(h) / 5.0).clamp(8.0, 28.0);
  let (l, t, r, bt) = (b.origin.x, b.origin.y, b.right(), b.bottom());
  let a = px(arm);
  let corners = [
    [point(l, t + a), point(l, t), point(l + a, t)],
    [point(r - a, t), point(r, t), point(r, t + a)],
    [point(r, bt - a), point(r, bt), point(r - a, bt)],
    [point(l + a, bt), point(l, bt), point(l, bt - a)],
  ];
  for c in &corners {
    stroke_path(
      window,
      c,
      false,
      weight + 2.0,
      Hsla {
        a: 0.45 * alpha,
        ..gpui::black()
      },
    );
  }
  for c in &corners {
    stroke_path(
      window,
      c,
      false,
      weight,
      Hsla {
        a: alpha,
        ..gpui::white()
      },
    );
  }
  // A hairline joins the corners, so the whole frame reads.
  let edge = Hsla {
    a: 0.5 * alpha,
    ..gpui::white()
  };
  let outline = [point(l, t), point(r, t), point(r, bt), point(l, bt)];
  stroke_path(window, &outline, true, 1.0, edge);
}

/// Snapping guides across the window.
pub fn guides(window: &mut Window, win: Bounds<Pixels>, xf: Xf, list: &[Guide], t: &Theme) {
  for g in list {
    let b = match *g {
      Guide::X(x) => {
        let p = xf.p(Pt::new(x, 0.0));
        Bounds {
          origin: point(p.x, win.origin.y),
          size: size(px(1.0), win.size.height),
        }
      }
      Guide::Y(y) => {
        let p = xf.p(Pt::new(0.0, y));
        Bounds {
          origin: point(win.origin.x, p.y),
          size: size(win.size.width, px(1.0)),
        }
      }
    };
    window.paint_quad(fill(
      b,
      Hsla {
        a: 0.85,
        ..t.accent
      },
    ));
  }
}

/// Auto-measure: rays from the pointer to the nearest colour edges.
pub fn rays(window: &mut Window, cx: &mut App, xf: Xf, p: Pt, r: &Rays, t: &Theme) {
  let c = xf.p(Pt::new(p.x.floor() + 0.5, p.y.floor() + 0.5));
  let col = t.accent;
  let h0 = xf.p(Pt::new(r.left, 0.0)).x;
  let h1 = xf.p(Pt::new(r.right, 0.0)).x;
  let v0 = xf.p(Pt::new(0.0, r.top)).y;
  let v1 = xf.p(Pt::new(0.0, r.bottom)).y;
  window.paint_quad(fill(
    Bounds::from_corners(point(h0, c.y), point(h1, c.y + px(1.0))),
    col,
  ));
  window.paint_quad(fill(
    Bounds::from_corners(point(c.x, v0), point(c.x + px(1.0), v1)),
    col,
  ));
  for (x, y, wv, hv) in [
    (h0, c.y - px(4.0), 1.0, 9.0),
    (h1 - px(1.0), c.y - px(4.0), 1.0, 9.0),
    (c.x - px(4.0), v0, 9.0, 1.0),
    (c.x - px(4.0), v1 - px(1.0), 9.0, 1.0),
  ] {
    window.paint_quad(fill(
      Bounds {
        origin: point(x, y),
        size: size(px(wv), px(hv)),
      },
      col,
    ));
  }
  let label = format!("{} × {}", r.width().round(), r.height().round());
  chip(window, cx, point(c.x + px(10.0), c.y + px(10.0)), &label, t);
}

/// A small readout chip with its top-left at `at`.
pub fn chip(window: &mut Window, cx: &mut App, at: Point<Pixels>, text: &str, t: &Theme) {
  let f = gpui::font(crate::theme::MONO_FONT);
  let fs = 11.0;
  let w = line_width(window, text, fs, &f);
  let b = Bounds {
    origin: at,
    size: size(px(w + 14.0), px(20.0)),
  };
  window.paint_quad(fill(b, t.surface).corner_radii(px(6.0)));
  paint_text(
    window,
    cx,
    text,
    point(at.x + px(7.0), at.y + px(10.0 - fs * LINE / 2.0)),
    fs,
    &f,
    t.text,
  );
}

/// Cells across the loupe (odd, so one is in the middle).
pub const LOUPE_CELLS: i32 = 15;
pub const LOUPE_CELL: f32 = 9.0;

/// The loupe: pixels around `p` as a grid, the middle one outlined, its
/// position and colour below.
#[expect(
  clippy::many_single_char_names,
  clippy::too_many_lines,
  reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
)]
pub fn loupe(window: &mut Window, cx: &mut App, at: Point<Pixels>, shot: &Shot, p: Pt, t: &Theme) {
  let n = LOUPE_CELLS;
  let cell = LOUPE_CELL;
  let side = cell * n as f32;
  let pad = 5.0;
  let outer = Bounds {
    origin: at,
    size: size(px(side + pad * 2.0), px(side + pad * 2.0 + 24.0)),
  };
  window.paint_quad(quad(
    outer,
    px(12.0),
    t.surface,
    px(1.0),
    t.hairline,
    BorderStyle::Solid,
  ));
  let planes = shot.planes();
  let (cx0, cy0) = (p.x.floor() as i32, p.y.floor() as i32);
  let origin = point(at.x + px(pad), at.y + px(pad));
  let mut centre: Option<[u8; 4]> = None;
  for j in 0..n {
    for i in 0..n {
      let (x, y) = (cx0 + i - n / 2, cy0 + j - n / 2);
      let px_ = shutter_core::pixels::get(&planes, x, y);
      if i == n / 2 && j == n / 2 {
        centre = px_;
      }
      let col: Hsla = px_.map_or(transparent_black(), |c| {
        gpui::Rgba {
          r: f32::from(c[2]) / 255.0,
          g: f32::from(c[1]) / 255.0,
          b: f32::from(c[0]) / 255.0,
          a: 1.0,
        }
        .into()
      });
      let b = Bounds {
        origin: point(
          origin.x + px(i as f32 * cell),
          origin.y + px(j as f32 * cell),
        ),
        size: size(px(cell), px(cell)),
      };
      window.paint_quad(fill(b, col));
    }
  }
  // Grid lines, faint, then the middle cell's ring (dark and light, so it reads on anything).
  let line = Hsla {
    a: 0.12,
    ..gpui::black()
  };
  for i in 1..n {
    let o = px(i as f32 * cell);
    window.paint_quad(fill(
      Bounds {
        origin: point(origin.x + o, origin.y),
        size: size(px(1.0), px(side)),
      },
      line,
    ));
    window.paint_quad(fill(
      Bounds {
        origin: point(origin.x, origin.y + o),
        size: size(px(side), px(1.0)),
      },
      line,
    ));
  }
  let mid = Bounds {
    origin: point(
      origin.x + px((n / 2) as f32 * cell - 1.0),
      origin.y + px((n / 2) as f32 * cell - 1.0),
    ),
    size: size(px(cell + 2.0), px(cell + 2.0)),
  };
  window.paint_quad(quad(
    mid,
    px(1.0),
    transparent_black(),
    px(1.0),
    gpui::black(),
    BorderStyle::Solid,
  ));
  let inner = Bounds {
    origin: point(mid.origin.x + px(1.0), mid.origin.y + px(1.0)),
    size: size(px(cell), px(cell)),
  };
  window.paint_quad(quad(
    inner,
    px(0.0),
    transparent_black(),
    px(1.0),
    gpui::white(),
    BorderStyle::Solid,
  ));
  let f = gpui::font(crate::theme::MONO_FONT);
  let coords = format!("{cx0}, {cy0}");
  let code = centre.map(hex).unwrap_or_default();
  if let Some(c) = centre {
    let sw = Bounds {
      origin: point(at.x + px(pad + 1.0), at.y + px(pad + side + 7.0)),
      size: size(px(10.0), px(10.0)),
    };
    let col: Hsla = gpui::Rgba {
      r: f32::from(c[2]) / 255.0,
      g: f32::from(c[1]) / 255.0,
      b: f32::from(c[0]) / 255.0,
      a: 1.0,
    }
    .into();
    window.paint_quad(quad(
      sw,
      px(3.0),
      col,
      px(1.0),
      t.hairline,
      BorderStyle::Solid,
    ));
  }
  // The position after the swatch, the colour's code against the right
  // edge, both inside the box's padding; smaller type when both don't fit.
  let (left, right) = (pad + 16.0, pad + side);
  let fits = |fs: f32, w: &Window| {
    line_width(w, &coords, fs, &f) + 8.0 + line_width(w, &code, fs, &f) <= right - left
  };
  let fs = if fits(11.0, window) { 11.0 } else { 10.0 };
  let y = at.y + px(pad + side + 12.0 - fs * LINE / 2.0);
  paint_text(
    window,
    cx,
    &coords,
    point(at.x + px(left), y),
    fs,
    &f,
    t.text_dim,
  );
  let code_w = line_width(window, &code, fs, &f);
  paint_text(
    window,
    cx,
    &code,
    point(at.x + px(right - code_w), y),
    fs,
    &f,
    t.text,
  );
}

/// The loupe's outer size (logical px).
#[must_use]
pub fn loupe_size() -> (f32, f32) {
  let side = LOUPE_CELL * LOUPE_CELLS as f32 + 10.0;
  (side, side + 24.0)
}

/// The frozen screen's plane images, drawn where they lie.
pub fn screen(window: &mut Window, xf: Xf, shot: &Shot) {
  for p in &shot.planes {
    let b = xf.r(p.rect);
    let _ = window.paint_image(b, b, Corners::default(), p.image.clone(), 0, false);
  }
}
