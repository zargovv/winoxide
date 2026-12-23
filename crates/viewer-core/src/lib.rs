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
mod wire;

use std::path::Path;

pub use player::{News, Player};
pub use wire::{Facts, Kind, Sound, Tell};

const VIDEOS: [&str; 15] = [
  "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "mpg", "mpeg", "ts", "m2ts", "mts",
  "3gp", "3g2",
];

/// Whether a file is for the viewer, by its name.
#[must_use]
pub fn is_ours(path: &Path) -> bool {
  photos::is_photo(path) || is_video(path)
}

/// Whether it is read as a video. One that isn't is tried as a photo.
#[must_use]
pub fn is_video(path: &Path) -> bool {
  let end = path.extension().and_then(|e| e.to_str());
  end.is_some_and(|end| VIDEOS.iter().any(|e| e.eq_ignore_ascii_case(end)))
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
}
