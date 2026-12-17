//! Photos that were taken with the camera held otherwise, and those the user
//! turns.

/// Which pixel goes where: the sides swapped first, then mirrored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
  swapped: bool,
  across: bool,
  down: bool,
}

impl Turn {
  /// What a camera wrote, from 1 to 8.
  pub fn of_exif(n: u16) -> Self {
    let (swapped, across, down) = match n {
      2 => (false, true, false),
      3 => (false, true, true),
      4 => (false, false, true),
      5 => (true, false, false),
      6 => (true, false, true),
      7 => (true, true, true),
      8 => (true, true, false),
      _ => (false, false, false),
    };
    Self {
      swapped,
      across,
      down,
    }
  }

  /// And then so many quarters to the right.
  pub fn and_quarters(self, quarters: u8) -> Self {
    (0..quarters % 4).fold(self, |t, _| {
      if t.swapped {
        Self {
          swapped: false,
          across: !t.across,
          down: t.down,
        }
      } else {
        Self {
          swapped: true,
          across: t.across,
          down: !t.down,
        }
      }
    })
  }

  /// A size, before or after.
  pub fn size(self, (wide, tall): (u32, u32)) -> (u32, u32) {
    if self.swapped {
      (tall, wide)
    } else {
      (wide, tall)
    }
  }

  /// Turns pixels of four bytes, of which there are `wide` in a row.
  pub fn apply(self, pixels: Vec<u8>, (wide, tall): (u32, u32)) -> Vec<u8> {
    if self == Self::default() {
      return pixels;
    }
    let (to_wide, to_tall) = self.size((wide, tall));
    let mut turned = Vec::with_capacity(pixels.len());
    for y in 0..to_tall {
      for x in 0..to_wide {
        let (mut from_x, mut from_y) = if self.swapped { (y, x) } else { (x, y) };
        if self.across {
          from_x = wide - 1 - from_x;
        }
        if self.down {
          from_y = tall - 1 - from_y;
        }
        let at = (from_y as usize * wide as usize + from_x as usize) * 4;
        turned.extend_from_slice(&pixels[at..at + 4]);
      }
    }
    turned
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// The pixels of `abc/def`, turned, as their rows.
  fn turned(turn: Turn) -> String {
    let pixels = b"abcdef".iter().flat_map(|p| [*p; 4]).collect();
    let all = turn.apply(pixels, (3, 2));
    let all: String = all.chunks(4).map(|p| char::from(p[0])).collect();
    let wide = turn.size((3, 2)).0 as usize;
    format!("{}/{}", &all[..wide], &all[wide..])
  }

  #[test]
  fn each_way_a_camera_is_held() {
    let all = [
      "abc/def", "cba/fed", "fed/cba", "def/abc", "ad/becf", "da/ebfc", "fc/ebda", "cf/bead",
    ];
    for (n, want) in (1..).zip(all) {
      assert_eq!(turned(Turn::of_exif(n)), want, "{n}");
    }
    assert_eq!(turned(Turn::of_exif(99)), all[0]);
  }

  #[test]
  fn quarters_add_up() {
    let none = Turn::default();
    assert_eq!(none.and_quarters(1), Turn::of_exif(6));
    assert_eq!(none.and_quarters(2), Turn::of_exif(3));
    assert_eq!(none.and_quarters(3), Turn::of_exif(8));
    for n in 1..=8 {
      let turn = Turn::of_exif(n);
      assert_eq!(turn.and_quarters(4), turn);
      assert_eq!(turn.and_quarters(1).and_quarters(3), turn);
    }
    // Mirrored, and then to the right.
    assert_eq!(turned(Turn::of_exif(2).and_quarters(1)), "fc/ebda");
  }
}
