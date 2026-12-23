//! What was cut or copied, marked where it is shown, in every window, until
//! something else is put on the clipboard.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use async_channel::{Receiver, Sender};
use files_core::sys;

#[derive(Default)]
struct Kept {
  /// Which of them this is, of all that were.
  n: u64,
  paths: Vec<PathBuf>,
  cut: bool,
  /// The clipboard's turn once they were put there; none while on their way.
  turn: Option<u32>,
}

static KEPT: Mutex<(u64, Option<Kept>)> = Mutex::new((0, None));

/// They are on their way to the clipboard. The number tells them apart.
pub fn keep(paths: Vec<PathBuf>, cut: bool) -> u64 {
  let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  let n = all.0 + 1;
  let turn = None;
  *all = (
    n,
    Some(Kept {
      n,
      paths,
      cut,
      turn,
    }),
  );
  n
}

/// They are on the clipboard now: until it changes.
fn kept(n: u64) {
  let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  if let Some(k) = all.1.as_mut().filter(|k| k.n == n && k.turn.is_none()) {
    k.turn = Some(sys::clipboard_turn());
  }
}

/// They never got there.
pub fn lost() {
  let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  if all.1.as_ref().is_some_and(|k| k.turn.is_none()) {
    all.1 = None;
  }
}

/// Which of a folder's entries are kept, and whether they were cut.
pub fn within(folder: &Path) -> (HashSet<OsString>, bool) {
  let mut all = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
  let kept = &mut all.1;
  if kept
    .as_ref()
    .and_then(|k| k.turn)
    .is_some_and(|turn| turn != sys::clipboard_turn())
  {
    *kept = None;
  }
  let Some(k) = kept.as_ref() else {
    return (HashSet::new(), false);
  };
  let names = k.paths.iter().filter(|p| p.parent() == Some(folder));
  let names = names.filter_map(|p| p.file_name().map(Into::into));
  (names.collect(), k.cut)
}

/// The clipboard, for one job at a time in the order they were asked for: a
/// helper takes a moment to put files there, and what is pasted right after
/// must be those.
static LINE: OnceLock<(Sender<()>, Receiver<()>)> = OnceLock::new();

fn line() -> &'static (Sender<()>, Receiver<()>) {
  LINE.get_or_init(|| {
    let line = async_channel::bounded(1);
    let _ = line.0.try_send(());
    line
  })
}

/// The clipboard is ours until this is dropped.
pub struct Turn(Option<u64>);

impl Drop for Turn {
  fn drop(&mut self) {
    if let Some(n) = self.0 {
      kept(n);
    }
    let _ = line().0.try_send(());
  }
}

/// Waits until those before are done: to put there what is called `n`, or to
/// take from it.
pub async fn turn(n: Option<u64>) -> Turn {
  let _ = line().1.recv().await;
  Turn(n)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_pasted_waits_for_what_was_copied() {
    use std::future::Future as _;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let dir = Path::new("/copied");
    let n = keep(vec![dir.join("a")], false);
    let Poll::Ready(copying) = pin!(turn(Some(n))).poll(&mut cx) else {
      unreachable!("nobody is before it");
    };
    let mut pasting = pin!(turn(None));
    assert!(pasting.as_mut().poll(&mut cx).is_pending());
    assert_eq!(within(dir).0.len(), 1, "marked at once");
    drop(copying);
    assert!(pasting.as_mut().poll(&mut cx).is_ready());
    // Told of only now that it failed, what is there already stays.
    lost();
    assert_eq!(within(dir).0.len(), 1);
  }
}
