//! The shortcut that opens our Task Manager, as far as it can be said without
//! Windows: whose a press is. It is the key for when something hangs, so ours
//! must never be all there is: while ours owes an answer, the press is
//! Windows' again.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Ours has this long to show that it is alive. Longer than the shell takes
/// to find out ([`OWED`] is told then).
const PATIENCE: Duration = Duration::from_millis(2600);
/// A key that is held comes again at least this often. Later, it is a new
/// press, and the end of the last one was kept from us.
const REPEAT: Duration = Duration::from_millis(1500);

/// Since when ours owes an answer to a press.
pub struct Owed(Mutex<Option<Instant>>);

pub static OWED: Owed = Owed::new();

impl Owed {
  pub const fn new() -> Self {
    Self(Mutex::new(None))
  }

  fn since(&self) -> MutexGuard<'_, Option<Instant>> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Whether a press may be for ours. If so, it is owed an answer.
  #[cfg_attr(
    not(any(target_os = "windows", test)),
    expect(dead_code, reason = "used on Windows only")
  )]
  pub fn ask(&self, now: Instant) -> bool {
    let since = *self.since().get_or_insert(now);
    now.duration_since(since) < PATIENCE
  }

  /// Ours is alive.
  pub fn paid(&self) {
    *self.since() = None;
  }
}

/// What becomes of the key's coming down or up.
#[cfg_attr(
  not(any(target_os = "windows", test)),
  expect(dead_code, reason = "used on Windows only")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
  /// Windows gets it.
  Pass,
  /// Nobody gets it: it belongs to a press that was ours.
  Keep,
  /// Nobody gets it, and ours opens.
  Open,
}

/// The key that ends the shortcut: Escape.
#[cfg_attr(
  not(any(target_os = "windows", test)),
  expect(dead_code, reason = "used on Windows only")
)]
#[derive(Default)]
pub struct Press(Option<(Does, Instant)>);

#[cfg_attr(
  not(any(target_os = "windows", test)),
  expect(dead_code, reason = "used on Windows only")
)]
impl Press {
  pub fn up(&mut self) -> Does {
    self.0.take().map_or(Does::Pass, |(does, _)| does)
  }

  /// `whole`: the other keys of the shortcut are down, and no more. `ours`
  /// is only asked when it begins.
  pub fn down(&mut self, now: Instant, whole: bool, ours: impl FnOnce() -> bool) -> Does {
    if let Some((does, last)) = &mut self.0
      && now.duration_since(*last) < REPEAT
    {
      *last = now;
      return *does;
    }
    self.0 = None;
    if !whole {
      return Does::Pass;
    }
    let (does, rest) = if ours() {
      (Does::Open, Does::Keep)
    } else {
      (Does::Pass, Does::Pass)
    };
    self.0 = Some((rest, now));
    does
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
  }

  #[test]
  fn a_press_opens_once_and_windows_hears_nothing_of_it() {
    let (mut press, t) = (Press::default(), Instant::now());
    assert_eq!(press.down(t, true, || true), Does::Open);
    assert_eq!(press.down(t + ms(500), true, || true), Does::Keep);
    // Ctrl and Shift are let go first.
    assert_eq!(press.down(t + ms(530), false, || true), Does::Keep);
    assert_eq!(press.up(), Does::Keep);
    assert_eq!(press.up(), Does::Pass);
    assert_eq!(press.down(t + ms(600), true, || true), Does::Open);
  }

  #[test]
  fn escape_by_itself_is_never_ours() {
    let (mut press, t) = (Press::default(), Instant::now());
    let never = || unreachable!("it isn't the shortcut");
    assert_eq!(press.down(t, false, never), Does::Pass);
    assert_eq!(press.up(), Does::Pass);
    // Its end was kept from us: another window took the keyboard.
    assert_eq!(press.down(t, true, || true), Does::Open);
    assert_eq!(press.down(t + ms(1600), false, never), Does::Pass);
  }

  #[test]
  fn a_press_that_is_windows_stays_so_until_it_ends() {
    let (mut press, t) = (Press::default(), Instant::now());
    assert_eq!(press.down(t, true, || false), Does::Pass);
    assert_eq!(press.down(t + ms(30), true, || true), Does::Pass);
    assert_eq!(press.up(), Does::Pass);
  }

  #[test]
  fn ours_that_does_not_answer_gives_the_key_back() {
    let (owed, t) = (Owed::new(), Instant::now());
    assert!(owed.ask(t));
    assert!(owed.ask(t + ms(1000)), "it may still be opening");
    assert!(!owed.ask(t + ms(2700)), "counted from the first");
    assert!(!owed.ask(t + ms(9000)));
    owed.paid();
    assert!(owed.ask(t + ms(9100)));
    assert!(PATIENCE > plugin::PATIENCE + ms(400));
  }
}
