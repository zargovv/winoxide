//! The window's side of the media process: tells it what to do and hears what
//! it has. Nothing here waits; a process that stops is started again with the
//! project as it was.

use std::io::{self, BufReader, BufWriter, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use crate::helper::FLAG;
use crate::wire::{Said, Tell};

/// So long it may take to put away what it was writing.
const FAREWELL: Duration = Duration::from_secs(6);

/// What the window hears: what the process said, or that it stopped.
#[derive(Debug)]
pub enum Heard {
  Said(Said),
  /// It stopped working, and what it was asked before is lost; the next
  /// message starts another.
  Stopped,
}

type Kept = Arc<Mutex<Option<Child>>>;

/// The way to the process. It ends once this is dropped.
pub struct Media {
  tell: mpsc::Sender<Tell>,
  child: Kept,
}

impl Media {
  #[must_use]
  pub fn new() -> (Self, Receiver<Heard>) {
    let (tell, told) = mpsc::channel();
    let (heard, hearing) = async_channel::unbounded();
    let child = Kept::default();
    let kept = child.clone();
    let _ = std::thread::Builder::new()
      .name("editor-tell".into())
      .spawn(move || pass_on(&told, &heard, &kept));
    (Self { tell, child }, hearing)
  }

  /// Returns at once.
  pub fn tell(&self, tell: Tell) {
    let _ = self.tell.send(tell);
  }

  /// Ends a process that doesn't answer. [`Heard::Stopped`] follows.
  pub fn give_up(&self) {
    end(&self.child);
  }
}

fn end(child: &Mutex<Option<Child>>) {
  if let Some(mut child) = child.lock().unwrap_or_else(PoisonError::into_inner).take() {
    let _ = child.kill();
    let _ = child.try_wait();
  }
}

/// The process as it is told things.
struct Running {
  input: BufWriter<ChildStdin>,
  /// It ended.
  over: Arc<AtomicBool>,
}

impl Running {
  fn tell<'a>(&mut self, mut all: impl Iterator<Item = &'a Tell>) -> io::Result<()> {
    if self.over.load(Ordering::SeqCst) {
      return Err(io::ErrorKind::BrokenPipe.into());
    }
    all.try_for_each(|t| t.send(&mut self.input))?;
    self.input.flush()
  }
}

fn pass_on(told: &mpsc::Receiver<Tell>, heard: &Sender<Heard>, child: &Kept) {
  let mut running: Option<Running> = None;
  // What a new process has to know first.
  let mut project: Option<Tell> = None;
  while let Ok(tell) = told.recv() {
    // What waits goes together.
    let all: Vec<Tell> = std::iter::once(tell).chain(told.try_iter()).collect();
    let mut sent = running.as_mut().map(|r| r.tell(all.iter()));
    if !matches!(sent, Some(Ok(()))) {
      end(child);
      running = start(heard, child).ok();
      sent = running.as_mut().map(|r| r.tell(project.iter().chain(&all)));
    }
    if !matches!(sent, Some(Ok(()))) {
      running = None;
      let _ = heard.try_send(Heard::Stopped);
    }
    let newest = all.into_iter().rfind(|t| matches!(t, Tell::Project(_)));
    project = newest.or(project);
  }
  // It ends by itself once nothing more can come.
  drop(running);
  let began = Instant::now();
  let ended = || {
    let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
    child
      .as_mut()
      .is_none_or(|c| !matches!(c.try_wait(), Ok(None)))
  };
  while !ended() && began.elapsed() < FAREWELL {
    std::thread::sleep(Duration::from_millis(50));
  }
  end(child);
}

fn start(heard: &Sender<Heard>, child: &Kept) -> io::Result<Running> {
  let mut command = Command::new(settings::ours::file()?);
  command
    .arg(FLAG)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped());
  files_core::sys::without_console(&mut command);
  let mut process = command.spawn()?;
  let (input, output) = (process.stdin.take(), process.stdout.take());
  let (Some(input), Some(output)) = (input, output) else {
    return Err(io::ErrorKind::BrokenPipe.into());
  };
  let heard = heard.clone();
  let over = Arc::new(AtomicBool::new(false));
  let ended = over.clone();
  std::thread::Builder::new()
    .name("editor-hear".into())
    .spawn(move || {
      let mut output = BufReader::new(output);
      while let Ok(said) = Said::receive(&mut output) {
        if heard.send_blocking(Heard::Said(said)).is_err() {
          return;
        }
      }
      ended.store(true, Ordering::SeqCst);
      let _ = heard.try_send(Heard::Stopped);
    })?;
  *child.lock().unwrap_or_else(PoisonError::into_inner) = Some(process);
  Ok(Running {
    input: BufWriter::new(input),
    over,
  })
}
