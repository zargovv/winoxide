//! Work for a few threads, of which the last that came goes first: a list
//! that is scrolled asks for much that is soon no longer seen.

use std::sync::{Arc, Condvar, Mutex, PoisonError};

struct Inner<T> {
  /// And whether there may be more.
  waiting: Mutex<(Vec<T>, bool)>,
  came: Condvar,
}

/// The end that gives. Once it is gone, the threads end.
pub struct Give<T>(Arc<Inner<T>>);

pub struct Take<T>(Arc<Inner<T>>);

#[must_use]
pub fn queue<T>() -> (Give<T>, Take<T>) {
  let inner = Arc::new(Inner {
    waiting: Mutex::new((Vec::new(), true)),
    came: Condvar::new(),
  });
  (Give(inner.clone()), Take(inner))
}

impl<T> Give<T> {
  pub fn push(&self, what: T) {
    let mut waiting = self
      .0
      .waiting
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
    waiting.0.push(what);
    self.0.came.notify_one();
  }
}

impl<T> Drop for Give<T> {
  fn drop(&mut self) {
    let mut waiting = self
      .0
      .waiting
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
    *waiting = (Vec::new(), false);
    self.0.came.notify_all();
  }
}

impl<T> Clone for Take<T> {
  fn clone(&self) -> Self {
    Self(self.0.clone())
  }
}

impl<T> Take<T> {
  /// Waits for the next. None: there won't be any.
  #[must_use]
  pub fn next(&self) -> Option<T> {
    let waiting = self
      .0
      .waiting
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
    let mut waiting = self
      .0
      .came
      .wait_while(waiting, |(all, more)| all.is_empty() && *more)
      .unwrap_or_else(PoisonError::into_inner);
    waiting.0.pop()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_last_goes_first_and_the_threads_end() {
    let (give, take) = queue();
    give.push(1);
    give.push(2);
    assert_eq!((take.next(), take.next()), (Some(2), Some(1)));
    let other = take.clone();
    let waits = std::thread::spawn(move || other.next());
    give.push(3);
    assert_eq!(waits.join().expect("the thread ends"), Some(3));
    drop(give);
    assert_eq!(take.next(), None);
  }
}
