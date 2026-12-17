//! What files look like: their own pictures, or else their icons. Windows has
//! those from whatever programs are installed, so it is asked in a process of
//! its own. One that crashes or hangs over a file takes nothing with it, and
//! that file does without.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_channel::{Receiver, Sender};

use crate::job::{get, put};
use crate::sys;

/// The argument that makes our program one that looks at files.
pub const FLAG: &str = "--look";
/// One large video doesn't hold up all the others.
const AT_ONCE: usize = 2;
/// Nothing that takes longer is worth waiting for.
const PATIENCE: Duration = Duration::from_secs(8);
/// With nothing to look at for so long, the process ends.
const IDLE: Duration = Duration::from_secs(20);
/// The largest side that is ever asked for.
const MOST: u32 = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
  pub wide: u32,
  pub tall: u32,
  pub bgra: Vec<u8>,
  /// The file's own picture, and not an icon.
  pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
  pub path: PathBuf,
  /// In pixels, and not more than that either way.
  pub side: u32,
}

pub type Seen = (Want, Option<Look>);

#[derive(Default)]
struct Wanted {
  waiting: Vec<Want>,
  under: Vec<Want>,
  /// How many threads ask.
  asking: usize,
  over: bool,
}

#[derive(Default)]
struct Shared {
  wanted: Mutex<Wanted>,
  came: Condvar,
}

impl Shared {
  fn wanted(&self) -> MutexGuard<'_, Wanted> {
    self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// The next one. None once nothing came for a while: the thread is to end.
  fn next(&self) -> Option<Want> {
    let wanted = self.wanted();
    let idle = |w: &mut Wanted| w.waiting.is_empty() && !w.over;
    let (mut wanted, _) = self
      .came
      .wait_timeout_while(wanted, IDLE, idle)
      .unwrap_or_else(PoisonError::into_inner);
    if wanted.over || wanted.waiting.is_empty() {
      // Told while nothing can be added, or nobody would be left to ask for it.
      wanted.asking -= 1;
      return None;
    }
    let next = wanted.waiting.remove(0);
    wanted.under.push(next.clone());
    Some(next)
  }
}

/// Has files looked at for as long as it is there.
pub struct Looks {
  shared: Arc<Shared>,
  found: Sender<Seen>,
}

impl Looks {
  #[must_use]
  pub fn new() -> (Self, Receiver<Seen>) {
    let (found, seen) = async_channel::unbounded();
    let new = Self {
      shared: Arc::default(),
      found,
    };
    (new, seen)
  }

  /// These are wanted now, the first of them first, and those before only if
  /// they are among them. Returns at once.
  pub fn want(&self, mut all: Vec<Want>) {
    let mut wanted = self.shared.wanted();
    all.retain(|w| !wanted.under.contains(w));
    let some = !all.is_empty();
    wanted.waiting = all;
    if !some {
      return;
    }
    self.shared.came.notify_all();
    while wanted.asking < AT_ONCE {
      let (shared, found) = (self.shared.clone(), self.found.clone());
      let thread = std::thread::Builder::new()
        .name("explorer-looks".into())
        .spawn(move || ask(&shared, &found));
      if let Err(e) = thread {
        eprintln!("explorer: no pictures: {e}");
        return;
      }
      wanted.asking += 1;
    }
  }
}

impl Drop for Looks {
  fn drop(&mut self) {
    self.shared.wanted().over = true;
    self.shared.came.notify_all();
  }
}

/// A process that looks, and what it says.
struct Eye {
  child: Child,
  input: ChildStdin,
  says: mpsc::Receiver<Option<Look>>,
}

impl Drop for Eye {
  fn drop(&mut self) {
    // It may have ended already. It isn't waited for: one stuck on a disk
    // that is gone ends only when that answers.
    let _ = self.child.kill();
    let _ = self.child.try_wait();
  }
}

impl Eye {
  fn open() -> io::Result<Self> {
    let mut command = Command::new(std::env::current_exe()?);
    command
      .arg(FLAG)
      .stdin(Stdio::piped())
      .stdout(Stdio::piped());
    sys::without_console(&mut command);
    let mut child = command.spawn()?;
    let (input, output) = (child.stdin.take(), child.stdout.take());
    let (tx, says) = mpsc::channel();
    let (Some(input), Some(mut output)) = (input, output) else {
      return Err(io::ErrorKind::BrokenPipe.into());
    };
    // It ends with the process.
    std::thread::spawn(move || {
      while let Ok(look) = read_look(&mut output) {
        if tx.send(look).is_err() {
          return;
        }
      }
    });
    Ok(Self { child, input, says })
  }

  /// Failed, it is of no more use.
  fn look(&mut self, want: &Want) -> io::Result<Option<Look>> {
    write_want(&mut self.input, want)?;
    let look = self.says.recv_timeout(PATIENCE);
    look.map_err(|_| io::ErrorKind::TimedOut.into())
  }
}

fn ask(shared: &Shared, found: &Sender<Seen>) {
  let mut eye = None;
  while let Some(want) = shared.next() {
    if eye.is_none() {
      eye = Eye::open()
        .inspect_err(|e| eprintln!("explorer: no pictures: {e}"))
        .ok();
    }
    let look = eye.as_mut().and_then(|e| e.look(&want).ok());
    if look.is_none() {
      eye = None;
    }
    shared.wanted().under.retain(|w| *w != want);
    if found.send_blocking((want, look.flatten())).is_err() {
      return;
    }
  }
}

fn write_want(out: &mut impl Write, want: &Want) -> io::Result<()> {
  let mut message = want.side.to_le_bytes().to_vec();
  put(&mut message, want.path.as_os_str().as_encoded_bytes())?;
  out.write_all(&message)?;
  out.flush()
}

fn number(from: &mut impl Read) -> io::Result<u32> {
  let mut bytes = [0; 4];
  from.read_exact(&mut bytes)?;
  Ok(u32::from_le_bytes(bytes))
}

fn read_want(from: &mut impl Read) -> io::Result<Want> {
  let side = number(from)?;
  Ok(Want {
    side,
    path: get(from)?.into(),
  })
}

/// Nothing is a picture without a side.
fn write_look(out: &mut impl Write, look: Option<&Look>) -> io::Result<()> {
  let (wide, tall, own) = look.map_or((0, 0, false), |l| (l.wide, l.tall, l.own));
  for n in [wide, tall, u32::from(own)] {
    out.write_all(&n.to_le_bytes())?;
  }
  if let Some(look) = look {
    out.write_all(&look.bgra)?;
  }
  out.flush()
}

fn read_look(from: &mut impl Read) -> io::Result<Option<Look>> {
  let [wide, tall, own] = [number(from)?, number(from)?, number(from)?];
  if wide == 0 && tall == 0 {
    return Ok(None);
  }
  if !(1..=MOST).contains(&wide) || !(1..=MOST).contains(&tall) {
    return Err(io::ErrorKind::InvalidData.into());
  }
  let mut bgra = vec![0; (wide * tall * 4) as usize];
  from.read_exact(&mut bgra)?;
  Ok(Some(Look {
    wide,
    tall,
    bgra,
    own: own == 1,
  }))
}

/// The side of the process: looks at one file after the other, until nobody
/// asks any more.
pub fn serve() {
  sys::prepare_helper();
  let mut input = io::stdin().lock();
  let mut out = io::BufWriter::new(io::stdout().lock());
  while let Ok(want) = read_want(&mut input) {
    let look = sys::look(&want.path, want.side.clamp(1, MOST));
    if write_look(&mut out, look.as_ref()).is_err() {
      return;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn looks_survive_the_pipe() {
    let want = Want {
      path: "/a b/ü".into(),
      side: 96,
    };
    let mut pipe = Vec::new();
    write_want(&mut pipe, &want).expect("writes to memory");
    assert_eq!(read_want(&mut pipe.as_slice()).expect("is whole"), want);
    let look = Look {
      wide: 2,
      tall: 1,
      bgra: vec![1, 2, 3, 255, 4, 5, 6, 255],
      own: true,
    };
    let mut pipe = Vec::new();
    write_look(&mut pipe, Some(&look)).expect("writes to memory");
    write_look(&mut pipe, None).expect("writes to memory");
    let mut from = pipe.as_slice();
    assert_eq!(read_look(&mut from).expect("is whole"), Some(look));
    assert_eq!(read_look(&mut from).expect("is whole"), None);
    assert!(read_look(&mut from).is_err(), "nothing is left");
    let huge = [u32::MAX.to_le_bytes(); 3].concat();
    assert!(read_look(&mut huge.as_slice()).is_err());
  }

  #[test]
  fn only_what_is_wanted_now_is_looked_at() {
    let shared = Shared::default();
    let want = |path: &str| Want {
      path: path.into(),
      side: 8,
    };
    shared.wanted().waiting = vec![want("a"), want("b")];
    assert_eq!(shared.next(), Some(want("a")));
    assert_eq!(shared.wanted().under, [want("a")]);
    shared.wanted().waiting = vec![want("c")];
    assert_eq!(shared.next(), Some(want("c")));
    shared.wanted().over = true;
    shared.wanted().asking = 1;
    assert_eq!(shared.next(), None);
    assert_eq!(shared.wanted().asking, 0);
  }
}
