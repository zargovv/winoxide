//! Pictures laid over each other into one frame: videos, photos and titles,
//! each at its place, seen through as far as it fades. All in NV12:
//! brightness, then color at half size. What can be seen through carries how
//! much of it there is, and its colors are multiplied by that already.

use std::ops::Range;

use crate::place::{Crop, Rect};

/// How much there is of each point of a picture: 255 is all.
#[derive(Clone, Debug, PartialEq)]
pub struct Alpha {
  full: Vec<u8>,
  /// Of each point of color.
  half: Vec<u8>,
}

/// A picture that is kept: a photo or a title.
#[derive(Clone, Debug, PartialEq)]
pub struct Still {
  pub size: (u32, u32),
  pub nv12: Vec<u8>,
  pub alpha: Option<Alpha>,
}

/// A picture to lay into a frame.
#[derive(Clone, Copy)]
pub struct Layer<'a> {
  pub size: (u32, u32),
  pub nv12: &'a [u8],
  pub alpha: Option<&'a Alpha>,
}

fn red_first([b, g, r, _]: [u8; 4]) -> [u8; 3] {
  [r, g, b]
}

impl Still {
  #[must_use]
  pub fn layer(&self) -> Layer<'_> {
    Layer {
      size: self.size,
      nv12: &self.nv12,
      alpha: self.alpha.as_ref(),
    }
  }

  /// From blue, green, red and how much there is of each point, multiplied
  /// already. An odd last row or column is there twice.
  #[must_use]
  pub fn from_bgra(bgra: &[u8], (w, h): (u32, u32)) -> Self {
    let (w, h) = (w as usize, h as usize);
    let points = bgra.as_chunks::<4>().0;
    let (wide, high) = ((w + 1) & !1, (h + 1) & !1);
    if w == 0 || h == 0 || points.len() < w * h {
      return Self {
        size: (2, 2),
        nv12: crate::plan::black((2, 2)),
        alpha: None,
      };
    }
    let at = |x: usize, y: usize| points[y.min(h - 1) * w + x.min(w - 1)];
    let mut nv12 = Vec::with_capacity(wide * high * 3 / 2);
    let solid = points[..w * h].iter().all(|p| p[3] == 255);
    let mut full = Vec::new();
    for y in 0..high {
      for x in 0..wide {
        let point = at(x, y);
        nv12.push(crate::colors::luma(red_first(point), point[3]));
        if !solid {
          full.push(point[3]);
        }
      }
    }
    let mut half = Vec::new();
    for y in (0..high).step_by(2) {
      for x in (0..wide).step_by(2) {
        let four = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
        let mean = |i: usize| (four.iter().map(|p| u32::from(p[i])).sum::<u32>() + 2) / 4;
        let point = [0, 1, 2, 3].map(|i| mean(i) as u8);
        nv12.extend(crate::colors::chroma(red_first(point), point[3]));
        if !solid {
          half.push(point[3]);
        }
      }
    }
    Self {
      size: (wide as u32, high as u32),
      nv12,
      alpha: (!solid).then_some(Alpha { full, half }),
    }
  }
}

/// Where a column or a row of the frame comes from: two of the picture's, and
/// how much of the second, of 256.
#[derive(Clone, Copy)]
struct Between {
  a: usize,
  b: usize,
  part: u32,
}

/// For each column (or row) of a stretch of the frame from `start`, `long`,
/// that is in the frame: its own number, and what it comes from. `from` is
/// the stretch of the picture, as shares of its `points`.
fn betweens(
  (start, long): (i64, i64),
  frame: usize,
  from: Range<f32>,
  points: usize,
) -> (usize, Vec<Between>) {
  let first = start.clamp(0, frame as i64);
  let last = (start + long).clamp(first, frame as i64);
  let (begin, end) = (f64::from(from.start), f64::from(from.end));
  let most = (points.max(1) - 1) as i64;
  let all = (first..last).map(|d| {
    let share = begin + ((d - start) as f64 + 0.5) / long as f64 * (end - begin);
    // In steps of 1/256: one that is hit exactly isn't mixed with the next.
    let at = ((share * points as f64 - 0.5) * 256.0).round() as i64;
    let at = at.clamp(0, most * 256);
    Between {
      a: (at / 256) as usize,
      b: (at / 256 + 1).min(most) as usize,
      part: (at % 256) as u32,
    }
  });
  (first as usize, all.collect())
}

/// One of a picture's planes, of points of `N` bytes.
struct Plane<'a, const N: usize> {
  points: &'a [[u8; N]],
  alpha: Option<&'a [u8]>,
  wide: usize,
  high: usize,
}

/// `level` of 256 of a value, with `a` of 255 of it there, over another.
fn over(under: u8, value: u32, a: u32, level: u32) -> u8 {
  const ALL: u32 = 255 * 256;
  let sum = u32::from(under) * (ALL - a * level) + value * 255 * level;
  ((sum + ALL / 2) / ALL).min(255) as u8
}

impl<const N: usize> Plane<'_, N> {
  fn lay(
    &self,
    frame: &mut [[u8; N]],
    (wide, high): (usize, usize),
    crop: &Crop,
    to: (i64, i64, i64, i64),
    level: u32,
  ) {
    let across = crop.left..1.0 - crop.right;
    let down = crop.top..1.0 - crop.bottom;
    let (x, columns) = betweens((to.0, to.2), wide, across, self.wide);
    let (y, rows) = betweens((to.1, to.3), high, down, self.high);
    let straight = columns.iter().all(|c| c.part == 0)
      && columns.windows(2).all(|c| c[1].a == c[0].a + 1)
      && self.alpha.is_none()
      && level == 256;
    let Some(begins) = columns.first().map(|c| c.a) else {
      return;
    };
    for (i, row) in rows.iter().enumerate() {
      let start = (y + i) * wide + x;
      let out = &mut frame[start..start + columns.len()];
      let (above, below) = (row.a * self.wide, row.b * self.wide);
      if straight && row.part == 0 {
        out.copy_from_slice(&self.points[above + begins..above + begins + out.len()]);
        continue;
      }
      let down = row.part;
      for (out, c) in out.iter_mut().zip(&columns) {
        let mix = |of: &dyn Fn(usize) -> u8| -> u32 {
          let along = |line: usize| {
            u32::from(of(line + c.a)) * (256 - c.part) + u32::from(of(line + c.b)) * c.part
          };
          let sum = along(above) * (256 - down) + along(below) * down;
          (sum + (1 << 15)) >> 16
        };
        let a = self.alpha.map_or(255, |a| mix(&|i| a[i]));
        for (n, out) in out.iter_mut().enumerate() {
          *out = over(*out, mix(&|i| self.points[i][n]), a, level);
        }
      }
    }
  }
}

/// Lays a picture into a frame, over what is there: what isn't cut off of it,
/// at `to`, `level` of it.
pub fn lay(frame: &mut [u8], size: (u32, u32), layer: &Layer, crop: &Crop, to: Rect, level: f32) {
  let (wide, high) = (size.0 as usize, size.1 as usize);
  let (w, h) = (layer.size.0 as usize, layer.size.1 as usize);
  let level = (level.clamp(0.0, 1.0) * 256.0).round() as u32;
  let whole = |v: f32| (f64::from(v) / 2.0).round() as i64;
  // Even places and sizes, as color has them.
  let (x, y) = (whole(to.x), whole(to.y));
  let half = (
    x,
    y,
    (whole(to.right()) - x).max(1),
    (whole(to.bottom()) - y).max(1),
  );
  let there = frame.len() >= wide * high * 3 / 2 && layer.nv12.len() >= w * h * 3 / 2;
  if !there || level == 0 || w < 2 || h < 2 {
    return;
  }
  let (light, color) = frame.split_at_mut(wide * high);
  let (from_light, from_color) = layer.nv12.split_at(w * h);
  let full = (half.0 * 2, half.1 * 2, half.2 * 2, half.3 * 2);
  Plane::<1> {
    points: from_light.as_chunks().0,
    alpha: layer.alpha.map(|a| a.full.as_slice()),
    wide: w,
    high: h,
  }
  .lay(light.as_chunks_mut().0, (wide, high), crop, full, level);
  Plane::<2> {
    points: from_color.as_chunks().0,
    alpha: layer.alpha.map(|a| a.half.as_slice()),
    wide: w / 2,
    high: h / 2,
  }
  .lay(
    color.as_chunks_mut().0,
    (wide / 2, high / 2),
    crop,
    half,
    level,
  );
}

/// How much there is of each point, made soft: three passes of a mean over
/// `by` points to each side are near enough to how light spreads.
pub fn soften(alpha: &mut [u8], (wide, high): (usize, usize), by: usize) {
  if by == 0 || alpha.len() < wide * high {
    return;
  }
  let mut line = Vec::new();
  let mut pass = |alpha: &mut [u8], first: usize, step: usize, n: usize| {
    line.clear();
    line.extend((0..n).map(|i| u32::from(alpha[first + i * step])));
    let count = (2 * by + 1) as u32;
    let mut sum: u32 = line.iter().take(by).sum();
    for i in 0..n {
      sum += line.get(i + by).copied().unwrap_or(0);
      alpha[first + i * step] = ((sum + count / 2) / count) as u8;
      if i >= by {
        sum -= line[i - by];
      }
    }
  };
  for _ in 0..3 {
    for y in 0..high {
      pass(alpha, y * wide, 1, wide);
    }
    for x in 0..wide {
      pass(alpha, x, wide, high);
    }
  }
}

/// A soft shadow under what is drawn (blue, green, red and how much there is,
/// multiplied already), `down` points lower.
pub fn shade(bgra: &mut [u8], (wide, high): (usize, usize), by: usize, down: usize, dark: f32) {
  let points = bgra.as_chunks_mut::<4>().0;
  if points.len() < wide * high {
    return;
  }
  let mut shadow = vec![0; wide * high];
  let lower = down.min(high) * wide;
  for (to, from) in shadow[lower..].iter_mut().zip(points.iter()) {
    *to = from[3];
  }
  soften(&mut shadow, (wide, high), by);
  for (p, s) in points.iter_mut().zip(shadow) {
    let left = f32::from(255 - p[3]) / 255.0;
    p[3] = p[3].saturating_add((f32::from(s) * dark * left) as u8);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
  }

  fn gray(size: (u32, u32), v: u8) -> Still {
    let mut nv12 = crate::plan::black(size);
    nv12[..(size.0 * size.1) as usize].fill(v);
    Still {
      size,
      nv12,
      alpha: None,
    }
  }

  #[test]
  fn a_picture_of_the_same_size_goes_in_as_it_is() {
    let mut pic = gray((8, 4), 0);
    for (i, v) in pic.nv12.iter_mut().enumerate() {
      *v = 16 + i as u8;
    }
    let mut frame = crate::plan::black((8, 4));
    let all = Crop::default();
    lay(
      &mut frame,
      (8, 4),
      &pic.layer(),
      &all,
      rect(0.0, 0.0, 8.0, 4.0),
      1.0,
    );
    assert_eq!(frame, pic.nv12);
  }

  #[test]
  fn it_is_laid_where_it_should_be_and_no_further() {
    let mut frame = crate::plan::black((8, 4));
    let pic = gray((4, 2), 200);
    let all = Crop::default();
    lay(
      &mut frame,
      (8, 4),
      &pic.layer(),
      &all,
      rect(2.0, 2.0, 4.0, 2.0),
      1.0,
    );
    assert_eq!(&frame[8..16], &[16; 8]);
    assert_eq!(&frame[16..24], &[16, 16, 200, 200, 200, 200, 16, 16]);
    // Half past the edge, and half of its light.
    let mut frame = crate::plan::black((8, 4));
    lay(
      &mut frame,
      (8, 4),
      &pic.layer(),
      &all,
      rect(-2.0, 0.0, 4.0, 2.0),
      0.5,
    );
    assert_eq!(&frame[..4], &[108, 108, 16, 16]);
    // Somewhere else altogether.
    let was = frame.clone();
    lay(
      &mut frame,
      (8, 4),
      &pic.layer(),
      &all,
      rect(90.0, 0.0, 4.0, 2.0),
      1.0,
    );
    assert_eq!(frame, was);
  }

  #[test]
  fn only_what_isnt_cut_off_is_seen() {
    let mut pic = gray((8, 2), 0);
    for (i, v) in pic.nv12[..16].iter_mut().enumerate() {
      *v = if i % 8 < 4 { 50 } else { 200 };
    }
    let right = Crop {
      left: 0.5,
      ..Crop::default()
    };
    let mut frame = crate::plan::black((4, 2));
    lay(
      &mut frame,
      (4, 2),
      &pic.layer(),
      &right,
      rect(0.0, 0.0, 4.0, 2.0),
      1.0,
    );
    assert_eq!(&frame[..8], &[200; 8]);
  }

  #[test]
  fn colors_come_from_red_green_and_blue() {
    // White, black, red that is half there, and nothing.
    let bgra = [
      [255, 255, 255, 255],
      [0, 0, 0, 255],
      [0, 0, 128, 128],
      [0, 0, 0, 0],
    ];
    let s = Still::from_bgra(bgra.as_flattened(), (2, 2));
    assert_eq!(s.size, (2, 2));
    assert_eq!(&s.nv12[..2], &[235, 16]);
    assert_eq!(s.nv12[3], 0, "nothing adds nothing");
    let a = s.alpha.as_ref().expect("it can be seen through");
    assert_eq!(
      (a.full.as_slice(), a.half.as_slice()),
      (&[255, 255, 128, 0][..], &[160][..])
    );
    // Over gray, what isn't there leaves it.
    let mut frame = gray((2, 2), 100).nv12;
    lay(
      &mut frame,
      (2, 2),
      &s.layer(),
      &Crop::default(),
      rect(0.0, 0.0, 2.0, 2.0),
      1.0,
    );
    assert_eq!((frame[0], frame[1], frame[3]), (235, 16, 100));
    // Solid pictures don't carry it; an odd size gets even.
    let solid = Still::from_bgra(&[9, 9, 9, 255].repeat(3), (3, 1));
    assert_eq!((solid.size, solid.alpha), ((4, 2), None));
    assert_eq!(solid.nv12.len(), 12);
  }

  #[test]
  fn larger_and_smaller_ones_are_mixed_from_their_neighbors() {
    let mut pic = gray((4, 2), 0);
    pic.nv12[..8].copy_from_slice(&[40, 40, 80, 80, 40, 40, 80, 80]);
    let mut frame = crate::plan::black((8, 4));
    let all = Crop::default();
    lay(
      &mut frame,
      (8, 4),
      &pic.layer(),
      &all,
      rect(0.0, 0.0, 8.0, 4.0),
      1.0,
    );
    assert_eq!(&frame[..8], &[40, 40, 40, 50, 70, 80, 80, 80]);
  }

  #[test]
  fn a_shadow_is_soft_and_only_where_nothing_is() {
    let mut bgra = vec![0u8; 9 * 9 * 4];
    let middle = (4 * 9 + 4) * 4;
    bgra[middle..middle + 4].copy_from_slice(&[255; 4]);
    shade(&mut bgra, (9, 9), 1, 0, 1.0);
    let a = |x: usize, y: usize| bgra[(y * 9 + x) * 4 + 3];
    assert_eq!(bgra[middle..middle + 4], [255; 4]);
    assert!(a(5, 4) > a(6, 4) && a(6, 4) > 0 && a(0, 0) == 0);
    assert_eq!(a(3, 4), a(5, 4), "the same to each side");
  }
}
