//! What part of a screen is recorded, how large, and how good.

use crate::wire::Area;

/// Encoders don't take less in a direction.
const LEAST: i32 = 64;
/// The most that every graphics card's encoder takes: 4K and a little.
const LONGEST: f32 = 4096.0;
const LARGEST: f32 = 4096.0 * 2304.0;

/// From one place to another within the screen, large enough and even.
fn side(from: i32, long: i32, screen: i32) -> (i32, i32) {
  let screen = screen.max(LEAST);
  let to = (from + long).clamp(0, screen);
  let from = from.clamp(0, screen);
  let long = (to - from).max(LEAST) & !1;
  (from.min(screen - long), long)
}

/// The part of the screen that is recorded when `wanted` is asked for. Both
/// are on the whole desktop; it is given from the screen's corner.
#[must_use]
pub fn part(screen: Area, wanted: Area) -> Area {
  let (x, w) = side(wanted.x - screen.x, wanted.w, screen.w);
  let (y, h) = side(wanted.y - screen.y, wanted.h, screen.h);
  Area { x, y, w, h }
}

/// The size of the pictures in the file: the part's own, unless no encoder
/// takes that.
#[must_use]
pub fn size(part: Area) -> (u32, u32) {
  let (w, h) = (part.w as f32, part.h as f32);
  let by = (LONGEST / w.max(h)).min((LARGEST / (w * h)).sqrt());
  if by >= 1.0 {
    return (part.w as u32, part.h as u32);
  }
  let even = |v: f32| ((v * by) as u32).max(LEAST as u32) & !1;
  (even(w), even(h))
}

/// Bits a second that text and edges stay sharp with. Twice the pictures
/// don't need twice as many: they differ less.
#[must_use]
pub fn bits((w, h): (u32, u32), fps: u32) -> u32 {
  let pixels = f64::from(w) * f64::from(h);
  let pace = (f64::from(fps) / 30.0).sqrt();
  (pixels * 3.6 * pace).clamp(1_500_000.0, 50_000_000.0) as u32
}

#[cfg(test)]
mod tests {
  use super::*;

  const fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
    Area { x, y, w, h }
  }

  const SCREEN: Area = area(-1920, 0, 1920, 1080);

  #[test]
  fn a_part_is_within_the_screen_and_even() {
    let got = part(SCREEN, area(-1820, 50, 801, 601));
    assert_eq!(got, area(100, 50, 800, 600));
    assert_eq!(part(SCREEN, SCREEN), area(0, 0, 1920, 1080));
    // Over the edge to the next screen.
    assert_eq!(
      part(SCREEN, area(-300, 900, 900, 900)),
      area(1620, 900, 300, 180)
    );
    // Too small for an encoder.
    assert_eq!(
      part(SCREEN, area(-10, 1070, 5, 5)),
      area(1856, 1016, 64, 64)
    );
  }

  #[test]
  fn only_what_no_encoder_takes_is_made_smaller() {
    assert_eq!(size(area(0, 0, 3840, 2160)), (3840, 2160));
    assert_eq!(size(area(0, 0, 1440, 2560)), (1440, 2560));
    assert_eq!(size(area(0, 0, 5120, 1440)), (4096, 1152));
    let (w, h) = size(area(0, 0, 5120, 2880));
    assert!(w * h <= 4096 * 2304 && w % 2 == 0 && h % 2 == 0);
  }

  #[test]
  fn more_pixels_get_more_bits() {
    assert!(bits((1920, 1080), 30) > 7_000_000);
    assert!(bits((1920, 1080), 60) < 2 * bits((1920, 1080), 30));
    assert_eq!(bits((64, 64), 30), 1_500_000);
    assert!(bits((4096, 2304), 60) > bits((3840, 2160), 60));
  }
}
