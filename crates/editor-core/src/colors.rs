//! Pictures in one color standard. Files come in BT.601 or BT.709, in
//! video's range or the whole one; the Editor draws and encodes BT.709 in
//! video's range, so a picture in any other is converted as it is read.

/// How a picture's numbers mean colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
  /// BT.601 (standard definition) rather than BT.709.
  pub bt601: bool,
  /// The whole range, 0 to 255, rather than video's 16 to 235.
  pub full: bool,
}

impl Colors {
  /// What the Editor draws and writes.
  pub const VIDEO: Self = Self {
    bt601: false,
    full: false,
  };

  /// From what Windows says of a stream (`MF_MT_YUV_MATRIX`,
  /// `MF_MT_VIDEO_NOMINAL_RANGE`). A file that doesn't say is taken as
  /// players take it: BT.601 below 720 lines, video's range.
  #[must_use]
  pub fn from_windows(matrix: Option<u32>, range: Option<u32>, height: u32) -> Self {
    Self {
      bt601: match matrix {
        Some(2) => true,
        Some(_) => false,
        None => height < 720,
      },
      full: range == Some(1),
    }
  }
}

/// What a stream says of its colors, in Windows' numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Said {
  pub matrix: Option<u32>,
  pub range: Option<u32>,
  pub primaries: Option<u32>,
  pub transfer: Option<u32>,
}

impl Said {
  /// With what it leaves out as players take it: of the standard its matrix
  /// is of, or else of the one its lines suggest.
  #[must_use]
  pub fn whole(self, lines: u32) -> Self {
    // 1 and 2 are BT.709 and BT.601.
    let matrix = self.matrix.filter(|m| *m != 0);
    let matrix = matrix.unwrap_or(if lines < 720 { 2 } else { 1 });
    // BT.709's and SMPTE 170M's.
    let primaries = match matrix {
      1 => Some(2),
      2 => Some(5),
      _ => None,
    };
    let known = primaries.is_some();
    Self {
      matrix: Some(matrix),
      range: self.range.filter(|r| *r != 0).or(Some(2)),
      primaries: self.primaries.filter(|p| *p != 0).or(primaries),
      transfer: self.transfer.filter(|t| *t != 0).or(known.then_some(5)),
    }
  }
}

/// `Kr` and `Kb` of a standard.
fn weights(bt601: bool) -> (f32, f32) {
  if bt601 {
    (0.299, 0.114)
  } else {
    (0.2126, 0.0722)
  }
}

/// Luma and color (luma 0 to 1, the two colors -½ to ½) to red, green and blue.
fn to_rgb(ycc: [f32; 3], bt601: bool) -> [f32; 3] {
  let (kr, kb) = weights(bt601);
  let [y, cb, cr] = ycc;
  let r = y + 2.0 * (1.0 - kr) * cr;
  let b = y + 2.0 * (1.0 - kb) * cb;
  let g = (y - kr * r - kb * b) / (1.0 - kr - kb);
  [r, g, b]
}

/// Red, green and blue to luma and color.
fn to_ycc(rgb: [f32; 3], bt601: bool) -> [f32; 3] {
  let (kr, kb) = weights(bt601);
  let [r, g, b] = rgb;
  let y = kr * r + (1.0 - kr - kb) * g + kb * b;
  [
    y,
    (b - y) / (2.0 * (1.0 - kb)),
    (r - y) / (2.0 * (1.0 - kr)),
  ]
}

/// The luma of a point of red, green and blue, as [`Colors::VIDEO`] has it. Of
/// one that is only partly there (`a` of 255, the colors multiplied by it),
/// as much.
#[must_use]
pub fn luma(rgb: [u8; 3], a: u8) -> u8 {
  let [y, ..] = to_ycc(rgb.map(f32::from), false);
  ((16.0 * f32::from(a) + 219.0 * y) / 255.0).round() as u8
}

/// The two colors of such a point.
#[must_use]
pub fn chroma(rgb: [u8; 3], a: u8) -> [u8; 2] {
  let [_, cb, cr] = to_ycc(rgb.map(|v| f32::from(v) / 255.0), false);
  let none = 128.0 * f32::from(a) / 255.0;
  [cb, cr].map(|c| (none + 224.0 * c).round().clamp(0.0, 255.0) as u8)
}

/// The matrix taking luma and color of one standard to BT.709's: columns
/// are where each of luma, blue and red color goes.
fn conversion(bt601: bool) -> [[f32; 3]; 3] {
  let column = |i: usize| {
    let mut unit = [0.0; 3];
    unit[i] = 1.0;
    to_ycc(to_rgb(unit, bt601), false)
  };
  [column(0), column(1), column(2)]
}

/// Converts an NV12 picture from `from` to [`Colors::VIDEO`], in place.
/// Luma takes the color of the 2×2 block it is in.
pub fn to_video(nv12: &mut [u8], size: (u32, u32), from: Colors) {
  if from == Colors::VIDEO {
    return;
  }
  let (w, h) = (size.0 as usize, size.1 as usize);
  let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
  if w == 0 || nv12.len() < w * h + cw * ch * 2 {
    return;
  }
  let (luma_off, luma_scale, chroma_scale) = if from.full {
    (0.0, 255.0, 255.0)
  } else {
    (16.0, 219.0, 224.0)
  };
  let m = conversion(from.bt601);
  let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
  let (luma, chroma) = nv12.split_at_mut(w * h);
  for (block, uv) in chroma
    .as_chunks_mut::<2>()
    .0
    .iter_mut()
    .take(cw * ch)
    .enumerate()
  {
    let cb = (f32::from(uv[0]) - 128.0) / chroma_scale;
    let cr = (f32::from(uv[1]) - 128.0) / chroma_scale;
    // What the color adds to luma, the same for the block.
    let lift = m[1][0] * cb + m[2][0] * cr;
    let (bx, by) = (block % cw * 2, block / cw * 2);
    for row in by..(by + 2).min(h) {
      for value in &mut luma[(row * w + bx)..(row * w + (bx + 2).min(w))] {
        let y = (f32::from(*value) - luma_off) / luma_scale;
        *value = byte(16.0 + 219.0 * (m[0][0] * y + lift));
      }
    }
    // Y' adds nothing to color: the columns of Cb and Cr only.
    uv[0] = byte(128.0 + 224.0 * (m[1][1] * cb + m[2][1] * cr));
    uv[1] = byte(128.0 + 224.0 * (m[1][2] * cb + m[2][2] * cr));
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// One 2×2 picture of a color in a standard.
  fn picture(rgb: [f32; 3], colors: Colors) -> Vec<u8> {
    let [y, cb, cr] = to_ycc(rgb, colors.bt601);
    let (off, ys, cs) = if colors.full {
      (0.0, 255.0, 255.0)
    } else {
      (16.0, 219.0, 224.0)
    };
    let luma = (off + ys * y).round() as u8;
    let chroma = |c: f32| (128.0 + cs * c).round() as u8;
    vec![luma, luma, luma, luma, chroma(cb), chroma(cr)]
  }

  #[test]
  fn what_a_file_leaves_out_is_of_one_standard() {
    let said = |m, r, p, t| Said {
      matrix: m,
      range: r,
      primaries: p,
      transfer: t,
    };
    let nothing = Said::default();
    let hd = said(Some(1), Some(2), Some(2), Some(5));
    assert_eq!(nothing.whole(1080), hd);
    let sd = said(Some(2), Some(2), Some(5), Some(5));
    assert_eq!(nothing.whole(480), sd);
    let only = said(Some(1), Some(1), None, None).whole(480);
    assert_eq!(only, said(Some(1), Some(1), Some(2), Some(5)));
    let wide = said(Some(4), Some(2), Some(9), Some(15));
    assert_eq!(wide.whole(2160), wide, "as it is");
  }

  #[test]
  fn every_standard_becomes_video_bt709() {
    let colors = [
      [0.75, 0.75, 0.0],
      [0.0, 0.75, 0.75],
      [0.75, 0.0, 0.0],
      [0.88, 0.44, 0.25],
    ];
    for from in [
      Colors {
        bt601: true,
        full: false,
      },
      Colors {
        bt601: false,
        full: true,
      },
      Colors {
        bt601: true,
        full: true,
      },
    ] {
      for rgb in colors {
        let mut got = picture(rgb, from);
        to_video(&mut got, (2, 2), from);
        let want = picture(rgb, Colors::VIDEO);
        for (g, w) in got.iter().zip(&want) {
          assert!(
            g.abs_diff(*w) <= 1,
            "{from:?} {rgb:?}: {got:?} for {want:?}"
          );
        }
      }
    }
  }

  #[test]
  fn video_bt709_is_left_as_it_is() {
    let mut p = picture([0.2, 0.4, 0.6], Colors::VIDEO);
    let before = p.clone();
    to_video(&mut p, (2, 2), Colors::VIDEO);
    assert_eq!(p, before);
  }

  #[test]
  fn files_that_dont_say_are_taken_by_their_size() {
    assert!(Colors::from_windows(None, None, 480).bt601);
    assert!(!Colors::from_windows(None, None, 1080).bt601);
    assert_eq!(
      Colors::from_windows(Some(1), Some(1), 480),
      Colors {
        bt601: false,
        full: true
      }
    );
    assert_eq!(
      Colors::from_windows(Some(2), Some(2), 1080),
      Colors {
        bt601: true,
        full: false
      }
    );
  }
}
