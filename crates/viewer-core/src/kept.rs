//! A picture as the clipboard has it, and the name it is saved by.

use std::path::{Path, PathBuf};

/// A header of 124 bytes, and the rows from the lowest up: blue first, not
/// premultiplied. The pixels are premultiplied before.
pub fn bitmap(bgra: &[u8], (wide, tall): (u32, u32)) -> Vec<u8> {
  const HEADER: usize = 124;
  const SRGB: u32 = 0x7352_4742;
  const IMAGES: u32 = 4;
  let mut out = Vec::with_capacity(HEADER + bgra.len());
  let planes_and_bits = 1 | 32 << 16;
  let bit_fields = 3;
  let fields = [
    HEADER as u32,
    wide,
    tall,
    planes_and_bits,
    bit_fields,
    bgra.len() as u32,
    // 72 dots an inch.
    2835,
    2835,
    0,
    0,
    0x00FF_0000,
    0x0000_FF00,
    0x0000_00FF,
    0xFF00_0000,
    SRGB,
  ];
  for field in fields {
    out.extend_from_slice(&field.to_le_bytes());
  }
  out.resize(108, 0);
  out.extend_from_slice(&IMAGES.to_le_bytes());
  out.resize(HEADER, 0);
  for row in bgra.rchunks_exact(wide.max(1) as usize * 4) {
    for p in row.as_chunks::<4>().0 {
      out.extend_from_slice(&plain(*p));
    }
  }
  out
}

/// Whether nothing shines through it.
pub fn is_solid(bgra: &[u8]) -> bool {
  bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// A pixel that isn't premultiplied any more.
pub fn plain([b, g, r, a]: [u8; 4]) -> [u8; 4] {
  if a == 0 || a == 255 {
    return [b, g, r, a];
  }
  let whole = u16::from(a);
  let with = |c: u8| ((u16::from(c) * 255 + whole / 2) / whole).min(255) as u8;
  [with(b), with(g), with(r), a]
}

/// What a picture out of `file` is called, the `i`th time that is tried. It is
/// beside it, with its time if it is out of a video.
pub fn name(file: &Path, at: Option<f64>, i: u32) -> PathBuf {
  let name = file.file_stem().unwrap_or_default().to_string_lossy();
  let what = at.map_or_else(
    || "frame".into(),
    |at| {
      let ms = (at.max(0.0) * 1000.0) as u64;
      let (hours, minutes) = (ms / 3_600_000, ms / 60_000 % 60);
      let time = format!("{minutes:02}-{:02}.{:03}", ms / 1000 % 60, ms % 1000);
      if hours > 0 {
        format!("{hours}-{time}")
      } else {
        time
      }
    },
  );
  let again = if i > 0 {
    format!(" ({})", i + 1)
  } else {
    String::new()
  };
  file.with_file_name(format!("{name} {what}{again}.png"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_picture_stands_on_its_head() {
    // Two pixels high: a half red one over a blue one.
    let all = [0, 0, 128, 128, 255, 0, 0, 255];
    let out = bitmap(&all, (1, 2));
    assert_eq!(out.len(), 124 + 8);
    assert_eq!(out[..12], [124, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0]);
    assert_eq!(out[12..20], [1, 0, 32, 0, 3, 0, 0, 0]);
    assert_eq!(out[124..], [255, 0, 0, 255, 0, 0, 255, 128]);
    assert!(!is_solid(&all) && is_solid(&all[4..]));
  }

  #[test]
  fn it_is_named_for_its_time() {
    let file = Path::new("/v/My clip.v2.mp4");
    let named = |at, i| name(file, at, i);
    let is = |s: &str| PathBuf::from(format!("/v/My clip.v2 {s}.png"));
    assert_eq!(named(Some(83.4567), 0), is("01-23.456"));
    assert_eq!(named(Some(3723.0), 1), is("1-02-03.000 (2)"));
    assert_eq!(named(None, 0), is("frame"));
  }
}
