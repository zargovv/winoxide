//! What the Explorer remembers between starts.

use std::io;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use settings::Settings;

static SETTINGS: Settings = Settings::new("explorer.txt");
const HIDDEN: &str = "show-hidden";

const VIEWED: &str = "photos-and-videos-here";
/// Whether photos and videos open in our viewer. Asked when one is opened,
/// where nothing may wait for the disk.
static HERE: AtomicBool = AtomicBool::new(true);
/// It was read, or chosen since.
static KNOWN: Once = Once::new();

/// Whether photos and videos open in our viewer, as it was last chosen. They
/// do until that is turned off. Waits for the disk.
#[must_use]
pub fn viewed_here() -> bool {
  KNOWN.call_once(|| {
    let here = SETTINGS.get(VIEWED).is_none_or(|v| v != "off");
    HERE.store(here, Ordering::SeqCst);
  });
  is_viewed_here()
}

/// The same without waiting, as far as it is known.
#[must_use]
pub fn is_viewed_here() -> bool {
  HERE.load(Ordering::SeqCst)
}

/// # Errors
/// If it can't be written.
pub fn view_here(on: bool) -> io::Result<()> {
  KNOWN.call_once(|| {});
  HERE.store(on, Ordering::SeqCst);
  SETTINGS.turn(VIEWED, || HERE.load(Ordering::SeqCst))
}

/// Whether hidden files are shown, in every window.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// Whether hidden files are shown, as last chosen anywhere.
#[must_use]
pub fn hidden_shown() -> bool {
  SETTINGS.is_on(HIDDEN)
}

/// To be called in order; [`save_hidden`] then writes the last of them.
pub fn show_hidden(on: bool) {
  SHOWN.store(on, Ordering::SeqCst);
}

/// Remembers what [`show_hidden`] was last told.
///
/// # Errors
/// If it can't be written.
pub fn save_hidden() -> io::Result<()> {
  SETTINGS.turn(HIDDEN, || SHOWN.load(Ordering::SeqCst))
}
