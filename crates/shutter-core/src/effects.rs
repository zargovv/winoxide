//! Blur and pixelate: patches computed from the frozen screen, used both on
//! screen (as images over the capture) and in the export.

use image::RgbaImage;

use crate::geom::Rect;
use crate::pixels::{Pixels, crop};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
  Blur,
  Pixelate,
  /// Smart erase: rebuilt from the surroundings.
  Erase,
}

/// The patch an effect paints over `rect` (rounded out to whole pixels):
/// straight RGBA, transparent outside the rounded corners.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn patch(src: &dyn Pixels, rect: Rect, effect: Effect, amount: f32, radius: f32) -> RgbaImage {
  let r = rect.round_out();
  let mut img = match effect {
    Effect::Erase => erase(src, r),
    Effect::Pixelate => {
      let mut img = crop(src, r);
      pixelate(&mut img, amount.max(2.0) as u32);
      img
    }
    Effect::Blur => {
      // Blur reads past the edges, so the patch matches its surroundings.
      let m = (amount * 3.0).ceil();
      let wide = Rect::new(r.x - m, r.y - m, r.w + 2.0 * m, r.h + 2.0 * m);
      let mut img = crop(src, wide);
      fill_gaps(&mut img);
      // A strong blur loses nothing when computed at a lower resolution: it
      // is several times cheaper, and the upscale is smooth.
      let k = (amount / 4.0).floor().max(1.0) as u32;
      let (w, h) = img.dimensions();
      if k > 1 && w / k >= 2 && h / k >= 2 {
        use image::imageops::{FilterType, resize};
        let mut small = resize(&img, w / k, h / k, FilterType::Triangle);
        blur(&mut small, amount / k as f32);
        img = resize(&small, w, h, FilterType::Triangle);
      } else {
        blur(&mut img, amount);
      }
      image::imageops::crop_imm(&img, m as u32, m as u32, r.w as u32, r.h as u32).to_image()
    }
  };
  round_corners(&mut img, radius);
  img
}

/// How far outside the box smart erase reads its edges, px.
const RING: u32 = 3;

/// Smart erase: what lies in `r` (whole pixels) is replaced by the
/// smoothest surface that meets its four edges. Each edge is read just
/// outside the box (the median across a thin ring) and cleaned with a
/// running median along it, so flat colour, gradients, and text that
/// crosses the edge all come out clean.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h; the patch as u, v"
)]
pub fn erase(src: &dyn Pixels, r: Rect) -> RgbaImage {
  let (w, h) = (r.w.max(1.0) as u32, r.h.max(1.0) as u32);
  let k = RING as f32;
  let mut img = crop(
    src,
    Rect::new(r.x - k, r.y - k, r.w + 2.0 * k, r.h + 2.0 * k),
  );
  fill_gaps(&mut img);
  let at = |x: u32, y: u32| img.get_pixel_checked(x, y).map_or([0; 4], |p| p.0);
  let (o, wr, hr) = (RING, RING + w, RING + h);
  let top: Vec<[u8; 4]> = (0..w)
    .map(|i| median((0..RING).map(|d| at(o + i, d))))
    .collect();
  let bottom: Vec<[u8; 4]> = (0..w)
    .map(|i| median((0..RING).map(|d| at(o + i, hr + d))))
    .collect();
  let left: Vec<[u8; 4]> = (0..h)
    .map(|j| median((0..RING).map(|d| at(d, o + j))))
    .collect();
  let right: Vec<[u8; 4]> = (0..h)
    .map(|j| median((0..RING).map(|d| at(wr + d, o + j))))
    .collect();
  let (top, bottom, left, right) = (
    running_median(&top),
    running_median(&bottom),
    running_median(&left),
    running_median(&right),
  );
  let u = harmonic(
    w as usize,
    h as usize,
    &Edges {
      top,
      bottom,
      left,
      right,
    },
  );
  RgbaImage::from_fn(w, h, |x, y| {
    let c = u
      .get(y as usize * w as usize + x as usize)
      .copied()
      .unwrap_or_default();
    image::Rgba([
      c[0].round().clamp(0.0, 255.0) as u8,
      c[1].round().clamp(0.0, 255.0) as u8,
      c[2].round().clamp(0.0, 255.0) as u8,
      255,
    ])
  })
}

/// The colours around a box, each edge from its start (left or top).
struct Edges {
  top: Vec<[f32; 4]>,
  bottom: Vec<[f32; 4]>,
  left: Vec<[f32; 4]>,
  right: Vec<[f32; 4]>,
}

impl Edges {
  /// Half the resolution (pairs averaged; an odd last one kept).
  fn half(&self) -> Edges {
    let down = |v: &[[f32; 4]]| -> Vec<[f32; 4]> {
      v.chunks(2)
        .map(|p| std::array::from_fn(|c| p.iter().map(|q| q[c]).sum::<f32>() / p.len() as f32))
        .collect()
    };
    Edges {
      top: down(&self.top),
      bottom: down(&self.bottom),
      left: down(&self.left),
      right: down(&self.right),
    }
  }
}

/// The smoothest surface with these edges (Laplace's equation, solved
/// coarse to fine): a pattern on an edge fades within a few pixels of it,
/// a gradient across the box carries through. Row-major RGB.
#[expect(
  clippy::many_single_char_names,
  reason = "a grid reads best as w, h, i, j; neighbours as n, s, e, w"
)]
fn harmonic(w: usize, h: usize, e: &Edges) -> Vec<[f32; 3]> {
  let at = |v: &[[f32; 4]], i: usize| v.get(i).copied().unwrap_or_default();
  let small = w < 24 || h < 24;
  let mut u: Vec<[f32; 3]> = if small {
    // Start from the straight blend between opposite edges.
    (0..w * h)
      .map(|k| {
        let (i, j) = (k % w, k / w);
        let fu = (i as f32 + 0.5) / w as f32;
        let fv = (j as f32 + 0.5) / h as f32;
        std::array::from_fn(|c| {
          let ud = (1.0 - fv) * at(&e.top, i)[c] + fv * at(&e.bottom, i)[c];
          let lr = (1.0 - fu) * at(&e.left, j)[c] + fu * at(&e.right, j)[c];
          f32::midpoint(ud, lr)
        })
      })
      .collect()
  } else {
    // Coarse cell i covers fine cells 2i and 2i + 1.
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let coarse = harmonic(hw, hh, &e.half());
    // Bilinear up.
    (0..w * h)
      .map(|k| {
        let (i, j) = (k % w, k / w);
        let x = (i as f32 / 2.0 - 0.25).clamp(0.0, (hw - 1) as f32);
        let y = (j as f32 / 2.0 - 0.25).clamp(0.0, (hh - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(hw - 1), (y0 + 1).min(hh - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let g = |x: usize, y: usize| coarse.get(y * hw + x).copied().unwrap_or_default();
        let (a, b, c, d) = (g(x0, y0), g(x1, y0), g(x0, y1), g(x1, y1));
        std::array::from_fn(|ch| {
          (a[ch] * (1.0 - fx) + b[ch] * fx) * (1.0 - fy) + (c[ch] * (1.0 - fx) + d[ch] * fx) * fy
        })
      })
      .collect()
  };
  // Over-relaxed Gauss-Seidel: many sweeps on the coarsest grid, a few on
  // the finer ones (they start close).
  let sweeps = if small { 4 * w.max(h) + 20 } else { 16 };
  let omega = if small { 1.8 } else { 1.5 };
  for _ in 0..sweeps {
    for j in 0..h {
      for i in 0..w {
        let get = |i: usize, j: usize| u.get(j * w + i).copied().unwrap_or_default();
        let rgb = |p: [f32; 4]| [p[0], p[1], p[2]];
        let n = if j == 0 {
          rgb(at(&e.top, i))
        } else {
          get(i, j - 1)
        };
        let s = if j + 1 == h {
          rgb(at(&e.bottom, i))
        } else {
          get(i, j + 1)
        };
        let wv = if i == 0 {
          rgb(at(&e.left, j))
        } else {
          get(i - 1, j)
        };
        let ev = if i + 1 == w {
          rgb(at(&e.right, j))
        } else {
          get(i + 1, j)
        };
        if let Some(p) = u.get_mut(j * w + i) {
          for c in 0..3 {
            let avg = (n[c] + s[c] + wv[c] + ev[c]) / 4.0;
            p[c] += omega * (avg - p[c]);
          }
        }
      }
    }
  }
  u
}

/// The per-channel median of some pixels.
/// The colour around `r` (straight RGBA): the median of points sampled
/// along a line just outside it. A few dozen pixel reads, cheap enough for
/// every frame of a drag: what a smart erase shows until its fill is ready.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h; colour as r, g, b"
)]
pub fn surround(src: &dyn Pixels, r: Rect) -> Option<[u8; 4]> {
  const N: usize = 64;
  let r = r.round_out();
  let (x0, y0, x1, y1) = (r.x - 2.0, r.y - 2.0, r.right() + 1.0, r.bottom() + 1.0);
  let (w, h) = (x1 - x0, y1 - y0);
  let perimeter = 2.0 * (w + h);
  let found: Vec<[u8; 4]> = (0..N)
    .filter_map(|i| {
      let d = perimeter * i as f32 / N as f32;
      let (x, y) = if d < w {
        (x0 + d, y0)
      } else if d < w + h {
        (x1, y0 + d - w)
      } else if d < 2.0 * w + h {
        (x1 - (d - w - h), y1)
      } else {
        (x0, y1 - (d - 2.0 * w - h))
      };
      src.pixel(x.round() as i32, y.round() as i32)
    })
    .collect();
  if found.is_empty() {
    return None;
  }
  let [b, g, r, _] = median(found.into_iter());
  Some([r, g, b, 255])
}

fn median(px: impl Iterator<Item = [u8; 4]>) -> [u8; 4] {
  let v: Vec<[u8; 4]> = px.collect();
  std::array::from_fn(|c| {
    let mut ch: Vec<u8> = v.iter().map(|p| p[c]).collect();
    ch.sort_unstable();
    ch.get(ch.len() / 2).copied().unwrap_or(0)
  })
}

/// A running per-channel median along an edge: strokes that cross the edge
/// (narrower than half the window) vanish, gradients along it stay.
fn running_median(edge: &[[u8; 4]]) -> Vec<[f32; 4]> {
  let k = (edge.len() / 12).clamp(3, 16);
  (0..edge.len())
    .map(|i| {
      let lo = i.saturating_sub(k);
      let hi = (i + k + 1).min(edge.len());
      let m = median(edge.get(lo..hi).unwrap_or_default().iter().copied());
      m.map(f32::from)
    })
    .collect()
}

/// A flat patch of one colour (straight RGBA) with rounded corners: what
/// a cover shows.
#[must_use]
pub fn flat(rect: Rect, rgba: [u8; 4], radius: f32) -> RgbaImage {
  let r = rect.round_out();
  let mut img = RgbaImage::from_pixel(r.w.max(1.0) as u32, r.h.max(1.0) as u32, image::Rgba(rgba));
  round_corners(&mut img, radius);
  img
}

/// Pixels outside every monitor are transparent; give them their nearest
/// neighbor in the row, and rows without any the nearest row. A patch that
/// were transparent anywhere would let through what it is to hide.
fn fill_gaps(img: &mut RgbaImage) {
  let w = img.width() as usize;
  let mut full = Vec::new();
  for (y, row) in img.as_mut().chunks_exact_mut(w * 4).enumerate() {
    let first = row.as_chunks::<4>().0.iter().position(|p| p[3] != 0);
    let Some(first) = first else { continue };
    full.push(y);
    let mut last = [0u8; 4];
    last.copy_from_slice(&row[first * 4..first * 4 + 4]);
    for px in row.as_chunks_mut::<4>().0 {
      if px[3] == 0 {
        px.copy_from_slice(&last);
      } else {
        last.copy_from_slice(px);
      }
    }
  }
  let rows = img.height() as usize;
  for y in (0..rows).filter(|_| full.len() < rows) {
    let Some(near) = full.iter().min_by_key(|f| f.abs_diff(y)) else {
      return;
    };
    if *near != y {
      let from = near * w * 4;
      img.as_mut().copy_within(from..from + w * 4, y * w * 4);
    }
  }
}

/// Replace each `block`×`block` cell with its average colour. Cells are
/// aligned to the patch's top-left.
pub fn pixelate(img: &mut RgbaImage, block: u32) {
  let (w, h) = img.dimensions();
  let block = block.max(1);
  for by in (0..h).step_by(block as usize) {
    for bx in (0..w).step_by(block as usize) {
      let (bw, bh) = (block.min(w - bx), block.min(h - by));
      let mut sum = [0u64; 4];
      for y in by..by + bh {
        for x in bx..bx + bw {
          let p = img.get_pixel(x, y).0;
          for (s, c) in sum.iter_mut().zip(p) {
            *s += u64::from(c);
          }
        }
      }
      let n = u64::from(bw * bh);
      let avg = image::Rgba(sum.map(|s| (s / n) as u8));
      for y in by..by + bh {
        for x in bx..bx + bw {
          img.put_pixel(x, y, avg);
        }
      }
    }
  }
}

/// An approximate Gaussian blur (three box passes per axis) of standard
/// deviation `sigma`, edges clamped.
pub fn blur(img: &mut RgbaImage, sigma: f32) {
  if sigma < 0.5 {
    return;
  }
  let (w, h) = (img.width() as usize, img.height() as usize);
  // Box sizes for three passes (Kovesi's construction).
  let boxes = boxes_for_gauss(sigma, 3);
  let mut buf = vec![0u8; w * h * 4];
  for r in boxes {
    box_h(img.as_mut(), &mut buf, w, h, r);
    box_v(&buf, img.as_mut(), w, h, r);
  }
}

fn boxes_for_gauss(sigma: f32, n: usize) -> Vec<usize> {
  let nf = n as f32;
  let w_ideal = (12.0 * sigma * sigma / nf + 1.0).sqrt();
  let mut wl = w_ideal.floor() as i32;
  if wl % 2 == 0 {
    wl -= 1;
  }
  let wu = wl + 2;
  let wlf = wl as f32;
  let m_ideal =
    (12.0 * sigma * sigma - nf * wlf * wlf - 4.0 * nf * wlf - 3.0 * nf) / (-4.0 * wlf - 4.0);
  let m = m_ideal.round() as usize;
  (0..n)
    .map(|i| (((if i < m { wl } else { wu }) - 1) / 2).max(0) as usize)
    .collect()
}

fn box_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
  if r == 0 {
    dst.copy_from_slice(src);
    return;
  }
  let span = (2 * r + 1) as u32;
  for y in 0..h {
    let row = &src[y * w * 4..(y + 1) * w * 4];
    let out = &mut dst[y * w * 4..(y + 1) * w * 4];
    let at = |x: isize, c: usize| u32::from(row[(x.clamp(0, w as isize - 1) as usize) * 4 + c]);
    for c in 0..4 {
      let mut acc: u32 = (-(r as isize)..=r as isize).map(|x| at(x, c)).sum();
      for x in 0..w {
        out[x * 4 + c] = ((acc + span / 2) / span) as u8;
        acc += at(x as isize + r as isize + 1, c);
        acc -= at(x as isize - r as isize, c);
      }
    }
  }
}

fn box_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
  if r == 0 {
    dst.copy_from_slice(src);
    return;
  }
  let span = (2 * r + 1) as u32;
  let at = |x: usize, y: isize, c: usize| {
    u32::from(src[((y.clamp(0, h as isize - 1) as usize) * w + x) * 4 + c])
  };
  for x in 0..w {
    for c in 0..4 {
      let mut acc: u32 = (-(r as isize)..=r as isize).map(|y| at(x, y, c)).sum();
      for y in 0..h {
        dst[(y * w + x) * 4 + c] = ((acc + span / 2) / span) as u8;
        acc += at(x, y as isize + r as isize + 1, c);
        acc -= at(x, y as isize - r as isize, c);
      }
    }
  }
}

/// Clear the corners outside a rounded rectangle of radius `r` (antialiased).
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn round_corners(img: &mut RgbaImage, r: f32) {
  let (w, h) = img.dimensions();
  let r = r.min(w as f32 / 2.0).min(h as f32 / 2.0);
  if r < 0.5 {
    return;
  }
  let ri = r.ceil() as u32;
  for y in 0..ri.min(h) {
    for x in 0..ri.min(w) {
      // Distance of the pixel centre from the corner circle's centre.
      let d = Pt2(r - (x as f32 + 0.5), r - (y as f32 + 0.5)).len();
      let cover = (r - d + 0.5).clamp(0.0, 1.0);
      if cover >= 1.0 {
        continue;
      }
      for (cx, cy) in [
        (x, y),
        (w - 1 - x, y),
        (x, h - 1 - y),
        (w - 1 - x, h - 1 - y),
      ] {
        let p = img.get_pixel_mut(cx, cy);
        p.0[3] = (f32::from(p.0[3]) * cover) as u8;
      }
    }
  }
}

struct Pt2(f32, f32);
impl Pt2 {
  fn len(&self) -> f32 {
    if self.0 < 0.0 || self.1 < 0.0 {
      // Inside the straight part of the edge.
      return 0.0;
    }
    self.0.hypot(self.1)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn pixelate_averages_cells() {
    let mut img = RgbaImage::from_fn(4, 2, |x, _| {
      image::Rgba([if x < 2 { 0 } else { 200 }, 0, 0, 255])
    });
    pixelate(&mut img, 2);
    assert_eq!(img.get_pixel(1, 1).0[0], 0);
    assert_eq!(img.get_pixel(3, 0).0[0], 200);
    pixelate(&mut img, 4);
    assert_eq!(img.get_pixel(0, 0).0[0], 100);
  }

  #[test]
  fn blur_spreads_an_edge_and_keeps_flat_areas() {
    let mut img = RgbaImage::from_fn(40, 4, |x, _| {
      image::Rgba([if x < 20 { 0 } else { 255 }, 9, 9, 255])
    });
    blur(&mut img, 3.0);
    let at = |x| img.get_pixel(x, 1).0[0];
    assert_eq!(at(0), 0);
    assert_eq!(at(39), 255);
    assert!(at(19) > 60 && at(19) < 140, "the edge is soft: {}", at(19));
    assert!(at(17) < at(19) && at(19) < at(21));
    assert_eq!(img.get_pixel(5, 1).0[1], 9);
  }

  #[test]
  fn rounded_corners_clear_only_the_corner() {
    let mut img = RgbaImage::from_pixel(20, 20, image::Rgba([1, 2, 3, 255]));
    round_corners(&mut img, 6.0);
    assert_eq!(img.get_pixel(0, 0).0[3], 0);
    assert_eq!(img.get_pixel(19, 19).0[3], 0);
    assert_eq!(img.get_pixel(10, 0).0[3], 255);
    assert_eq!(img.get_pixel(6, 6).0[3], 255);
  }

  struct Img(RgbaImage);

  impl Pixels for Img {
    fn planes(&self) -> Vec<crate::pixels::Plane<'_>> {
      vec![crate::pixels::Plane {
        rect: Rect::new(0.0, 0.0, self.0.width() as f32, self.0.height() as f32),
        width: self.0.width(),
        height: self.0.height(),
        bgra: self.0.as_raw(),
      }]
    }
  }

  #[test]
  fn erase_removes_text_from_flat_and_graded_backgrounds() {
    // A horizontal gradient with dark "text" strokes, one crossing the edge
    // (stored BGRA, as captures are).
    let bg = |x: u32| (40 + x * 2) as u8;
    let mut img = RgbaImage::from_fn(100, 40, |x, _| image::Rgba([200, 90, bg(x), 255]));
    for x in 30..70 {
      for y in 15..25 {
        if x % 5 < 2 {
          img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
        }
      }
    }
    for y in 5..35 {
      img.put_pixel(50, y, image::Rgba([0, 0, 0, 255]));
    }
    let src = Img(img);
    let out = erase(&src, Rect::new(25.0, 10.0, 50.0, 20.0));
    assert_eq!(out.dimensions(), (50, 20));
    for (x, y, p) in out.enumerate_pixels() {
      let want = i32::from(bg(25 + x));
      assert!(
        (i32::from(p.0[0]) - want).abs() <= 3,
        "({x}, {y}): {} for {want}",
        p.0[0]
      );
      assert!((i32::from(p.0[1]) - 90).abs() <= 1 && p.0[3] == 255);
    }
  }

  #[test]
  fn nothing_shows_through_a_blur_at_the_edge_of_a_screen() {
    let (w, h) = (120u32, 60u32);
    // Text of black and white stripes.
    let screen = vec![crate::pixels::OwnedPlane {
      rect: Rect::new(0.0, 0.0, w as f32, h as f32),
      width: w,
      height: h,
      bgra: (0..w * h)
        .flat_map(|i| {
          [if i % w / 3 % 2 == 0 { 0 } else { 255 }; 3]
            .into_iter()
            .chain([255])
        })
        .collect(),
    }];
    let corners = [(0.0, 0.0), (80.0, 0.0), (0.0, 30.0), (80.0, 30.0)];
    for (x, y) in corners {
      for amount in [12.0, 48.0] {
        let p = patch(
          &screen,
          Rect::new(x, y, 40.0, 30.0),
          Effect::Blur,
          amount,
          0.0,
        );
        assert!(p.pixels().all(|p| p.0[3] == 255), "opaque at {x},{y}");
        let row = |y: u32| (2..38).map(move |x| (x, y));
        let all = (0..30).flat_map(row).map(|(x, y)| p.get_pixel(x, y).0[0]);
        let (low, high) = all.fold((255, 0), |(l, h), c| (l.min(c), h.max(c)));
        assert!(
          high - low < 60,
          "still {low} to {high} at {x},{y} by {amount}"
        );
      }
    }
  }

  #[test]
  fn a_cover_is_flat_with_round_corners() {
    let p = flat(Rect::new(0.0, 0.0, 12.0, 8.0), [9, 8, 7, 255], 3.0);
    assert_eq!(p.get_pixel(6, 4).0, [9, 8, 7, 255]);
    assert_eq!(p.get_pixel(0, 0).0[3], 0);
  }

  #[test]
  fn the_surround_is_the_colour_around_a_box_not_inside_it() {
    // Stored BGRA: a blue-ish background, a white box, one odd pixel on the
    // ring that the median ignores.
    let mut img = RgbaImage::from_fn(60, 40, |x, y| {
      let inside = (20..40).contains(&x) && (10..30).contains(&y);
      image::Rgba(if inside {
        [255, 255, 255, 255]
      } else {
        [200, 80, 30, 255]
      })
    });
    img.put_pixel(18, 8, image::Rgba([0, 0, 0, 255]));
    let src = Img(img);
    assert_eq!(
      surround(&src, Rect::new(20.0, 10.0, 20.0, 20.0)),
      Some([30, 80, 200, 255])
    );
    assert_eq!(surround(&src, Rect::new(500.0, 500.0, 10.0, 10.0)), None);
  }

  #[test]
  fn erase_carries_a_gradient_across_a_large_box() {
    let bg = |x: u32, y: u32| (20 + x / 6 + y / 10) as u8;
    let mut img = RgbaImage::from_fn(900, 700, |x, y| image::Rgba([60, bg(x, y), 120, 255]));
    for y in 100..600 {
      for x in 100..800 {
        if (x / 7 + y / 11) % 3 == 0 {
          img.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
      }
    }
    let src = Img(img);
    let t = std::time::Instant::now();
    let out = erase(&src, Rect::new(90.0, 90.0, 720.0, 520.0));
    let took = t.elapsed();
    for (x, y, p) in out.enumerate_pixels() {
      let want = i32::from(bg(90 + x, 90 + y));
      assert!(
        (i32::from(p.0[1]) - want).abs() <= 3,
        "({x}, {y}): {} for {want}",
        p.0[1]
      );
    }
    eprintln!("720×520 erased in {took:?}");
  }
}
