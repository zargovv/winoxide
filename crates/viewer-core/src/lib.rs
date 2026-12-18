//! Photos and videos, without any window. They are read in a process of their
//! own: the codecs are Windows' and other people's, the files come from
//! anywhere, and one that crashes or hangs must not take the taskbar with it.
//! What it draws stays on the graphics card; the window is told where.

pub mod helper;
// Only Windows keeps pictures.
#[cfg(any(target_os = "windows", test))]
mod kept;
pub mod player;
mod sys;
// Only Windows reads photos.
#[cfg(any(target_os = "windows", test))]
mod turn;
mod wire;

use std::path::Path;

pub use player::{News, Player};
pub use wire::{Facts, Kind, Sound, Tell};

const PHOTOS: [&str; 21] = [
  "jpg", "jpeg", "jpe", "jfif", "png", "gif", "bmp", "dib", "webp", "tif", "tiff", "heic", "heif",
  "avif", "ico", "jxr", "jxl", "dng", "cr2", "nef", "arw",
];
const VIDEOS: [&str; 15] = [
  "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "mpg", "mpeg", "ts", "m2ts", "mts",
  "3gp", "3g2",
];

/// Whether a file is for the viewer, by its name.
#[must_use]
pub fn is_ours(path: &Path) -> bool {
  let Some(end) = path.extension().and_then(|e| e.to_str()) else {
    return false;
  };
  let mut all = PHOTOS.iter().chain(&VIDEOS);
  all.any(|e| e.eq_ignore_ascii_case(end))
}

/// Whether it is read as a video. One that isn't is tried as a photo.
#[must_use]
pub fn is_video(path: &Path) -> bool {
  let end = path.extension().and_then(|e| e.to_str());
  end.is_some_and(|end| VIDEOS.iter().any(|e| e.eq_ignore_ascii_case(end)))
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
  fn files_are_told_by_their_names() {
    for ours in ["a.JPG", "b.mkv", "/c d/e.webp"] {
      assert!(is_ours(Path::new(ours)), "{ours}");
    }
    for other in ["a.txt", "jpg", "b.", "c.mp3", ".png"] {
      assert!(!is_ours(Path::new(other)), "{other}");
    }
  }

  #[test]
  fn it_fits_and_never_grows() {
    assert_eq!(fitted((4000, 3000), (800, 800)), (800, 600));
    assert_eq!(fitted((300, 200), (800, 800)), (300, 200));
    assert_eq!(fitted((10000, 2), (100, 100)), (100, 1));
    assert_eq!(fitted((10, 10), (0, 0)), (1, 1));
  }
}
