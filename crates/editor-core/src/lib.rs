//! The media editor without a window: the timeline and what is done to it,
//! how loud things are, and the process that reads and writes media with
//! Windows' codecs.

pub mod aside;
pub mod colors;
pub mod compose;
pub mod helper;
pub mod loudness;
pub mod media;
pub mod mix;
pub mod model;
pub mod place;
pub mod plan;
pub mod saved;
pub mod sys;
pub mod times;
pub mod turn;
pub mod wire;

pub use model::{
  Clip, Edge, Facts, History, Lane, Project, SECOND, Source, Style, Title, Track, Us,
};
pub use photos::{PHOTOS, is_photo};
pub use place::{Place, Rect, Side};

/// What Windows' codecs read, by the end of a file's name: video, then sound.
pub const MEDIA: [&str; 26] = [
  "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "mpg", "mpeg", "ts", "m2ts", "mts",
  "3gp", "3g2", "mp3", "m4a", "aac", "wav", "wma", "flac", "ogg", "opus", "aiff", "aif", "amr",
];

/// Whether a file is a project of the editor's, by its name.
#[must_use]
pub fn is_project(path: &std::path::Path) -> bool {
  path
    .extension()
    .is_some_and(|e| e.eq_ignore_ascii_case(saved::EXTENSION))
}

/// Whether a file can go on the editor's timeline, by its name.
#[must_use]
pub fn is_media(path: &std::path::Path) -> bool {
  let end = path.extension().and_then(|e| e.to_str());
  end.is_some_and(|end| MEDIA.iter().any(|e| e.eq_ignore_ascii_case(end)))
}
