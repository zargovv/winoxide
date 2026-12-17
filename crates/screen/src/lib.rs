//! What tools that freeze the screen share: the monitors, a picture of each,
//! and windows laid over them that take the pointer until they leave.
//! Elsewhere than on Windows there is nothing to freeze.

use shutter_core::Rect;

#[cfg(not(target_os = "windows"))]
mod other;
#[cfg(target_os = "windows")]
mod win;

#[cfg(not(target_os = "windows"))]
pub use other::*;
#[cfg(target_os = "windows")]
pub use win::*;

/// One monitor, in capture space (physical pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
  /// Its index among the system's monitors (gpui's `DisplayId`).
  pub index: usize,
  pub rect: Rect,
  /// Without the taskbar.
  pub work: Rect,
  /// Physical pixels per logical pixel (1.5 at 150 %).
  pub scale: f32,
  pub primary: bool,
}

/// A line on stderr when `SHUTTER_TRACE` is set (development).
pub fn trace(what: impl FnOnce() -> String) {
  static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
  static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
  let start = START.get_or_init(std::time::Instant::now);
  if *ON.get_or_init(|| std::env::var("SHUTTER_TRACE").is_ok_and(|v| !v.is_empty())) {
    eprintln!("screen {:>6} ms: {}", start.elapsed().as_millis(), what());
  }
}
