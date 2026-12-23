//! Records a part of a screen into a video file, with what the computer plays
//! and what the microphone hears.
//!
//! It is done by a process of its own (this same program, started with
//! [`helper::FLAG`]): drivers of graphics cards and of sound take part in it,
//! and one that crashes or hangs takes only that process with it. When the
//! program that asked for it goes, what was recorded so far is still put
//! into its file.

pub mod clock;
pub mod helper;
pub mod plan;
pub mod recording;
pub mod sound;
pub mod wire;

#[cfg(target_os = "windows")]
pub mod sys;

pub use recording::{Heard, Recording};
pub use wire::{Area, Ask, Said, Wish};
