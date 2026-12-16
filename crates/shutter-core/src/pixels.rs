//! The frozen screen: one BGRA plane per monitor, addressed in capture space.

use image::RgbaImage;

use crate::geom::{Pt, Rect};

/// One monitor's pixels: BGRA, rows top-down, `stride` = `width * 4`.
#[derive(Clone, Copy, Debug)]
pub struct Plane<'a> {
  /// Where the plane lies in capture space (whole pixels).
  pub rect: Rect,
  pub width: u32,
  pub height: u32,
  pub bgra: &'a [u8],
}

impl Plane<'_> {
  /// The BGRA pixel at capture-space `(x, y)`, if this plane has it.
  #[must_use]
  pub fn get(&self, x: i32, y: i32) -> Option<[u8; 4]> {
    let lx = x - self.rect.x as i32;
    let ly = y - self.rect.y as i32;
    if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
      return None;
    }
    let i = (ly as usize * self.width as usize + lx as usize) * 4;
    let p = self.bgra.get(i..i + 4)?;
    Some([p[0], p[1], p[2], p[3]])
  }
}

/// Anything that holds the frozen screen.
pub trait Pixels {
  fn planes(&self) -> Vec<Plane<'_>>;

  /// The BGRA pixel at a capture-space position (whole pixels).
  fn pixel(&self, x: i32, y: i32) -> Option<[u8; 4]> {
    self.planes().iter().find_map(|p| p.get(x, y))
  }

  /// The union of all planes.
  fn bounds(&self) -> Rect {
    self
      .planes()
      .iter()
      .map(|p| p.rect)
      .reduce(|a, b| a.union(&b))
      .unwrap_or_default()
  }
}

/// Copy `rect` (rounded out to whole pixels) into straight RGBA. Parts not
/// covered by any monitor stay transparent.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn crop(src: &dyn Pixels, rect: Rect) -> RgbaImage {
  let r = rect.round_out();
  let (w, h) = (r.w.max(1.0) as u32, r.h.max(1.0) as u32);
  let mut out = RgbaImage::new(w, h);
  for plane in src.planes() {
    let Some(part) = plane.rect.intersect(&r) else {
      continue;
    };
    let (px0, py0) = (
      (part.x - plane.rect.x) as usize,
      (part.y - plane.rect.y) as usize,
    );
    let (ox0, oy0) = ((part.x - r.x) as usize, (part.y - r.y) as usize);
    let pw = part.w as usize;
    let dst = out.as_mut();
    for row in 0..part.h as usize {
      let s = ((py0 + row) * plane.width as usize + px0) * 4;
      let d = ((oy0 + row) * w as usize + ox0) * 4;
      let (Some(src_row), Some(dst_row)) =
        (plane.bgra.get(s..s + pw * 4), dst.get_mut(d..d + pw * 4))
      else {
        continue;
      };
      for (o, i) in dst_row
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(src_row.as_chunks::<4>().0)
      {
        o[0] = i[2];
        o[1] = i[1];
        o[2] = i[0];
        o[3] = 255;
      }
    }
  }
  out
}

/// An owned plane (what the platform's capture returns).
#[derive(Clone, Debug)]
pub struct OwnedPlane {
  pub rect: Rect,
  pub width: u32,
  pub height: u32,
  pub bgra: Vec<u8>,
}

impl OwnedPlane {
  #[must_use]
  pub fn view(&self) -> Plane<'_> {
    Plane {
      rect: self.rect,
      width: self.width,
      height: self.height,
      bgra: &self.bgra,
    }
  }
}

impl Pixels for Vec<OwnedPlane> {
  fn planes(&self) -> Vec<Plane<'_>> {
    self.iter().map(OwnedPlane::view).collect()
  }
}

/// `#RRGGBB` of a BGRA pixel.
#[must_use]
pub fn hex(bgra: [u8; 4]) -> String {
  format!("#{:02X}{:02X}{:02X}", bgra[2], bgra[1], bgra[0])
}

/// Perceived brightness 0..1 of a BGRA pixel (sRGB-weighted, not linear).
#[must_use]
pub fn brightness(bgra: [u8; 4]) -> f32 {
  (0.299 * f32::from(bgra[2]) + 0.587 * f32::from(bgra[1]) + 0.114 * f32::from(bgra[0])) / 255.0
}

/// The BGRA pixel at `(x, y)` among already fetched planes (for loops that
/// read many pixels: fetch the planes once).
#[must_use]
pub fn get(planes: &[Plane<'_>], x: i32, y: i32) -> Option<[u8; 4]> {
  planes.iter().find_map(|p| p.get(x, y))
}

/// The nearest whole pixel to a capture-space point.
#[must_use]
pub fn pixel_of(p: Pt) -> (i32, i32) {
  (p.x.floor() as i32, p.y.floor() as i32)
}

#[cfg(test)]
pub(crate) mod tests {
  use super::*;

  /// Two monitors side by side, the second lower; each pixel's blue is its x
  /// and green its y (mod 256).
  pub fn two_screens() -> Vec<OwnedPlane> {
    let make = |x0: f32, y0: f32, w: u32, h: u32| {
      let mut bgra = Vec::with_capacity((w * h * 4) as usize);
      for y in 0..h {
        for x in 0..w {
          let gx = x0 as i32 + x as i32;
          let gy = y0 as i32 + y as i32;
          bgra.extend_from_slice(&[gx.rem_euclid(256) as u8, gy.rem_euclid(256) as u8, 7, 0]);
        }
      }
      OwnedPlane {
        rect: Rect::new(x0, y0, w as f32, h as f32),
        width: w,
        height: h,
        bgra,
      }
    };
    vec![make(0.0, 0.0, 40, 30), make(40.0, 10.0, 20, 30)]
  }

  #[test]
  fn crop_spans_monitors_and_leaves_gaps_clear() {
    let s = two_screens();
    assert_eq!(s.pixel(45, 12), Some([45, 12, 7, 0]));
    assert_eq!(s.pixel(45, 5), None);
    let img = crop(&s, Rect::new(38.0, 4.0, 4.0, 8.0));
    assert_eq!(img.dimensions(), (4, 8));
    // (38, 4) is on the first screen: red is B's 7, blue is x.
    assert_eq!(img.get_pixel(0, 0).0, [7, 4, 38, 255]);
    // (41, 4) is above the second screen: a gap.
    assert_eq!(img.get_pixel(3, 0).0[3], 0);
    // (41, 11) is on the second screen.
    assert_eq!(img.get_pixel(3, 7).0, [7, 11, 41, 255]);
    assert_eq!(s.bounds(), Rect::new(0.0, 0.0, 60.0, 40.0));
  }
}
