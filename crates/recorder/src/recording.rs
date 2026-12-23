//! A recording, for the program that asked for it. Nothing here waits.

use std::io::{self, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use crate::helper::FLAG;
use crate::wire::{self, Ask, Said, Wish};

/// So long it may take to put the file together once it is told to stop, or
/// once the program goes.
const FAREWELL: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
  Said(Said),
  /// The process is gone, and nothing more comes. After [`Said::Done`] or
  /// [`Said::Failed`] that is as it should be.
  Gone,
}

/// Records for as long as this is kept; dropped, it stops as if asked to.
pub struct Recording(mpsc::Sender<Ask>);

impl Recording {
  #[must_use]
  pub fn start(wish: Wish) -> (Self, Receiver<Heard>) {
    let (ask, asked) = mpsc::channel();
    let (heard, hearing) = async_channel::unbounded();
    let _ = ask.send(Ask::Start(wish));
    let made = std::thread::Builder::new()
      .name("recorder-tell".into())
      .spawn(move || {
        if let Err(why) = pass_on(&asked, &heard) {
          let _ = heard.try_send(Heard::Said(Said::Failed(why.to_string())));
        }
        let _ = heard.try_send(Heard::Gone);
      });
    drop(made);
    (Self(ask), hearing)
  }

  pub fn ask(&self, ask: Ask) {
    let _ = self.0.send(ask);
  }
}

fn pass_on(asked: &mpsc::Receiver<Ask>, heard: &Sender<Heard>) -> io::Result<()> {
  let mut command = Command::new(settings::ours::file()?);
  command
    .arg(FLAG)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped());
  files_core::sys::without_console(&mut command);
  let mut process = command.spawn()?;
  let (input, output) = (process.stdin.take(), process.stdout.take());
  let (Some(mut input), Some(output)) = (input, output) else {
    return Err(io::ErrorKind::BrokenPipe.into());
  };
  let hearing = heard.clone();
  let ear = std::thread::Builder::new()
    .name("recorder-hear".into())
    .spawn(move || {
      let mut output = BufReader::new(output);
      while let Ok(said) = wire::receive::<Said>(&mut output) {
        let _ = hearing.try_send(Heard::Said(said));
      }
    })?;
  loop {
    match asked.recv_timeout(Duration::from_millis(200)) {
      Ok(ask) => {
        let last = ask == Ask::Stop;
        if wire::send(&ask, &mut input).is_err() || last {
          break;
        }
      }
      Err(mpsc::RecvTimeoutError::Disconnected) => break,
      Err(mpsc::RecvTimeoutError::Timeout) => {
        if !matches!(process.try_wait(), Ok(None)) {
          break;
        }
      }
    }
  }
  // Nothing more comes: it puts the file together and ends.
  drop(input);
  leave(process);
  let _ = ear.join();
  Ok(())
}

/// Gives it time to end by itself.
fn leave(mut process: Child) {
  let began = Instant::now();
  while matches!(process.try_wait(), Ok(None)) {
    if began.elapsed() > FAREWELL {
      let _ = process.kill();
      let _ = process.wait();
      return;
    }
    std::thread::sleep(Duration::from_millis(30));
  }
}
