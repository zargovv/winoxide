//! Mica for a shape of our own. Windows gives it to whole windows only, and
//! the bar is a piece of one that moves and changes its size. So it is made
//! the way Windows makes it: the wallpaper, far out of focus, at one
//! brightness, under a tint. Made once, when the wallpaper changes.

use gpui::Bounds;

/// A point of the material for so many of the screen's.
pub const GRAIN: f32 = 12.0;
/// Out of focus by so many points of the material, three times over.
const BLUR: usize = 7;
/// How much of the whole wallpaper's color is in each point. A dark corner has
/// none of its own, and what lies there would look like plain gray.
const SHARED: f32 = 0.6;
/// How much of the tint covers the wallpaper's colors.
const TINT: f32 = 0.66;
const DARK: [f32; 3] = [0.150, 0.158, 0.180];
const LIGHT: [f32; 3] = [0.945, 0.953, 0.965];

/// How Windows lays the wallpaper on a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
  /// All of the screen is covered, and what is too much is cut off.
  Cover,
  Stretch,
  /// All of the wallpaper is seen.
  Contain,
}

/// The wallpaper, as small as it may be.
#[derive(Clone, Debug)]
pub struct Paper {
  pub wide: usize,
  pub tall: usize,
  /// Blue, green, red, and one more.
  pub bgra: Vec<u8>,
  pub fit: Fit,
  /// Where it lies, in physical pixels: a screen, or all of them.
  pub on: Bounds<f32>,
  /// Blue, green, red, where there is no wallpaper.
  pub ground: [u8; 3],
}

impl Paper {
  #[expect(clippy::many_single_char_names, reason = "sides and colors")]
  fn at(&self, x: f32, y: f32) -> [f32; 3] {
    let (w, h) = (self.wide as f32, self.tall as f32);
    let (sw, sh) = (self.on.size.width.max(1.0), self.on.size.height.max(1.0));
    let (by_w, by_h) = match self.fit {
      Fit::Stretch => (sw / w, sh / h),
      Fit::Cover => [(sw / w).max(sh / h); 2].into(),
      Fit::Contain => [(sw / w).min(sh / h); 2].into(),
    };
    let u = (x - self.on.origin.x - sw / 2.0) / by_w + w / 2.0;
    let v = (y - self.on.origin.y - sh / 2.0) / by_h + h / 2.0;
    let outside = u < 0.0 || v < 0.0 || u > w || v > h;
    if self.fit == Fit::Contain && outside {
      return self.ground.map(|c| f32::from(c) / 255.0);
    }
    let (u, v) = (
      u.clamp(0.0, w - 1.0) as usize,
      v.clamp(0.0, h - 1.0) as usize,
    );
    let at = (v * self.wide + u) * 4;
    let Some(p) = self.bgra.get(at..at + 3) else {
      return [0.0; 3];
    };
    [p[0], p[1], p[2]].map(|c| f32::from(c) / 255.0)
  }
}

/// The material for a screen, in blue, green, red, alpha, and its size. It is
/// one point larger than the screen on every side, so that nothing else shows
/// at the edges when it is drawn large.
#[must_use]
#[expect(clippy::many_single_char_names, reason = "sides and colors")]
pub fn material(paper: &Paper, screen: Bounds<f32>, scale: f32, dark: bool) -> (u32, u32, Vec<u8>) {
  let grain = GRAIN * scale;
  let (w, h) = (
    (screen.size.width / grain).ceil() as usize + 2,
    (screen.size.height / grain).ceil() as usize + 2,
  );
  let mut points: Vec<[f32; 3]> = Vec::with_capacity(w * h);
  for y in 0..h {
    for x in 0..w {
      points.push(paper.at(
        screen.origin.x + (x as f32 - 0.5) * grain,
        screen.origin.y + (y as f32 - 0.5) * grain,
      ));
    }
  }
  for _ in 0..3 {
    points = blurred(&points, w, h, 1, w);
    points = blurred(&points, h, w, w, 1);
  }
  let mut mean = [0.0f32; 3];
  for p in &points {
    for c in 0..3 {
      mean[c] += p[c] / points.len() as f32;
    }
  }
  let tint = if dark { DARK } else { LIGHT };
  let [r, g, b] = tint;
  let tint = [b, g, r];
  let out = points.into_iter().flat_map(|p| {
    let p = [0, 1, 2].map(|i| p[i] + (mean[i] - p[i]) * SHARED);
    let p = lit(p, light_of(tint));
    let mixed = [0, 1, 2].map(|i| p[i] + (tint[i] - p[i]) * TINT);
    let [b, g, r] = mixed.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    [b, g, r, 255]
  });
  (w as u32, h as u32, out.collect())
}

/// One pass along lines of `n` points, `step` apart; the lines are `next`.
fn blurred(from: &[[f32; 3]], n: usize, lines: usize, step: usize, next: usize) -> Vec<[f32; 3]> {
  let mut to = from.to_vec();
  for line in 0..lines {
    for i in 0..n {
      let mut sum = [0.0; 3];
      for k in 0..=BLUR * 2 {
        let j = (i + k).saturating_sub(BLUR).min(n - 1);
        let p = from[line * next + j * step];
        for c in 0..3 {
          sum[c] += p[c];
        }
      }
      to[line * next + i * step] = sum.map(|s| s / (BLUR * 2 + 1) as f32);
    }
  }
  to
}

/// How bright a color is, blue first.
fn light_of([b, g, r]: [f32; 3]) -> f32 {
  0.30 * r + 0.59 * g + 0.11 * b
}

/// The same color at another brightness. Words on it read on any wallpaper.
fn lit(color: [f32; 3], to: f32) -> [f32; 3] {
  let by = to - light_of(color);
  let moved = color.map(|c| c + by);
  let low = moved.iter().copied().fold(f32::MAX, f32::min);
  let high = moved.iter().copied().fold(f32::MIN, f32::max);
  let mut keep = 1.0f32;
  if low < 0.0 {
    keep = keep.min(to / (to - low));
  }
  if high > 1.0 {
    keep = keep.min((1.0 - to) / (high - to));
  }
  moved.map(|c| to + (c - to) * keep)
}

#[cfg(test)]
mod tests {
  use gpui::{point, size};

  use super::*;

  fn screen() -> Bounds<f32> {
    Bounds::new(point(0.0, 0.0), size(1920.0, 1080.0))
  }

  /// Red on the left half, blue on the right.
  fn paper(fit: Fit) -> Paper {
    let row = [[0u8, 0, 255, 0], [255, 0, 0, 0]];
    let bgra = (0..4).flat_map(|_| [row[0], row[0], row[1], row[1]].concat());
    Paper {
      wide: 4,
      tall: 4,
      bgra: bgra.collect(),
      fit,
      on: screen(),
      ground: [0; 3],
    }
  }

  #[test]
  #[expect(clippy::many_single_char_names, reason = "sides and colors")]
  fn it_takes_the_wallpapers_colors_at_one_brightness() {
    for dark in [true, false] {
      let (w, h, out) = material(&paper(Fit::Cover), screen(), 1.0, dark);
      assert_eq!(out.len(), (w * h * 4) as usize);
      let at = |x: u32| {
        let i = ((h / 2 * w + x) * 4) as usize;
        [out[i], out[i + 1], out[i + 2]].map(|c| f32::from(c) / 255.0)
      };
      let (left, right) = (at(2), at(w - 3));
      assert!(
        left[2] > left[0] && right[0] > right[2],
        "{left:?} {right:?}"
      );
      let bright = out.as_chunks::<4>().0.iter().map(|p| {
        let [b, g, r, _] = p.map(|c| f32::from(c) / 255.0);
        light_of([b, g, r])
      });
      let (low, high) = bright.fold((1.0f32, 0.0f32), |(l, h), b| (l.min(b), h.max(b)));
      assert!(high - low < 0.02, "{low} to {high}");
    }
  }

  #[test]
  fn a_wallpaper_over_all_screens_is_parted() {
    let all = Paper {
      on: Bounds::new(point(-1920.0, 0.0), size(3840.0, 1080.0)),
      ..paper(Fit::Stretch)
    };
    let (w, h, out) = material(&all, screen(), 1.0, true);
    let i = ((h / 2 * w + w - 3) * 4) as usize;
    assert!(out[i] > out[i + 2], "the right screen has the blue half");
  }

  #[test]
  fn beside_a_wallpaper_that_is_seen_whole_there_is_the_ground() {
    let p = paper(Fit::Contain);
    assert_eq!(p.at(5.0, 500.0), [0.0; 3]);
    assert_eq!(p.at(900.0, 500.0), [0.0, 0.0, 1.0]);
  }
}
