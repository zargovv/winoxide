//! What the Explorer remembers between starts.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use settings::Settings;

static SETTINGS: Settings = Settings::new("explorer.txt");
const HIDDEN: &str = "show-hidden";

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
