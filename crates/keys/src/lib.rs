//! Shortcuts that work from anywhere, as far as Winoxide's plugins share them:
//! what they are called, which ones can be had at what price, and who has
//! which, so that no two plugins want the same.

#[cfg(target_os = "windows")]
mod win;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use gpui::Keystroke;
use lithe::Shortcut;
#[cfg(target_os = "windows")]
pub use win::{Hearing, chord, is_free};

/// Not Windows: nobody has any.
#[cfg(not(target_os = "windows"))]
#[must_use]
pub fn is_free(_: &Shortcut) -> bool {
  true
}

/// What [`Hearing`] hears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
  Pressed,
  /// Another program has the shortcut: it won't be heard.
  Taken,
}

/// Not Windows: nothing is ever heard.
#[cfg(not(target_os = "windows"))]
pub struct Hearing;

#[cfg(not(target_os = "windows"))]
impl Hearing {
  /// # Errors
  /// Never here.
  pub fn start(
    _: &'static str,
    _: &Shortcut,
    _: impl Fn(Heard) + Send + 'static,
  ) -> std::io::Result<Self> {
    Ok(Self)
  }
}

/// Windows keeps these whatever.
const NEVER: [&str; 2] = ["ctrl-alt-delete", "super-l"];

/// Windows' own: taking one stops it working everywhere.
const WINDOWS: [&str; 6] = [
  "alt-tab",
  "alt-f4",
  "alt-escape",
  "ctrl-shift-escape",
  "super-d",
  "super-tab",
];

/// `Ctrl+Shift+S`, a sequence's chords separated by spaces.
#[must_use]
pub fn text(shortcut: &Shortcut) -> String {
  let chords = shortcut.chords.iter().map(|c| {
    let caps = c.caps();
    let caps: Vec<&str> = caps.iter().map(AsRef::as_ref).collect();
    caps.join("+")
  });
  chords.collect::<Vec<_>>().join(" ")
}

/// Windows' number for gpui's name of a key (its place on a US keyboard).
#[must_use]
pub fn code(name: &str) -> Option<u16> {
  let mut chars = name.chars();
  if let (Some(c), None) = (chars.next(), chars.next()) {
    return match c {
      'a'..='z' => Some(c.to_ascii_uppercase() as u16),
      '0'..='9' => Some(c as u16),
      '`' => Some(0xC0),
      '-' => Some(0xBD),
      '=' => Some(0xBB),
      '[' => Some(0xDB),
      ']' => Some(0xDD),
      '\\' => Some(0xDC),
      ';' => Some(0xBA),
      '\'' => Some(0xDE),
      ',' => Some(0xBC),
      '.' => Some(0xBE),
      '/' => Some(0xBF),
      _ => None,
    };
  }
  if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
    && (1..=24).contains(&n)
  {
    return Some(0x6F + n);
  }
  Some(match name {
    "space" => 0x20,
    "enter" => 0x0D,
    "tab" => 0x09,
    "escape" => 0x1B,
    "backspace" => 0x08,
    "delete" => 0x2E,
    "insert" => 0x2D,
    "home" => 0x24,
    "end" => 0x23,
    "pageup" => 0x21,
    "pagedown" => 0x22,
    "left" => 0x25,
    "up" => 0x26,
    "right" => 0x27,
    "down" => 0x28,
    "printscreen" => 0x2C,
    "pause" => 0x13,
    "scrolllock" => 0x91,
    "menu" => 0x5D,
    _ => return None,
  })
}

/// Keys that type nothing and do nothing on their own: a shortcut alone
/// without a cost.
fn types_nothing(key: &str) -> bool {
  let function = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
  matches!(key, "printscreen" | "pause" | "scrolllock" | "insert")
    || function.is_some_and(|n| (1..=24).contains(&n))
}

/// What is to be said about a shortcut somebody wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Judged {
  Fine,
  /// A key that can't be taken from anywhere.
  Unknown,
  /// Windows never lets go of it.
  Never,
  /// Another plugin has it, for this.
  Taken(String),
  /// It works, and Windows' own use of it doesn't any more.
  Windows,
  /// It works, and every other program loses the key.
  Alone,
}

/// Judges a shortcut the plugin `who` is to have. Its own others are its own
/// matter.
#[must_use]
pub fn judge(who: &str, shortcut: &Shortcut) -> Judged {
  let Some(chord) = shortcut.chords.first() else {
    return Judged::Fine;
  };
  let name = shortcut.to_string();
  if code(&chord.key).is_none() {
    return Judged::Unknown;
  }
  if NEVER.contains(&name.as_str()) {
    return Judged::Never;
  }
  let claims = claims();
  let others = claims.iter().filter(|c| c.who != who);
  if let Some(claim) = others.into_iter().find(|c| c.shortcut == *shortcut) {
    return Judged::Taken(claim.what.clone());
  }
  if WINDOWS.contains(&name.as_str()) {
    return Judged::Windows;
  }
  let held = chord.mods.control || chord.mods.alt || chord.mods.platform;
  if held || types_nothing(&chord.key) {
    Judged::Fine
  } else {
    Judged::Alone
  }
}

struct Claim {
  who: &'static str,
  shortcut: Shortcut,
  what: String,
}

static CLAIMS: Mutex<Vec<Claim>> = Mutex::new(Vec::new());

fn claims() -> MutexGuard<'static, Vec<Claim>> {
  CLAIMS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Says which shortcuts a plugin has from now on, and for what.
pub fn claim(who: &'static str, all: impl IntoIterator<Item = (Shortcut, String)>) {
  let mut claims = claims();
  claims.retain(|c| c.who != who);
  let all = all.into_iter().filter(|(s, _)| !s.is_empty());
  claims.extend(all.map(|(shortcut, what)| Claim {
    who,
    shortcut,
    what,
  }));
}

/// A field listens for a new shortcut.
static LISTENING: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<Vec<fn()>> = Mutex::new(Vec::new());

/// A field started or stopped listening: meanwhile, all keys are for it.
pub fn listen(on: bool) {
  LISTENING.store(on, Ordering::SeqCst);
  let told = TOLD.lock().unwrap_or_else(PoisonError::into_inner).clone();
  for tell in told {
    tell();
  }
}

type Ear = Box<dyn Fn(&Keystroke) + Send>;
static EAR: Mutex<Option<Ear>> = Mutex::new(None);

/// Who hears the keys Windows gives no window, such as Print Screen, while a
/// field listens. Called on another thread; it may not wait.
pub fn hear(ear: Option<Ear>) {
  *EAR.lock().unwrap_or_else(PoisonError::into_inner) = ear;
}

/// A plugin that hears the whole keyboard passes one of them on.
pub fn feed(key: &Keystroke) {
  if let Some(ear) = &*EAR.lock().unwrap_or_else(PoisonError::into_inner) {
    ear(key);
  }
}

#[must_use]
pub fn is_listening() -> bool {
  LISTENING.load(Ordering::SeqCst)
}

/// Calls `tell` whenever [`is_listening`] changed, on the field's thread: it
/// may not wait.
pub fn on_listening(tell: fn()) {
  let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
  if !told.iter().any(|t| std::ptr::fn_addr_eq(*t, tell)) {
    told.push(tell);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_shortcut_has_its_price() {
    let says = |s: &str| judge("one", &Shortcut::parse(s));
    assert_eq!(says("ctrl-alt-home"), Judged::Fine);
    assert_eq!(says("printscreen"), Judged::Fine);
    assert_eq!(says("f7"), Judged::Fine);
    assert_eq!(says("home"), Judged::Alone);
    assert_eq!(says("shift-a"), Judged::Alone);
    assert_eq!(says("alt-tab"), Judged::Windows);
    assert_eq!(says("ctrl-alt-delete"), Judged::Never);
    assert_eq!(says("ctrl-volumeup"), Judged::Unknown);
    assert_eq!(says(""), Judged::Fine, "none is always to be had");
  }

  #[test]
  fn no_two_plugins_have_the_same() {
    let keys = Shortcut::parse("ctrl-alt-f9");
    claim("other", [(keys.clone(), "Something".to_string())]);
    assert_eq!(judge("one", &keys), Judged::Taken("Something".into()));
    assert_eq!(judge("other", &keys), Judged::Fine, "it has it");
    claim("other", []);
    assert_eq!(judge("one", &keys), Judged::Fine);
  }

  #[test]
  fn it_reads_as_on_the_keys() {
    assert_eq!(text(&Shortcut::parse("ctrl-alt-home")), "Ctrl+Alt+Home");
    assert_eq!(code("home"), Some(0x24));
    assert_eq!(code("f24"), Some(0x87));
    assert_eq!(code("f25"), None);
  }
}
