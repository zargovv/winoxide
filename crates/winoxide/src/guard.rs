//! `winoxide --guard <process>`: a process that waits for the main one and
//! does nothing else. If that crashes, it is started again.
//!
//! All apps live in one process, so a crash of one ends them all; and a
//! crashed process can't tidy up after itself.

use std::time::Duration;

use crate::sys;

pub const FLAG: &str = "--guard";
/// A run that ends sooner than this after a crash is not tried a third time.
const SHORT: Duration = Duration::from_secs(60);

/// Whether a process ended because something went wrong in it: Windows'
/// error codes, or a Rust panic. Being ended by the user is neither.
fn crashed(code: u32) -> bool {
  (0xC000_0000..0xD000_0000).contains(&code) && code != CONTROL_C || code == 101
}
const CONTROL_C: u32 = 0xC000_013A;

/// Whether to start it again. `again` says that this run was itself started
/// after a crash.
fn worth_it(code: u32, lived: Duration, again: bool) -> bool {
  crashed(code) && !(again && lived < SHORT)
}

/// The guard's side.
pub fn serve(args: &[String]) {
  let again = args.iter().any(|a| a == crate::wish::AGAIN);
  let Some(process) = args.get(1).and_then(|p| p.parse().ok()) else {
    return;
  };
  let began = std::time::Instant::now();
  let Some(code) = sys::wait_for(process) else {
    return;
  };
  if worth_it(code, began.elapsed(), again) {
    let _ = sys::start_ourselves(&[crate::wish::AGAIN]);
  }
}

/// Has this process watched.
pub fn post(again: bool) {
  let ours = std::process::id().to_string();
  let mut args = vec![FLAG, &ours];
  if again {
    args.push(crate::wish::AGAIN);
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
    assert!(worth_it(violation, short, false));
    assert!(worth_it(panic, short, false));
    assert!(worth_it(violation, long, true), "it had recovered");
    assert!(!worth_it(violation, short, true), "it won't recover");
    // Quit, or ended by the user: task managers, taskkill, PowerShell.
    for code in [0, 1, u32::MAX, CONTROL_C] {
      assert!(!worth_it(code, long, false), "{code:#x}");
    }
  }
}
