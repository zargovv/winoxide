//! A minute of load, as an area under a line.

use gpui::{
  Bounds, Hsla, IntoElement, PathBuilder, Pixels, Point, Styled, Window, canvas, fill, point, px,
  size,
};

#[derive(Clone, Copy)]
pub struct GraphStyle {
  pub line: Hsla,
  pub area: Hsla,
  /// Transparent for none.
  pub grid: Hsla,
  pub width: f32,
}

fn lines(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
  if color.a <= 0.0 {
    return;
  }
  for i in 1..4 {
    let y = bounds.origin.y + bounds.size.height * (i as f32 / 4.0);
    let line = Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.)));
    window.paint_quad(fill(line, color));
  }
  for i in 1..6 {
    let x = bounds.origin.x + bounds.size.width * (i as f32 / 6.0);
    let line = Bounds::new(point(x, bounds.origin.y), size(px(1.), bounds.size.height));
    window.paint_quad(fill(line, color));
  }
}

/// Draws a graph in `b`. `points` are (x, y) shares of it, y from its bottom.
pub fn draw(b: Bounds<Pixels>, points: &[(f32, f32)], style: GraphStyle, window: &mut Window) {
  lines(b, style.grid, window);
  let at = |(x, y): (f32, f32)| -> Point<Pixels> {
    point(
      b.origin.x + b.size.width * x,
      b.origin.y + (b.size.height - px(style.width)) * (1.0 - y) + px(style.width / 2.0),
    )
  };
  let [first, rest @ .., last] = points else {
    return;
  };
  let bottom = b.bottom();
  let mut area = PathBuilder::fill();
  area.move_to(point(at(*first).x, bottom));
  for p in points {
    area.line_to(at(*p));
  }
  area.line_to(point(at(*last).x, bottom));
  area.close();
  if let Ok(path) = area.build() {
    window.paint_path(path, style.area);
  }
  let mut line = PathBuilder::stroke(px(style.width));
  line.move_to(at(*first));
  for p in rest {
    line.line_to(at(*p));
  }
  line.line_to(at(*last));
  if let Ok(path) = line.build() {
    window.paint_path(path, style.line);
  }
}

/// A graph that fills its parent.
pub fn graph(points: Vec<(f32, f32)>, style: GraphStyle) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |b, (), window, _| draw(b, &points, style, window),
  )
  .size_full()
}
