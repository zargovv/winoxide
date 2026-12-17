//! The operating system: monitors, the frozen screen, windows and their
//! parts, the Print Screen hook, the clipboard, folders. Winoxide has the tray
//! icon and says what is to be said ([`at_home`]).
//! Windows is the real one; elsewhere a stub keeps the app runnable for
//! development (a synthetic screen, no hook).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use image::RgbaImage;
use plugin::{At, Home};
use shutter_core::{Pt, Rect};

pub mod card;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(not(target_os = "windows"))]
mod stub;
#[cfg(not(target_os = "windows"))]
pub use stub::*;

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

/// The cursor as it was at the moment of the capture.
#[derive(Clone, Debug)]
pub struct CursorShot {
  pub image: RgbaImage,
  /// The hot spot within the image.
  pub hot: Pt,
  /// Where the hot spot was, in capture space.
  pub at: Pt,
}

/// What a shortcut from anywhere does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
  /// Open the overlay (Print Screen by default).
  Frame,
  /// Take the screen under the pointer at once (Ctrl + Print Screen).
  Screen,
  /// Take the last frame again at once (Shift + Print Screen).
  Again,
}

/// Something the system tells the app (from its own threads).
#[derive(Clone, Debug)]
#[cfg_attr(
  not(windows),
  expect(dead_code, reason = "only the Windows backend sends these")
)]
pub enum Event {
  Hotkey(Hotkey),
  /// A key the window doesn't get (Print Screen), for a listening shortcut
  /// field.
  Key(gpui::Keystroke),
  /// The PC woke from sleep, or the monitors changed: what a capture needs
  /// may have gone cold.
  Woke,
}

/// Where events go, and who speaks for us, while Shutter runs. It can be
/// switched off and on again.
static SINK: Mutex<Option<async_channel::Sender<Event>>> = Mutex::new(None);
static HOME: Mutex<Option<Arc<dyn Home>>> = Mutex::new(None);

/// Has events sent from now on, or no longer.
pub fn set_sink(sink: Option<async_channel::Sender<Event>>) {
  *SINK.lock().unwrap_or_else(PoisonError::into_inner) = sink;
}

#[cfg_attr(
  not(windows),
  expect(dead_code, reason = "only the Windows backend sends events")
)]
fn emit(event: Event) {
  if let Some(sink) = &*SINK.lock().unwrap_or_else(PoisonError::into_inner) {
    let _ = sink.try_send(event);
  }
}

pub fn at_home(home: Arc<dyn Home>) {
  *HOME.lock().unwrap_or_else(PoisonError::into_inner) = Some(home);
}

fn home() -> Option<Arc<dyn Home>> {
  HOME.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Shows a file where it is, in Winoxide's Explorer.
pub fn reveal(path: &Path) {
  if let (Some(home), Some(at)) = (home(), At::file(path)) {
    home.show(at);
  }
}

/// Shows a folder, in Winoxide's Explorer.
pub fn show(folder: PathBuf) {
  if let Some(home) = home() {
    home.show(At::folder(folder));
  }
}

/// A quiet notification.
pub fn notify(title: &str, body: &str) {
  if let Some(home) = home() {
    home.say(title, body);
  }
}

/// Where Winoxide's icon is (capture space), to fly captures to.
#[must_use]
pub fn tray_rect() -> Option<Rect> {
  let r = home()?.icon()?;
  Some(Rect::new(
    r.origin.x,
    r.origin.y,
    r.size.width,
    r.size.height,
  ))
}

/// Where the settings are kept. None if there is no place for them.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
  settings::path("shutter.json")
}

/// The settings as they were left. At first, those of the Shutter that was a
/// program of its own; its file is only read.
#[must_use]
pub fn load_settings() -> shutter_core::settings::Settings {
  let ours = settings_path().filter(|p| p.exists());
  let file = ours.unwrap_or_else(|| config_dir().join("settings.json"));
  shutter_core::settings::Settings::load(&file)
}

/// A line on stderr when `SHUTTER_TRACE` is set (development).
pub fn trace(what: impl FnOnce() -> String) {
  static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
  static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
  let start = START.get_or_init(std::time::Instant::now);
  if *ON.get_or_init(|| std::env::var("SHUTTER_TRACE").is_ok_and(|v| !v.is_empty())) {
    eprintln!("shutter {:>6} ms: {}", start.elapsed().as_millis(), what());
  }
}

/// A scripted development run (`SHUTTER_DEMO`): no greeting, its own pictures
/// folder, and the clipboard is left alone.
#[must_use]
pub fn dev_run() -> bool {
  std::env::var("SHUTTER_DEMO").is_ok_and(|v| !v.is_empty())
}
