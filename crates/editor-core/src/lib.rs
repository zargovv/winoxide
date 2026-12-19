//! The media editor without a window: the timeline and what is done to it,
//! how loud things are, and the process that reads and writes media with
//! Windows' codecs.

pub mod helper;
pub mod loudness;
pub mod media;
pub mod mix;
pub mod model;
pub mod plan;
pub mod sys;
pub mod wire;

pub use model::{Clip, Edge, Facts, History, Lane, Project, SECOND, Source, Track, Us};

/// What Windows' codecs read, by the end of a file's name: video, then sound.
const MEDIA: [&str; 26] = [
  "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "mpg", "mpeg", "ts", "m2ts", "mts",
  "3gp", "3g2", "mp3", "m4a", "aac", "wav", "wma", "flac", "ogg", "opus", "aiff", "aif", "amr",
];

/// Whether a file can go on the editor's timeline, by its name.
#[must_use]
pub fn is_media(path: &std::path::Path) -> bool {
  let end = path.extension().and_then(|e| e.to_str());
  end.is_some_and(|end| MEDIA.iter().any(|e| e.eq_ignore_ascii_case(end)))
}
