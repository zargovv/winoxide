//! The window's side of the media process: tells it what to do and hears what
//! it has. Nothing here waits; a process that stops is started again with the
//! project as it was.

use std::io::{self, BufReader, BufWriter, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use async_channel::{Receiver, Sender};

use crate::helper::FLAG;
use crate::wire::{Said, Tell};

/// What the window hears: what the process said, or that it stopped.
#[derive(Debug)]
pub enum Heard {
  Said(Said),
  /// It stopped working; the next message starts another.
  Stopped,
}

/// The way to the process.
pub struct Media {
  tell: mpsc::Sender<Tell>,
  child: Arc<Mutex<Option<Child>>>,
}

impl Media {
  #[must_use]
  pub fn new() -> (Self, Receiver<Heard>) {
    let (tell, told) = mpsc::channel();
    let (heard, hearing) = async_channel::unbounded();
    let child = Arc::new(Mutex::new(None));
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
}

impl Drop for Media {
  fn drop(&mut self) {
    end(&self.child);
  }
}

fn end(child: &Mutex<Option<Child>>) {
  if let Some(mut child) = child.lock().unwrap_or_else(PoisonError::into_inner).take() {
    let _ = child.kill();
    let _ = child.try_wait();
  }
}

fn pass_on(told: &mpsc::Receiver<Tell>, heard: &Sender<Heard>, child: &Mutex<Option<Child>>) {
  let mut input: Option<BufWriter<std::process::ChildStdin>> = None;
  while let Ok(tell) = told.recv() {
    // What waits goes together.
    let all: Vec<Tell> = std::iter::once(tell).chain(told.try_iter()).collect();
    if input.is_none() {
      end(child);
      if let Ok(pipe) = start(heard, child) {
        input = Some(BufWriter::new(pipe));
      } else {
        let _ = heard.try_send(Heard::Stopped);
        continue;
      }
    }
    let Some(pipe) = &mut input else { continue };
    let sent = all
      .iter()
      .try_for_each(|t| t.send(pipe))
      .and_then(|()| pipe.flush());
    if sent.is_err() {
      input = None;
    }
  }
  end(child);
}

fn start(
  heard: &Sender<Heard>,
  child: &Mutex<Option<Child>>,
) -> io::Result<std::process::ChildStdin> {
  let mut command = Command::new(std::env::current_exe()?);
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
  std::thread::Builder::new()
    .name("editor-hear".into())
    .spawn(move || {
      let mut output = BufReader::new(output);
      while let Ok(said) = Said::receive(&mut output) {
        if heard.send_blocking(Heard::Said(said)).is_err() {
          return;
        }
      }
      let _ = heard.try_send(Heard::Stopped);
    })?;
  *child.lock().unwrap_or_else(PoisonError::into_inner) = Some(process);
  Ok(input)
}
