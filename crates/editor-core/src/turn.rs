//! Pictures as they are seen, from pictures as files have them: phones record
//! lying on their side and say so, and codecs give a little more than there
//! is. All in NV12: brightness, then color at half size, both in one piece.

/// How a picture is to be turned to stand upright.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Turn {
  #[default]
  None,
  /// Clockwise by a quarter.
  Right,
  Half,
  /// Clockwise by three quarters.
  Left,
}

impl Turn {
  /// From what a file says, in degrees (`MF_MT_VIDEO_ROTATION`): how far it
  /// lies turned the other way.
  #[must_use]
  pub fn of(degrees: u32) -> Self {
    match degrees % 360 {
      90 => Self::Right,
      180 => Self::Half,
      270 => Self::Left,
      _ => Self::None,
    }
  }

  /// A size after the turn; and before it, from the one after.
  #[must_use]
  pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
    match self {
      Self::None | Self::Half => (w, h),
      Self::Right | Self::Left => (h, w),
    }
  }

  /// A picture turned. `size` is how large it is before.
  #[must_use]
  pub fn picture(self, picture: Vec<u8>, size: (u32, u32)) -> Vec<u8> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    if self == Self::None || picture.len() < w * h * 3 / 2 {
      return picture;
    }
    let (light, color) = picture.split_at(w * h);
    let mut out = Vec::with_capacity(picture.len());
    self.plane::<1>(light, (w, h), &mut out);
    self.plane::<2>(color, (w / 2, h / 2), &mut out);
    out
  }

  /// Points of `N` bytes, turned.
  fn plane<const N: usize>(self, from: &[u8], (w, h): (usize, usize), out: &mut Vec<u8>) {
    let points = from.as_chunks::<N>().0;
    match self {
      Self::None => out.extend_from_slice(points.as_flattened()),
      Self::Half => out.extend(points[..w * h].iter().rev().flatten()),
      // A row of the new one is a column of the old one.
      Self::Right => {
        for x in 0..w {
          let column = (0..h).rev().map(|y| points[y * w + x]);
          column.for_each(|p| out.extend_from_slice(&p));
        }
      }
      Self::Left => {
        for x in (0..w).rev() {
          let column = (0..h).map(|y| points[y * w + x]);
          column.for_each(|p| out.extend_from_slice(&p));
        }
      }
    }
  }
}

/// The picture within a larger one that starts at the same corner. What isn't
/// there is black.
#[must_use]
pub fn cut(mut raw: Vec<u8>, stored: (u32, u32), size: (u32, u32)) -> Vec<u8> {
  let (w, h) = (size.0 as usize, size.1 as usize);
  let (wide, high) = (stored.0 as usize, stored.1 as usize);
  if stored == size || wide < w || high < h || raw.len() < wide * high * 3 / 2 {
    raw.resize(w * h * 3 / 2, 128);
    return raw;
  }
  let (light, color) = raw.split_at(wide * high);
  let rows = light.chunks_exact(wide).take(h);
  let rows = rows.chain(color.chunks_exact(wide).take(h / 2));
  rows.flat_map(|row| &row[..w]).copied().collect()
}

/// The size of a picture whose points aren't square, as on DVDs, once they
/// are.
#[must_use]
pub fn square((w, h): (u32, u32), (across, down): (u32, u32)) -> (u32, u32) {
  if across == 0 || down == 0 || across == down {
    return (w, h);
  }
  let wide = u64::from(w) * u64::from(across) / u64::from(down);
  // Nonsense isn't believed.
  let near = u64::from(w) / 4..=u64::from(w) * 4;
  if near.contains(&wide) {
    (wide as u32, h)
  } else {
    (w, h)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// 4 by 2: light 1 to 8, colors (10, 11) and (20, 21).
  const LYING: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 20, 21];

  #[test]
  fn a_picture_is_turned_upright() {
    let turned = |t: Turn| t.picture(LYING.to_vec(), (4, 2));
    assert_eq!(turned(Turn::None), LYING);
    assert_eq!(
      turned(Turn::Right),
      [5, 1, 6, 2, 7, 3, 8, 4, 10, 11, 20, 21]
    );
    assert_eq!(turned(Turn::Half), [8, 7, 6, 5, 4, 3, 2, 1, 20, 21, 10, 11]);
    assert_eq!(turned(Turn::Left), [4, 8, 3, 7, 2, 6, 1, 5, 20, 21, 10, 11]);
    assert_eq!(Turn::of(270).size((1920, 1080)), (1080, 1920));
    assert_eq!(Turn::of(180).size((1920, 1080)), (1920, 1080));
    assert_eq!((Turn::of(90), Turn::of(45)), (Turn::Right, Turn::None));
  }

  #[test]
  fn what_the_codec_adds_is_cut_off() {
    // 2 by 2 within 4 by 4: 9 is what isn't the picture's.
    let stored = [
      [1, 2, 9, 9],
      [3, 4, 9, 9],
      [9, 9, 9, 9],
      [9, 9, 9, 9],
      [5, 6, 9, 9],
      [9, 9, 9, 9],
    ];
    let raw = stored.as_flattened().to_vec();
    assert_eq!(cut(raw, (4, 4), (2, 2)), [1, 2, 3, 4, 5, 6]);
    assert_eq!(cut(vec![1; 6], (2, 2), (2, 2)), [1; 6], "as it is");
    assert_eq!(cut(vec![1; 3], (4, 4), (2, 2)).len(), 6, "cut short");
  }

  #[test]
  fn points_that_arent_square_make_a_wider_or_narrower_picture() {
    assert_eq!(square((720, 576), (64, 45)), (1024, 576));
    assert_eq!(square((1920, 1080), (1, 1)), (1920, 1080));
    assert_eq!(square((1920, 1080), (0, 1)), (1920, 1080));
    assert_eq!(square((1920, 1080), (90_000, 1)), (1920, 1080));
  }
}
