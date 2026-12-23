//! The picture: the frame's pixels with the effects and annotations drawn
//! in, as straight RGBA. Shapes and text go through SVG (resvg), so the
//! export draws exactly the geometry the screen does (`doc` helpers).

use std::fmt::Write as _;
use std::ops::{Add, Sub};
use std::sync::Arc;

use image::RgbaImage;
use resvg::{tiny_skia, usvg};

use crate::doc::{
  Color, CursorLook, Doc, Item, LABEL_PAD, Measure, Shape, Style, arrow_parts, measure_label,
  step_radius,
};
use crate::effects::{Effect, patch};
use crate::geom::{Pt, Rect};
use crate::pixels::{Pixels, crop};

/// Inter's vertical metrics (per em): where the baseline sits in a line.
pub const ASCENT: f32 = 0.968_75;
pub const DESCENT: f32 = 0.241_21;
/// Line height of annotation text, per em.
pub const LINE: f32 = 1.25;

/// The baseline of line `i` of text whose top is at `top`.
#[must_use]
pub fn baseline(top: f32, i: usize, font_size: f32) -> f32 {
  let line = font_size * LINE;
  top + i as f32 * line + (line - (ASCENT + DESCENT) * font_size) / 2.0 + ASCENT * font_size
}

/// The label chip of a measurement: inside the box at the bottom when it
/// fits, else below it. `label_w` is the text's width.
#[must_use]
pub fn measure_chip(r: &Rect, label_w: f32, fs: f32) -> Rect {
  let (w, h) = (label_w + fs * 0.9, fs * 1.6);
  let x = r.center().x - w / 2.0;
  if r.h > h * 2.4 && r.w > w + 8.0 {
    Rect::new(x, r.bottom() - h - fs * 0.4, w, h)
  } else {
    Rect::new(x, r.bottom() + fs * 0.4, w, h)
  }
}

/// The font size of a measurement's label.
#[must_use]
pub fn measure_font(style: &Style) -> f32 {
  (style.font_size * 0.6).max(12.0)
}

/// A step's tail: a wedge from the disc to the tip (left base, right base, tip).
#[must_use]
pub fn step_tail(at: Pt, tip: Pt, r: f32) -> [Pt; 3] {
  let d = tip.sub(at);
  let len = d.len().max(1e-3);
  let n = Pt::new(-d.y / len, d.x / len);
  [at.add(n.scale(r * 0.55)), at.sub(n.scale(r * 0.55)), tip]
}

/// Shadow of strokes: offset down, wider, faint. Same on screen.
pub const SHADOW_DY: f32 = 1.5;
pub const SHADOW_GROW: f32 = 2.0;
pub const SHADOW_ALPHA: f32 = 0.28;
/// Highlighter ink opacity.
pub const MARKER_ALPHA: f32 = 0.42;

/// What the export needs from the app.
pub struct Art<'a> {
  /// Fonts for text (the bundled ones and the system's).
  pub fonts: Arc<usvg::fontdb::Database>,
  /// Sizes of text and cursors.
  pub measure: &'a dyn Measure,
  /// The image of each cursor look, with its hot spot, at scale 1 (capture px).
  pub cursor: &'a dyn Fn(CursorLook) -> Option<(RgbaImage, Pt)>,
}

/// Render `frame` of the frozen screen with `doc` drawn in.
#[must_use]
pub fn render(src: &dyn Pixels, frame: Rect, doc: &Doc, art: &Art<'_>) -> RgbaImage {
  let frame = frame.round_out();
  let base = crop(src, frame);
  let Some(mut pix) = to_pixmap(&base) else {
    return base;
  };
  let mut svg = String::new();
  let flush = |svg: &mut String, pix: &mut tiny_skia::Pixmap| {
    if svg.is_empty() {
      return;
    }
    let doc_svg = format!(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{svg}</svg>"#,
      w = frame.w,
      h = frame.h
    );
    let opt = usvg::Options {
      fontdb: art.fonts.clone(),
      ..usvg::Options::default()
    };
    if let Ok(tree) = usvg::Tree::from_str(&doc_svg, &opt) {
      resvg::render(&tree, tiny_skia::Transform::identity(), &mut pix.as_mut());
    }
    svg.clear();
  };
  let origin = frame.origin();
  for item in &doc.items {
    match &item.shape {
      Shape::Blur(r) | Shape::Pixelate(r) | Shape::Erase(r) | Shape::Cover(r) => {
        let at = r.round_out();
        if at.intersect(&frame).is_none() {
          continue;
        }
        // Over what was drawn before it, as on screen: it may be there to
        // hide just that.
        flush(&mut svg, &mut pix);
        let (st, r) = (&item.style, *r);
        let p = match &item.shape {
          Shape::Blur(_) => patch(src, r, Effect::Blur, st.amount, st.radius),
          Shape::Pixelate(_) => patch(src, r, Effect::Pixelate, st.amount, st.radius),
          Shape::Erase(_) => patch(src, r, Effect::Erase, st.amount, st.radius),
          _ => crate::effects::flat(r, st.ink.0, st.radius),
        };
        if let Some(p) = to_pixmap(&p) {
          let (x, y) = ((at.x - frame.x) as i32, (at.y - frame.y) as i32);
          let paint = tiny_skia::PixmapPaint::default();
          let still = tiny_skia::Transform::identity();
          pix.draw_pixmap(x, y, p.as_ref(), &paint, still, None);
        }
      }
      Shape::Cursor { at, scale } => {
        flush(&mut svg, &mut pix);
        if let Some((img, hot)) = (art.cursor)(item.style.look) {
          draw_image(
            &mut pix,
            &img,
            at.sub(origin).sub(hot.scale(*scale)),
            *scale,
          );
        }
      }
      _ => item_svg(&mut svg, item, doc, origin, art.measure),
    }
  }
  flush(&mut svg, &mut pix);
  from_pixmap(&pix)
}

fn to_pixmap(img: &RgbaImage) -> Option<tiny_skia::Pixmap> {
  let mut pix = tiny_skia::Pixmap::new(img.width(), img.height())?;
  for (d, s) in pix.pixels_mut().iter_mut().zip(img.pixels()) {
    let [r, g, b, a] = s.0;
    *d = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
  }
  Some(pix)
}

fn from_pixmap(pix: &tiny_skia::Pixmap) -> RgbaImage {
  let mut out = RgbaImage::new(pix.width(), pix.height());
  for (d, s) in out.pixels_mut().zip(pix.pixels()) {
    let c = s.demultiply();
    d.0 = [c.red(), c.green(), c.blue(), c.alpha()];
  }
  out
}

fn draw_image(pix: &mut tiny_skia::Pixmap, img: &RgbaImage, at: Pt, scale: f32) {
  let Some(src) = to_pixmap(img) else { return };
  let paint = tiny_skia::PixmapPaint {
    quality: tiny_skia::FilterQuality::Bicubic,
    ..Default::default()
  };
  let t = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, at.x, at.y);
  pix.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
}

fn rgb(c: Color) -> String {
  let [r, g, b, _] = c.0;
  format!("#{r:02x}{g:02x}{b:02x}")
}

fn alpha(c: Color) -> f32 {
  f32::from(c.0[3]) / 255.0
}

/// As text in XML. What XML can't hold at all, as an escape character pasted
/// from a log, is left out: with it nothing would be drawn.
fn esc(s: &str) -> String {
  let fits = |c: char| c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}') || c == '\t';
  let s: String = s.chars().filter(|c| fits(*c)).collect();
  s.replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
    .replace('"', "&quot;")
}

fn pts(list: &[Pt], o: Pt) -> String {
  let mut s = String::new();
  for p in list {
    let _ = write!(s, "{:.2},{:.2} ", p.x - o.x, p.y - o.y);
  }
  s
}

/// Append one item, with its shadow copy, as SVG in frame-local coordinates.
#[expect(
  clippy::many_single_char_names,
  clippy::too_many_lines,
  reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
)]
fn item_svg(out: &mut String, item: &Item, doc: &Doc, o: Pt, m: &dyn Measure) {
  let st = &item.style;
  let ink = rgb(st.ink);
  let ia = alpha(st.ink);
  let w = st.width;
  // Each shape is written by `draw(colour, opacity, width, dy)`: once as its
  // shadow, once as itself.
  let draw = |out: &mut String, col: &str, op: f32, width: f32, dy: f32| {
    let oo = Pt::new(o.x, o.y - dy);
    match &item.shape {
      Shape::Rect(r) => {
        let (x, y) = (r.x - oo.x, r.y - oo.y);
        if st.fill && dy == 0.0 {
          let _ = write!(
            out,
            r#"<rect x="{x}" y="{y}" width="{}" height="{}" rx="{}" fill="{col}" fill-opacity="{op}"/>"#,
            r.w, r.h, st.radius
          );
        } else {
          let _ = write!(
            out,
            r#"<rect x="{x}" y="{y}" width="{}" height="{}" rx="{}" fill="none" stroke="{col}" stroke-opacity="{op}" stroke-width="{width}"/>"#,
            r.w, r.h, st.radius
          );
        }
      }
      Shape::Ellipse(r) => {
        let c = r.center();
        let (cx, cy) = (c.x - oo.x, c.y - oo.y);
        if st.fill && dy == 0.0 {
          let _ = write!(
            out,
            r#"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}" fill="{col}" fill-opacity="{op}"/>"#,
            r.w / 2.0,
            r.h / 2.0
          );
        } else {
          let _ = write!(
            out,
            r#"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}" fill="none" stroke="{col}" stroke-opacity="{op}" stroke-width="{width}"/>"#,
            r.w / 2.0,
            r.h / 2.0
          );
        }
      }
      Shape::Line(a, b) => {
        let _ = write!(
          out,
          r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{col}" stroke-opacity="{op}" stroke-width="{width}" stroke-linecap="round"/>"#,
          a.x - oo.x,
          a.y - oo.y,
          b.x - oo.x,
          b.y - oo.y
        );
      }
      Shape::Arrow(a, b) => {
        let (shaft, head) = arrow_parts(*a, *b, st.width);
        let _ = write!(
          out,
          r#"<g opacity="{op}"><line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{col}" stroke-width="{width}" stroke-linecap="round"/><polygon points="{}" fill="{col}" stroke="{col}" stroke-width="{}" stroke-linejoin="round"/></g>"#,
          a.x - oo.x,
          a.y - oo.y,
          shaft.x - oo.x,
          shaft.y - oo.y,
          pts(&head, oo),
          (width - w + 1.5).max(1.0)
        );
      }
      Shape::Pen(p) => {
        let _ = write!(
          out,
          r#"<polyline points="{}" fill="none" stroke="{col}" stroke-opacity="{op}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"#,
          pts(p, oo)
        );
      }
      Shape::Marker(p) => {
        let _ = write!(
          out,
          r#"<polyline points="{}" fill="none" stroke="{col}" stroke-opacity="{}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>"#,
          pts(p, oo),
          op * MARKER_ALPHA
        );
      }
      _ => {}
    }
  };
  match &item.shape {
    Shape::Text { at, text } => text_svg(out, at.sub(o), text, st, m.text(text, st)),
    Shape::Step { at, tail } => {
      let r = step_radius(st);
      let c = at.sub(o);
      let on = rgb(st.ink.on());
      if st.shadow {
        let _ = write!(
          out,
          r##"<circle cx="{}" cy="{}" r="{}" fill="#000" fill-opacity="{SHADOW_ALPHA}"/>"##,
          c.x,
          c.y + SHADOW_DY,
          r + 1.0
        );
      }
      if let Some(t) = tail {
        let wedge = step_tail(*at, *t, r);
        let _ = write!(
          out,
          r#"<polygon points="{}" fill="{ink}" fill-opacity="{ia}" stroke="{ink}" stroke-width="1.5" stroke-linejoin="round"/>"#,
          pts(&wedge, o)
        );
      }
      let n = doc.step_number(item.id);
      let _ = write!(
        out,
        r#"<circle cx="{}" cy="{}" r="{r}" fill="{ink}" fill-opacity="{ia}"/><text x="{}" y="{}" font-family="{}" font-size="{}" font-weight="600" fill="{on}" text-anchor="middle">{n}</text>"#,
        c.x,
        c.y,
        c.x,
        c.y + (ASCENT - DESCENT) / 2.0 * st.font_size,
        esc(&st.font_family),
        st.font_size
      );
    }
    Shape::Measure(r) => {
      let (x, y) = (r.x - o.x, r.y - o.y);
      let _ = write!(
        out,
        r#"<rect x="{x}" y="{y}" width="{}" height="{}" fill="none" stroke="{ink}" stroke-width="{}" stroke-dasharray="6 4"/>"#,
        r.w,
        r.h,
        w.max(1.0)
      );
      let label = measure_label(r);
      let fs = measure_font(st);
      let lw = m
        .text(
          &label,
          &Style {
            font_size: fs,
            ..st.clone()
          },
        )
        .0;
      let chip = measure_chip(r, lw, fs);
      let _ = write!(
        out,
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{ink}"/><text x="{}" y="{}" font-family="Inter" font-size="{fs}" font-weight="500" fill="{}" text-anchor="middle">{}</text>"#,
        chip.x - o.x,
        chip.y - o.y,
        chip.w,
        chip.h,
        chip.h / 2.0,
        chip.center().x - o.x,
        chip.center().y - o.y + (ASCENT - DESCENT) / 2.0 * fs,
        rgb(st.ink.on()),
        esc(&label)
      );
    }
    _ => {
      if st.shadow
        && !(st.fill && matches!(item.shape, Shape::Rect(_) | Shape::Ellipse(_)))
        && !matches!(item.shape, Shape::Marker(_))
      {
        draw(out, "#000", SHADOW_ALPHA, w + SHADOW_GROW, SHADOW_DY);
      }
      draw(out, &ink, ia, w, 0.0);
    }
  }
}

fn text_svg(out: &mut String, at: Pt, text: &str, st: &Style, size: (f32, f32)) {
  let fs = st.font_size;
  let (col, label) = if st.fill {
    (st.ink.on(), Some(st.ink))
  } else {
    (st.ink, None)
  };
  let lines: Vec<&str> = text.split('\n').collect();
  if let Some(bg) = label {
    let b = label_box(at, size, fs);
    let _ = write!(
      out,
      r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}" fill-opacity="{}"/>"#,
      b.x,
      b.y,
      b.w,
      b.h,
      fs * LABEL_RADIUS,
      rgb(bg),
      alpha(bg)
    );
  }
  let fam = esc(&st.font_family);
  let mut body = String::new();
  for (i, line) in lines.iter().enumerate() {
    let _ = write!(
      body,
      r#"<tspan x="{}" y="{}">{}</tspan>"#,
      at.x,
      baseline(at.y, i, fs),
      esc(line)
    );
  }
  if label.is_none() && st.shadow {
    let mut sh = String::new();
    for (i, line) in lines.iter().enumerate() {
      let _ = write!(
        sh,
        r#"<tspan x="{}" y="{}">{}</tspan>"#,
        at.x,
        baseline(at.y, i, fs) + SHADOW_DY,
        esc(line)
      );
    }
    let _ = write!(
      out,
      r##"<text font-family="{fam}" font-size="{fs}" font-weight="600" fill="#000" fill-opacity="{SHADOW_ALPHA}" xml:space="preserve">{sh}</text>"##
    );
  }
  let _ = write!(
    out,
    r#"<text font-family="{fam}" font-size="{fs}" font-weight="600" fill="{}" fill-opacity="{}" xml:space="preserve">{body}</text>"#,
    rgb(col),
    alpha(col)
  );
}

/// Corner radius of a text label, per em.
pub const LABEL_RADIUS: f32 = 0.3;

/// The label box behind filled text, from its measured size.
#[must_use]
pub fn label_box(at: Pt, size: (f32, f32), fs: f32) -> Rect {
  Rect::new(at.x, at.y, size.0, size.1).inset(-fs * LABEL_PAD)
}

/// Encode as PNG.
///
/// # Errors
/// When encoding fails (out of memory).
pub fn png(img: &RgbaImage) -> Result<Vec<u8>, image::ImageError> {
  let mut out = Vec::new();
  image::DynamicImage::ImageRgba8(img.clone())
    .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
  Ok(out)
}

/// Encode as JPEG (quality 92), flattened on white.
///
/// # Errors
/// When encoding fails.
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn jpeg(img: &RgbaImage) -> Result<Vec<u8>, image::ImageError> {
  let rgb = image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
    let [r, g, b, a] = img.get_pixel(x, y).0;
    let a = f32::from(a) / 255.0;
    let f = |c: u8| (f32::from(c) * a + 255.0 * (1.0 - a)).round() as u8;
    image::Rgb([f(r), f(g), f(b)])
  });
  let mut out = Vec::new();
  let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
  rgb.write_with_encoder(enc)?;
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::doc::Tool;
  use crate::pixels::OwnedPlane;

  struct Fixed;
  impl Measure for Fixed {
    fn text(&self, text: &str, style: &Style) -> (f32, f32) {
      (
        text.len() as f32 * style.font_size * 0.55,
        style.font_size * LINE,
      )
    }
    fn cursor(&self, _: CursorLook) -> ((f32, f32), Pt) {
      ((4.0, 4.0), Pt::new(0.0, 0.0))
    }
  }

  fn white(w: u32, h: u32) -> Vec<OwnedPlane> {
    vec![OwnedPlane {
      rect: Rect::new(0.0, 0.0, w as f32, h as f32),
      width: w,
      height: h,
      bgra: vec![255; (w * h * 4) as usize],
    }]
  }

  fn drawn(doc: &Doc) -> RgbaImage {
    let mut fonts = usvg::fontdb::Database::new();
    let inter = include_bytes!("../../../assets/shutter/fonts/Inter-SemiBold.ttf");
    fonts.load_font_data(inter.to_vec());
    let art = Art {
      fonts: Arc::new(fonts),
      measure: &Fixed,
      cursor: &|_| None,
    };
    render(&white(100, 60), Rect::new(0.0, 0.0, 100.0, 60.0), doc, &art)
  }

  #[test]
  fn a_cover_hides_what_was_drawn_before_it_and_not_after() {
    let line = Shape::Line(Pt::new(10.0, 30.0), Pt::new(90.0, 30.0));
    let cover = Style {
      ink: Color([0, 0, 255, 255]),
      radius: 0.0,
      ..Style::default()
    };
    let mut doc = Doc::default();
    doc.add(line.clone(), Style::default());
    doc.add(Shape::Cover(Rect::new(30.0, 20.0, 40.0, 20.0)), cover);
    let hidden = drawn(&doc);
    assert_eq!(hidden.get_pixel(50, 30).0, [0, 0, 255, 255]);
    assert_ne!(
      hidden.get_pixel(20, 30).0,
      [255; 4],
      "beside it, it is seen"
    );
    doc.add(line, Style::default());
    assert_ne!(drawn(&doc).get_pixel(50, 30).0, [0, 0, 255, 255]);
  }

  #[test]
  fn an_odd_character_takes_nothing_away() {
    let mut doc = Doc::default();
    doc.add(
      Shape::Rect(Rect::new(10.0, 10.0, 60.0, 30.0)),
      Style::default(),
    );
    let text = |text: &str| Shape::Text {
      at: Pt::new(12.0, 12.0),
      text: text.into(),
    };
    let mut plain = doc.clone();
    plain.add(text("log [31m"), Style::default());
    doc.add(text("log \u{1b}[31m\u{b}"), Style::default());
    assert!(drawn(&doc) == drawn(&plain));
  }

  #[test]
  fn shapes_text_effects_and_cursors_land_in_the_picture() {
    let (w, h) = (120u32, 80u32);
    let screen = vec![OwnedPlane {
      rect: Rect::new(0.0, 0.0, w as f32, h as f32),
      width: w,
      height: h,
      bgra: (0..w * h)
        .flat_map(|i| [(i % 251) as u8, 200, 200, 255])
        .collect(),
    }];
    let mut fonts = usvg::fontdb::Database::new();
    fonts
      .load_font_data(include_bytes!("../../../assets/shutter/fonts/Inter-SemiBold.ttf").to_vec());
    let mut doc = Doc::default();
    doc.add(
      Shape::Arrow(Pt::new(15.0, 15.0), Pt::new(70.0, 15.0)),
      Tool::Arrow.default_style(),
    );
    doc.add(
      Shape::Text {
        at: Pt::new(12.0, 40.0),
        text: "Hi".into(),
      },
      Style {
        shadow: false,
        ..Tool::Text.default_style()
      },
    );
    doc.add(
      Shape::Pixelate(Rect::new(80.0, 40.0, 30.0, 30.0)),
      Tool::Pixelate.default_style(),
    );
    doc.add(
      Shape::Cursor {
        at: Pt::new(100.0, 12.0),
        scale: 1.0,
      },
      Style::default(),
    );
    let cursor = |_: CursorLook| {
      Some((
        RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255])),
        Pt::new(0.0, 0.0),
      ))
    };
    let art = Art {
      fonts: Arc::new(fonts),
      measure: &Fixed,
      cursor: &cursor,
    };
    let img = render(&screen, Rect::new(10.0, 10.0, 105.0, 65.0), &doc, &art);
    assert_eq!(img.dimensions(), (105, 65));
    // The arrow's shaft (marker red) at (40, 15) → local (30, 5).
    let p = img.get_pixel(30, 5).0;
    assert!(p[0] > 200 && p[1] < 120, "arrow ink: {p:?}");
    // Some text ink between x 12..40, y 40..70.
    let inked = (2..30)
      .any(|x| (30..55).any(|y| img.get_pixel(x, y).0[0] > 200 && img.get_pixel(x, y).0[1] < 120));
    assert!(inked, "text was drawn");
    // Pixelated: a 10×10 cell is flat.
    assert_eq!(img.get_pixel(71, 31), img.get_pixel(79, 39));
    // The cursor (blue) at (100, 12) → local (90, 2).
    assert_eq!(img.get_pixel(91, 3).0, [0, 0, 255, 255]);
  }
}
