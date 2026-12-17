//! The pixels around one, each as a square, as a picture of its own.

/// How the box is drawn, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
  pub wide: u32,
  pub tall: u32,
  /// The pixel in the middle.
  pub at: (i32, i32),
  /// How large each is drawn.
  pub cell: f32,
}

/// What lies past the edge of the screens, as BGRA.
const BEYOND: [u8; 4] = [0x1C, 0x18, 0x17, 255];
/// Squares smaller than this have no lines between them.
const LINED: f32 = 9.0;
/// Around the middle: dark outside, light inside, so that it is seen on any color.
const RING: [[u8; 4]; 2] = [[0, 0, 0, 255], [255, 255, 255, 255]];

impl Lens {
  /// Which of the pixels is drawn at each place along one side, and whether
  /// that place is a line before the next.
  fn places(&self, long: u32, at: i32) -> Vec<(i32, bool)> {
    let half = long as f32 / 2.0;
    let which = |i: f32| ((i - half) / self.cell + 0.5).floor() as i32;
    let lined = self.cell >= LINED;
    let each = (0..long).map(|i| {
      let i = i as f32 + 0.5;
      (at + which(i), lined && which(i - 1.0) != which(i))
    });
    each.collect()
  }

  /// BGRA, row by row. `pixel` says what is on the screen.
  pub fn draw(&self, pixel: impl Fn(i32, i32) -> Option<[u8; 4]>) -> Vec<u8> {
    let across = self.places(self.wide, self.at.0);
    let down = self.places(self.tall, self.at.1);
    let mut all = Vec::with_capacity((self.wide * self.tall * 4) as usize);
    // Rows of the same pixels differ only in their lines.
    let mut row: (Option<i32>, Vec<[u8; 4]>) = (None, Vec::new());
    for (y, line) in down {
      if row.0 != Some(y) {
        let mut last = None;
        let each = across.iter().map(|(x, _)| match last {
          Some((same, color)) if same == *x => color,
          _ => {
            let color = pixel(*x, y).unwrap_or(BEYOND);
            last = Some((*x, color));
            color
          }
        });
        row = (Some(y), each.collect());
      }
      for (color, (_, upright)) in row.1.iter().zip(&across) {
        let color = if line || *upright {
          shade(*color)
        } else {
          *color
        };
        all.extend(color);
      }
    }
    self.ring(&mut all);
    all
  }

  /// Marks the pixel in the middle.
  fn ring(&self, all: &mut [u8]) {
    let side = self.cell.round().max(3.0) as i32;
    let from = |long: u32| (long as f32 / 2.0 - self.cell / 2.0).round() as i32;
    let (left, top) = (from(self.wide), from(self.tall));
    for (out, color) in (1..=2).rev().zip(RING) {
      let (low, high) = (-out, side - 1 + out);
      for i in low..=high {
        for (dx, dy) in [(i, low), (i, high), (low, i), (high, i)] {
          let (x, y) = (left + dx, top + dy);
          if (0..self.wide as i32).contains(&x) && (0..self.tall as i32).contains(&y) {
            let at = (y as usize * self.wide as usize + x as usize) * 4;
            all[at..at + 4].copy_from_slice(&color);
          }
        }
      }
    }
  }
}

/// A line between two squares: a little darker, or lighter on what is dark.
fn shade([b, g, r, a]: [u8; 4]) -> [u8; 4] {
  let light = u16::from(b) + 2 * u16::from(g) + u16::from(r) > 4 * 96;
  let to = if light { 0 } else { 255 };
  let mix = |v: u8| ((u16::from(v) * 7 + to) / 8) as u8;
  [mix(b), mix(g), mix(r), a]
}

#[cfg(test)]
mod tests {
  use super::*;

  fn numbered(x: i32, y: i32) -> Option<[u8; 4]> {
    (x >= 0 && y >= 0).then_some([x as u8, y as u8, 7, 255])
  }

  fn at(lens: &Lens, all: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * lens.wide + x) * 4) as usize;
    [all[i], all[i + 1], all[i + 2], all[i + 3]]
  }

  #[test]
  fn the_pixel_pointed_at_is_in_the_middle() {
    for (wide, cell) in [(60, 4.0), (61, 8.0), (80, 12.0), (80, 7.3)] {
      let lens = Lens {
        wide,
        tall: 60,
        at: (20, 30),
        cell,
      };
      let all = lens.draw(numbered);
      assert_eq!(all.len(), (wide * 60 * 4) as usize);
      assert_eq!(at(&lens, &all, wide / 2, 30), [20, 30, 7, 255], "{cell}");
    }
  }

  #[test]
  fn each_is_as_large_as_the_others() {
    let lens = Lens {
      wide: 80,
      tall: 40,
      at: (50, 50),
      cell: 8.0,
    };
    let places = lens.places(lens.wide, 50);
    for x in 46..54 {
      assert_eq!(places.iter().filter(|(p, _)| *p == x).count(), 8);
    }
    assert!(places.iter().all(|(_, line)| !line), "too small for lines");
  }

  #[test]
  fn past_the_edge_there_is_nothing() {
    let lens = Lens {
      wide: 40,
      tall: 40,
      at: (0, 0),
      cell: 5.0,
    };
    let all = lens.draw(numbered);
    assert_eq!(at(&lens, &all, 2, 2), BEYOND);
    assert_eq!(at(&lens, &all, 38, 38), [4, 4, 7, 255]);
  }
}
