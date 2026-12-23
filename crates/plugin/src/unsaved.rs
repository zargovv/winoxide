//! Asking before Winoxide ends: a window with something that would be lost
//! has a place here, and is asked whether all may end. It asks the user in
//! turn, and answers when they have.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_channel::{Receiver, Sender};

/// A window that is alive hears a question at once. One that doesn't can't
/// ask the user either: it isn't waited for.
const AT_ONCE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
  Heard,
  Go,
  Stay,
  /// So much time went by.
  Late,
}

/// The question whether all may end. Dropped, the answer is no.
#[derive(Debug)]
pub struct Leave(Sender<Word>);

impl Leave {
  /// Nothing would be lost, or it may be.
  pub fn go(self) {
    let _ = self.0.try_send(Word::Go);
  }
}

impl Drop for Leave {
  fn drop(&mut self) {
    // After a `go`, nobody reads this.
    let _ = self.0.try_send(Word::Stay);
  }
}

struct Place {
  id: u64,
  asks: Sender<Leave>,
}

static PLACES: Mutex<Vec<Place>> = Mutex::new(Vec::new());

fn places() -> MutexGuard<'static, Vec<Place>> {
  PLACES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A window's place, for as long as it is kept.
pub struct Held(u64);

impl Drop for Held {
  fn drop(&mut self) {
    places().retain(|p| p.id != self.0);
  }
}

/// A place for a window, and where it is asked.
#[must_use]
pub fn hold() -> (Held, Receiver<Leave>) {
  static NEXT: AtomicU64 = AtomicU64::new(0);
  let id = NEXT.fetch_add(1, Ordering::Relaxed);
  let (asks, asked) = async_channel::unbounded();
  places().push(Place { id, asks });
  (Held(id), asked)
}

/// Hears the next question, and lets it be known that it was heard.
pub async fn next(asked: &Receiver<Leave>) -> Option<Leave> {
  let leave = asked.recv().await.ok()?;
  let _ = leave.0.try_send(Word::Heard);
  Some(leave)
}

/// Asks all windows, one after the other, whether all may end. False if one
/// said no. `later` calls what it is given after a time.
pub async fn may_end(later: impl Fn(Duration, Box<dyn FnOnce() + Send>)) -> bool {
  let all: Vec<Sender<Leave>> = places().iter().map(|p| p.asks.clone()).collect();
  for asks in all {
    let (says, said) = async_channel::unbounded();
    let late = says.clone();
    if asks.try_send(Leave(says)).is_err() {
      // It closed meanwhile.
      continue;
    }
    later(
      AT_ONCE,
      Box::new(move || {
        let _ = late.try_send(Word::Late);
      }),
    );
    let mut heard = false;
    loop {
      match said.recv().await {
        Ok(Word::Heard) => heard = true,
        Ok(Word::Late) if heard => {}
        Ok(Word::Stay) => return false,
        Ok(Word::Go | Word::Late) | Err(_) => break,
      }
    }
  }
  true
}

#[cfg(test)]
mod tests {
  use super::*;

  /// Time that is up at once.
  fn at_once(_: Duration, then: Box<dyn FnOnce() + Send>) {
    then();
  }

  fn after_a_while(_: Duration, then: Box<dyn FnOnce() + Send>) {
    std::thread::spawn(move || {
      std::thread::sleep(Duration::from_millis(50));
      then();
    });
  }

  #[test]
  fn all_windows_are_asked_before_the_end() {
    let end = |later: fn(Duration, Box<dyn FnOnce() + Send>)| gpui::block_on(may_end(later));
    assert!(end(at_once), "there is none");
    // One that says yes.
    let (first, asked) = hold();
    let yes = std::thread::spawn(move || {
      gpui::block_on(async {
        while let Some(leave) = next(&asked).await {
          // The user takes their time.
          std::thread::sleep(Duration::from_millis(100));
          leave.go();
        }
      });
    });
    assert!(end(after_a_while), "waited for the user");
    // One that puts the question away.
    let (second, asked) = hold();
    let no = std::thread::spawn(move || {
      gpui::block_on(async { while next(&asked).await.is_some() {} });
    });
    assert!(!end(after_a_while));
    drop(second);
    no.join().expect("its place is gone");
    // One that hangs isn't waited for.
    let (hung, _asked) = hold();
    assert!(end(after_a_while));
    drop((first, hung));
    yes.join().expect("its place is gone");
  }
}
