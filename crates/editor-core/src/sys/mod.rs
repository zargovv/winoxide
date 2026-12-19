//! What reads and writes media: Windows' codecs, or nothing elsewhere.

#[cfg(target_os = "windows")]
pub mod win;
