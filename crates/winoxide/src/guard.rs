//! `winoxide --guard <process>`: a process that waits for the main one and
//! does nothing else. Once that has ended, it puts Windows' taskbar back if
//! that is still hidden, and after a crash it starts Winoxide again.
//!
//! All apps live in one process, so a crash of one ends them all; and a
//! crashed process can't tidy up after itself.

use std::time::Duration;

use crate::wish::{AGAIN, BARE, Wish};
use crate::{crash, sys};

pub const FLAG: &str = "--guard";
/// A run that ends sooner than this after a crash hasn't recovered from it.
const SHORT: Duration = Duration::from_secs(60);

/// Whether a process ended because something went wrong in it: Windows'
/// error codes, or a Rust panic. Being ended by the user is neither.
fn crashed(code: u32) -> bool {
  (0xC000_0000..0xD000_0000).contains(&code) && code != CONTROL_C || code == 101
}
const CONTROL_C: u32 = 0xC000_013A;

/// How to start it again, if at all. `was` is how the run was started, if
/// that was after a crash: first as it was, then without what runs in the
/// background (it starts by itself, so it would crash us again), then not.
fn next(code: u32, lived: Duration, was: Option<&str>) -> Option<&'static str> {
  if !crashed(code) {
    return None;
  }
  match was {
    Some(BARE) if lived < SHORT => None,
    Some(AGAIN) if lived < SHORT => Some(BARE),
    _ => Some(AGAIN),
  }
}

/// The guard's side.
pub fn serve(args: &[String]) {
  let Some(process) = args.get(1).and_then(|p| p.parse().ok()) else {
    return;
  };
  let began = std::time::Instant::now();
  let code = sys::wait_for(process);
  // However it ended: nobody is left without a taskbar.
  taskbar::put_back_by(process);
  let Some(code) = code else {
    return;
  };
  if crashed(code) {
    crash::ended(code, began.elapsed());
  }
  let was = args.get(2).map(String::as_str);
  if let Some(how) = next(code, began.elapsed(), was) {
    let _ = sys::start_ourselves(&[how]);
  }
}

/// Has this process watched.
pub fn post(wish: &Wish) {
  let ours = std::process::id().to_string();
  let mut args = vec![FLAG, &ours];
  match wish {
    Wish::Again => args.push(AGAIN),
    Wish::Bare => args.push(BARE),
    _ => {}
  }
  if let Err(e) = sys::start_ourselves(&args) {
    eprintln!("no guard: {e}");
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_a_crash_is_undone_and_not_forever() {
    let (short, long) = (Duration::from_secs(3), Duration::from_secs(600));
    let (violation, panic) = (0xC000_0005, 101);
    assert_eq!(next(violation, short, None), Some(AGAIN));
    assert_eq!(next(panic, short, None), Some(AGAIN));
    assert_eq!(next(violation, short, Some(AGAIN)), Some(BARE));
    assert_eq!(next(violation, short, Some(BARE)), None, "it won't recover");
    for was in [AGAIN, BARE] {
      let after_long = next(violation, long, Some(was));
      assert_eq!(after_long, Some(AGAIN), "it had recovered");
    }
    // Quit, or ended by the user: task managers, taskkill, PowerShell.
    for code in [0, 1, u32::MAX, CONTROL_C] {
      assert_eq!(next(code, long, None), None, "{code:#x}");
    }
  }
}
