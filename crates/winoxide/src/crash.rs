//! What went wrong, for whoever asks later: a short text file beside the
//! settings, `crashes.txt`. A panic is noted by the process it happens in,
//! and any other sudden end by the guard. Nothing is sent anywhere.

use std::fmt::Write as _;
use std::panic::PanicHookInfo;
use std::path::PathBuf;
use std::time::Duration;

use crate::sys;

const FILE: &str = "crashes.txt";
/// The oldest go when it gets longer.
const MOST: usize = 64 * 1024;

/// Which build this is: `0.1.0 (3f30f31)`.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("WINOXIDE_BUILD"));

/// Where it is, if anything has gone wrong yet. Waits for the disk.
pub fn file() -> Option<PathBuf> {
  settings::path(FILE).filter(|f| f.is_file())
}

/// Notes every panic from now on. `part` is what this process is for.
pub fn listen(part: &str) {
  let part = part.trim_start_matches('-').to_string();
  let before = std::panic::take_hook();
  std::panic::set_hook(Box::new(move |info| {
    note(&panicked(&part, info));
    before(info);
  }));
}

fn panicked(part: &str, info: &PanicHookInfo<'_>) -> String {
  let thread = std::thread::current();
  let mut text = format!("panic in {part}, thread {:?}", thread.name().unwrap_or("?"));
  if let Some(at) = info.location() {
    let _ = write!(text, ", at {at}");
  }
  let what = info.payload();
  let what = what
    .downcast_ref::<&str>()
    .copied()
    .or_else(|| what.downcast_ref::<String>().map(String::as_str));
  let _ = write!(text, "\n{}", what.unwrap_or("it doesn't say why"));
  text
}

/// Notes that the main process ended by itself, as the guard saw it.
pub fn ended(code: u32, lived: Duration) {
  note(&format!("ended after {}: {}", long(lived), named(code)));
}

/// Windows' own names for the usual ones.
fn named(code: u32) -> String {
  let name = match code {
    101 => return "a panic".into(),
    0xC000_0005 => "it used memory that isn't its own",
    0xC000_00FD => "a stack overflow",
    0xC000_0374 => "its memory was damaged",
    0xC000_0409 => "it stopped itself",
    0xC000_001D => "an instruction this processor doesn't know",
    0xC000_0135 | 0xC000_0139 => "a part of Windows wasn't found",
    _ => return format!("{code:#010X}"),
  };
  format!("{code:#010X}, {name}")
}

fn long(time: Duration) -> String {
  let minutes = time.as_secs() / 60;
  match (minutes / 60, minutes % 60) {
    (0, 0) => format!("{} s", time.as_secs()),
    (0, m) => format!("{m} min"),
    (h, m) => format!("{h} h {m} min"),
  }
}

fn note(what: &str) {
  let what = what.trim_end().replace('\n', "\n  ");
  let text = format!("{}  Winoxide {VERSION}\n  {what}\n", sys::now());
  // There is nobody left to tell.
  let _ = settings::add(FILE, &text, MOST);
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_end_is_told_in_words() {
    let code = |c| named(c);
    assert_eq!(code(101), "a panic");
    assert_eq!(code(0xC000_00FD), "0xC00000FD, a stack overflow");
    assert_eq!(code(0xC000_0008), "0xC0000008");
    let time = |s| long(Duration::from_secs(s));
    assert_eq!(
      [time(9), time(130), time(7_500)],
      ["9 s", "2 min", "2 h 5 min"]
    );
  }

  #[test]
  fn the_version_says_which_build() {
    assert!(VERSION.starts_with(env!("CARGO_PKG_VERSION")), "{VERSION}");
  }
}
