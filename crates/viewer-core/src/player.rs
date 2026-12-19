//! The window's side: tells the process what to show, and hears what it has.
//! Nothing here waits; a process that doesn't answer is given up.

use std::io::{self, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};
use lithe::VideoFrame;

use crate::helper::FLAG;
use crate::sys::{self, Texture};
use crate::wire::{Facts, Said, Tell};

/// What there is to show, about the file with that number.
#[derive(Clone, Debug)]
pub enum News {
  Is(u32, Facts),
  /// A picture, and whether it is the photo as large as it is.
  Frame(u32, Arc<VideoFrame>, bool),
  Time {
    n: u32,
    at: f64,
    playing: bool,
  },
  Failed(u32, String),
  /// The picture is on the clipboard.
  Copied,
  /// It is in this file.
  Saved(PathBuf),
  /// It is neither, and why.
  Lost(String),
  /// A video's tracks of sound, when it has more than one.
  Voices(u32, Vec<String>),
}

/// The slot of a photo that is as large as the file has it.
pub(crate) const WHOLE: u8 = 9;

#[derive(Default)]
struct Helper {
  child: Mutex<Option<Child>>,
  /// How many pictures it still copies or saves.
  keeping: AtomicUsize,
}

type Process = Arc<Helper>;

/// The way to the process. There is none until something is to be shown.
pub struct Player {
  tell: mpsc::Sender<Tell>,
  process: Process,
}

impl Player {
  #[must_use]
  pub fn new() -> (Self, Receiver<News>) {
    let (tell, told) = mpsc::channel();
    let (news, heard) = async_channel::unbounded();
    let process = Process::default();
    let kept = process.clone();
    let failed = news.clone();
    let thread = std::thread::Builder::new()
      .name("viewer-tell".into())
      .spawn(move || pass_on(&told, &news, &kept));
    if let Err(e) = thread {
      let _ = failed.try_send(News::Failed(0, e.to_string()));
    }
    (Self { tell, process }, heard)
  }

  /// Returns at once.
  pub fn tell(&self, tell: Tell) {
    if matches!(tell, Tell::Copy(_) | Tell::Save(_)) {
      self.process.keeping.fetch_add(1, Ordering::SeqCst);
    }
    // Nobody is there only if there was no thread, which was said.
    let _ = self.tell.send(tell);
  }

  /// It doesn't answer: the next file to show gets another process.
  pub fn give_up(&self) {
    end(&self.process);
  }
}

impl Drop for Player {
  fn drop(&mut self) {
    leave(&self.process);
  }
}

/// The window is closed. A picture that is still copied or saved is waited for
/// by the process itself, which ends then: it hears that nobody is there.
fn leave(process: &Process) {
  if process.keeping.load(Ordering::SeqCst) == 0 {
    end(process);
  }
}

fn end(process: &Process) {
  let child = process
    .child
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .take();
  if let Some(mut child) = child {
    // It may have ended already. It isn't waited for: one stuck on a disk
    // that is gone ends only when that answers.
    let _ = child.kill();
    let _ = child.try_wait();
  }
}

/// Writes to the process, which may be slow to read, or gone.
fn pass_on(told: &mpsc::Receiver<Tell>, news: &Sender<News>, process: &Process) {
  // Each process with the file it was told of last.
  let mut input: Option<(std::process::ChildStdin, Arc<AtomicU32>)> = None;
  while let Ok(tell) = told.recv() {
    let n = if let Tell::Show { n, .. } = &tell {
      Some(*n)
    } else {
      None
    };
    if let Some((pipe, shown)) = &mut input
      && tell.send(pipe).is_ok()
    {
      if let Some(n) = n {
        shown.store(n, Ordering::SeqCst);
      }
      continue;
    }
    input = None;
    // The rest is about a file that went with the process.
    let Some(n) = n else { continue };
    end(process);
    let shown = Arc::new(AtomicU32::new(n));
    let started = start(news, &shown, process).and_then(|mut pipe| {
      tell.send(&mut pipe)?;
      Ok(pipe)
    });
    match started {
      Ok(pipe) => input = Some((pipe, shown)),
      Err(e) => {
        let _ = news.try_send(News::Failed(n, format!("It can't be opened: {e}")));
      }
    }
  }
  leave(process);
}

fn start(
  news: &Sender<News>,
  shown: &Arc<AtomicU32>,
  process: &Process,
) -> io::Result<std::process::ChildStdin> {
  let mut command = Command::new(std::env::current_exe()?);
  command
    .arg(FLAG)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped());
  files_core::sys::without_console(&mut command);
  let mut child = command.spawn()?;
  let (input, output) = (child.stdin.take(), child.stdout.take());
  let (Some(input), Some(output)) = (input, output) else {
    return Err(io::ErrorKind::BrokenPipe.into());
  };
  let from = sys::Source::of(&child)?;
  let (news, shown, helper) = (news.clone(), shown.clone(), process.clone());
  std::thread::Builder::new()
    .name("viewer-hear".into())
    .spawn(move || {
      hear(output, &from, &news, &helper.keeping);
      if helper.keeping.swap(0, Ordering::SeqCst) > 0 {
        let _ = news.try_send(News::Lost("What reads this file stopped working".into()));
      }
      // Given up, or crashed. Whoever waits for that file hears of it.
      let n = shown.load(Ordering::SeqCst);
      let why = "What reads this file stopped working".into();
      let _ = news.try_send(News::Failed(n, why));
    })?;
  *process.child.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);
  Ok(input)
}

fn hear(output: ChildStdout, from: &sys::Source, news: &Sender<News>, keeping: &AtomicUsize) {
  let mut output = BufReader::new(output);
  let mut slots: Vec<(u8, Texture)> = Vec::new();
  while let Ok(said) = Said::receive(&mut output) {
    let kept = matches!(said, Said::Copied(_) | Said::Saved(..) | Said::Lost(..));
    // Nobody else takes from it.
    if kept && keeping.load(Ordering::SeqCst) > 0 {
      keeping.fetch_sub(1, Ordering::SeqCst);
    }
    let news_of = match said {
      Said::Is(n, facts) => News::Is(n, facts),
      Said::Texture {
        slot, handle, size, ..
      } => {
        match from.take(handle, size) {
          Ok(texture) => {
            slots.retain(|(s, _)| *s != slot);
            slots.push((slot, texture));
          }
          Err(e) => eprintln!("viewer: a picture is lost: {e}"),
        }
        continue;
      }
      Said::Frame(n, slot) => {
        let Some(frame) = slots
          .iter()
          .find(|(s, _)| *s == slot)
          .and_then(|(_, t)| t.frame())
        else {
          continue;
        };
        News::Frame(n, Arc::new(frame), slot == WHOLE)
      }
      Said::Time { n, at, playing } => News::Time { n, at, playing },
      Said::Failed(n, why) => News::Failed(n, why),
      Said::Copied(_) => News::Copied,
      Said::Saved(_, path) => News::Saved(path),
      Said::Lost(_, why) => News::Lost(why),
      Said::Voices(n, names) => News::Voices(n, names),
    };
    if news.try_send(news_of).is_err() {
      return;
    }
  }
}
