//! Photos as pixels: the right way up, in a screen's colors, at a size. For
//! processes that may fail: the codecs are Windows' and other people's, and
//! the files come from anywhere.

use std::path::Path;

// Only Windows has the codecs.
#[cfg(any(target_os = "windows", test))]
mod turn;
#[cfg(target_os = "windows")]
mod win;

#[cfg(target_os = "windows")]
pub use win::{Photo, Reader, largest};

/// What is read as a photo, by the end of a file's name.
pub const PHOTOS: [&str; 21] = [
  "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "webp", "tif", "tiff", "heic", "heif",
  "avif", "ico", "jxr", "jxl", "dng", "cr2", "nef", "arw",
];

/// Whether a file is a photo, by its name.
#[must_use]
pub fn is_photo(path: &Path) -> bool {
  let end = path.extension().and_then(|e| e.to_str());
  end.is_some_and(|end| PHOTOS.iter().any(|e| e.eq_ignore_ascii_case(end)))
}

/// The size of something in a room, whole and not larger than it is.
#[must_use]
pub fn fitted(full: (u32, u32), room: (u32, u32)) -> (u32, u32) {
  let share = |a: u32, b: u32| f64::from(a) / f64::from(b.max(1));
  let scale = share(room.0, full.0).min(share(room.1, full.1)).min(1.0);
  let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
  (side(full.0), side(full.1))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn it_fits_and_never_grows() {
    assert_eq!(fitted((4000, 3000), (800, 800)), (800, 600));
    assert_eq!(fitted((300, 200), (800, 800)), (300, 200));
    assert_eq!(fitted((10000, 2), (100, 100)), (100, 1));
    assert_eq!(fitted((10, 10), (0, 0)), (1, 1));
  }
}
