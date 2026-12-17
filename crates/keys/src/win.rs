//! Windows' names for shortcuts, and whether it would let us have one.

use gpui::Modifiers;
use lithe::Shortcut;
use windows::Win32::UI::Input::KeyboardAndMouse::{
  HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
  UnregisterHotKey,
};

/// A number for the trial that nothing else of ours has.
const TRIAL: i32 = 0x5452;

/// What `RegisterHotKey` takes for a shortcut.
#[must_use]
pub fn chord(shortcut: &Shortcut) -> Option<(HOT_KEY_MODIFIERS, u32)> {
  let chord = shortcut.chords.first()?;
  let Modifiers {
    control,
    alt,
    shift,
    platform,
    ..
  } = chord.mods;
  let held = [
    (control, MOD_CONTROL),
    (alt, MOD_ALT),
    (shift, MOD_SHIFT),
    (platform, MOD_WIN),
  ];
  let mut mods = MOD_NOREPEAT;
  for (_, m) in held.into_iter().filter(|(on, _)| *on) {
    mods |= m;
  }
  Some((mods, u32::from(crate::code(&chord.key)?)))
}

/// Whether nobody has a shortcut, Windows included. Returns at once.
#[must_use]
pub fn is_free(shortcut: &Shortcut) -> bool {
  let Some((mods, key)) = chord(shortcut) else {
    return true;
  };
  // SAFETY: asked for by this thread, and given back at once.
  unsafe {
    let free = RegisterHotKey(None, TRIAL, mods, key).is_ok();
    if free {
      let _ = UnregisterHotKey(None, TRIAL);
    }
    free
  }
}
