//! Not Windows: a synthetic screen and no system integration, so the app
//! runs (as ordinary windows) for development.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use image::RgbaImage;
use shutter_core::pixels::OwnedPlane;
use shutter_core::roll::Stamp;
use shutter_core::targets::Scene;
use shutter_core::{Pt, Rect};

use super::{CursorShot, Monitor};

#[must_use]
pub fn monitors() -> Vec<Monitor> {
  vec![super::card::monitor(None)]
}

/// Nothing to take off a synthetic screen.
pub struct Unseen;
#[must_use]
pub fn unseen() -> Unseen {
  Unseen
}

#[must_use]
pub fn capture(monitors: &[Monitor]) -> Vec<OwnedPlane> {
  super::card::capture(monitors)
}

#[must_use]
pub fn cursor_pos() -> Pt {
  Pt::new(500.0, 400.0)
}

#[must_use]
pub fn cursor() -> Option<CursorShot> {
  None
}

#[must_use]
pub fn scene(monitors: &[Monitor]) -> Scene {
  super::card::scene(monitors)
}

#[must_use]
pub fn find_elements(_: u64) -> Vec<Rect> {
  Vec::new()
}

pub fn set_shortcuts(_: &[(super::Hotkey, lithe::Shortcut)]) {}
pub fn set_recording(_: bool) {}
pub fn can_take(_: &lithe::Chord) -> bool {
  true
}
/// Nothing to listen to.
pub struct Ears;
impl Drop for Ears {
  fn drop(&mut self) {}
}
#[must_use]
pub fn listen() -> Ears {
  Ears
}
#[must_use]
pub fn runs_elsewhere() -> bool {
  false
}

#[must_use]
#[expect(
  clippy::unnecessary_wraps,
  reason = "the same signature as the Windows backend"
)]
pub fn window_id(_: &gpui::Window) -> Option<isize> {
  Some(0)
}
pub fn place_overlay(_: isize, _: Rect) {}
pub fn focus(window: &gpui::Window) {
  window.activate_window();
}
pub fn hide(_: &gpui::Window) {}
pub fn let_through(_: &[isize]) {}
/// The language of the user's locale (`LC_ALL`, `LC_MESSAGES`, `LANG`).
#[must_use]
pub fn system_language() -> crate::i18n::Lang {
  let name = ["LC_ALL", "LC_MESSAGES", "LANG"]
    .iter()
    .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
    .unwrap_or_default();
  crate::i18n::Lang::from_locale(&name)
}

/// # Errors
/// Never here: there is no clipboard integration on this platform.
#[expect(
  clippy::unnecessary_wraps,
  reason = "the same signature as the Windows backend"
)]
pub fn copy_image(_: &RgbaImage, _: &[u8]) -> Result<(), String> {
  Ok(())
}

#[must_use]
pub fn pictures_dir() -> PathBuf {
  std::env::var_os("HOME")
    .map_or_else(std::env::temp_dir, PathBuf::from)
    .join("Pictures/Shutter")
}

#[must_use]
pub fn config_dir() -> PathBuf {
  std::env::var_os("HOME")
    .map_or_else(std::env::temp_dir, PathBuf::from)
    .join(".config/shutter")
}

/// UTC (good enough for development names).
#[must_use]
pub fn now() -> Stamp {
  let secs = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_secs());
  let days = (secs / 86_400) as i64;
  let rem = secs % 86_400;
  // Civil from days (Howard Hinnant).
  let z = days + 719_468;
  let era = z.div_euclid(146_097);
  let doe = z - era * 146_097;
  let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let d = doy - (153 * mp + 2) / 5 + 1;
  let m = if mp < 10 { mp + 3 } else { mp - 9 };
  let y = yoe + era * 400 + i64::from(m <= 2);
  Stamp {
    year: y as u16,
    month: m as u8,
    day: d as u8,
    hour: (rem / 3600) as u8,
    minute: (rem / 60 % 60) as u8,
    second: (rem % 60) as u8,
  }
}

pub fn open(path: &Path) {
  let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

pub fn reveal(path: &Path) {
  if let Some(dir) = path.parent() {
    open(dir);
  }
}
