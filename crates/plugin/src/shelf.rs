//! What is pinned in our Start, for parts of Winoxide that would add to it:
//! the Explorer pins a program there. Whoever has a Start keeps the shelf.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_channel::{Receiver, Sender};

/// Files that are to be pinned, or not any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
  pub paths: Vec<PathBuf>,
  pub on: bool,
}

#[derive(Default)]
struct Shelf {
  /// None: there is no Start of ours to pin to.
  holds: Option<HashSet<String>>,
  puts: Option<Sender<Put>>,
}

static SHELF: Mutex<Option<Shelf>> = Mutex::new(None);

fn shelf() -> MutexGuard<'static, Option<Shelf>> {
  SHELF.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Windows doesn't tell large letters from small ones in paths.
fn plain(path: &str) -> String {
  path.to_lowercase()
}

/// Keeps the shelf from now on, until the receiver is dropped.
#[must_use]
pub fn keep() -> Receiver<Put> {
  let (tx, rx) = async_channel::unbounded();
  *shelf() = Some(Shelf {
    holds: None,
    puts: Some(tx),
  });
  rx
}

/// What is there now, by path. None while nothing can be pinned.
pub fn tell<'a>(holds: Option<impl Iterator<Item = &'a str>>) {
  if let Some(shelf) = &mut *shelf() {
    shelf.holds = holds.map(|all| all.map(plain).collect());
  }
}

/// Whether a file is pinned in our Start. None: there is none to pin it to.
#[must_use]
pub fn holds(path: &Path) -> Option<bool> {
  let shelf = shelf();
  let shelf = shelf.as_ref()?;
  shelf.puts.as_ref().filter(|p| !p.is_closed())?;
  let holds = shelf.holds.as_ref()?;
  Some(holds.contains(&plain(&path.to_string_lossy())))
}

/// Returns at once.
pub fn put(put: Put) {
  if let Some(puts) = shelf().as_ref().and_then(|s| s.puts.as_ref()) {
    // Nobody keeps it any more.
    let _ = puts.try_send(put);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn files_are_pinned_only_where_there_is_a_start() {
    let tool = Path::new(r"C:\Tools\Tool.exe");
    assert_eq!(holds(tool), None);
    let puts = keep();
    assert_eq!(holds(tool), None, "nothing is told yet");
    tell(Some([r"c:\tools\tool.EXE"].into_iter()));
    assert_eq!(holds(tool), Some(true));
    assert_eq!(holds(Path::new(r"C:\Tools\Other.exe")), Some(false));
    let one = Put {
      paths: vec![tool.into()],
      on: false,
    };
    put(one.clone());
    assert_eq!(puts.try_recv(), Ok(one));
    tell(None::<std::iter::Empty<&str>>);
    assert_eq!(holds(tool), None);
    tell(Some(std::iter::empty()));
    drop(puts);
    assert_eq!(holds(tool), None);
  }
}
