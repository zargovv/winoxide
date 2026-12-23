//! Starts helper processes and listens to them. One is kept warm, so that a
//! drag is taken over within a frame or two.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};

use crate::job::{Job, Word};
use crate::past::{self, End, Step};
use crate::sys;

/// The argument that makes our program a helper.
pub const FLAG: &str = "--work";

fn spawn() -> std::io::Result<Child> {
  let mut command = Command::new(settings::ours::file()?);
  command
    .arg(FLAG)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped());
  sys::without_console(&mut command);
  command.spawn()
}

#[derive(Default)]
struct Slot {
  child: Option<Child>,
  /// Open while the helper waits to be told what to choose.
  input: Option<ChildStdin>,
  given_up: bool,
}

/// What a job has done so far that can be taken back, and how much that can't.
#[derive(Default)]
struct Done {
  steps: Vec<Step>,
  stay: usize,
}

/// A job under way.
#[derive(Clone, Default)]
pub struct Running(Arc<Mutex<Slot>>);

impl Running {
  /// Ends the helper, and with it whatever it is stuck in.
  pub fn give_up(&self) {
    let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
    slot.given_up = true;
    if let Some(child) = &mut slot.child {
      // Fails only if it has just ended by itself.
      let _ = child.kill();
    }
  }

  /// Has one of the offers of a [`Job::Offers`] carried out.
  pub fn choose(&self, id: u32) {
    let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(child) = &slot.child {
      sys::let_lead(child.id());
    }
    if let Some(mut input) = slot.input.take() {
      // If the helper is gone, its last word says why.
      let _ = input.write_all(&id.to_le_bytes());
    }
  }
}

#[derive(Clone, Default)]
pub struct Helpers {
  spare: Arc<Mutex<Option<Child>>>,
}

impl Helpers {
  /// Gets a helper ready for the next job.
  pub fn warm(&self) {
    let spare = self.spare.clone();
    std::thread::spawn(move || {
      let mut spare = spare.lock().unwrap_or_else(PoisonError::into_inner);
      if spare.is_none() {
        // Without one, the next job starts its own.
        *spare = spawn().ok();
      }
    });
  }

  /// Has a job done. Returns at once; the last word is `Done` or `Failed`.
  #[must_use]
  pub fn start(&self, job: Job) -> (Running, Receiver<Word>) {
    let (tx, rx) = async_channel::unbounded();
    let running = Running::default();
    let (helpers, slot) = (self.clone(), running.0.clone());
    std::thread::spawn(move || {
      let mut done = Done::default();
      let ran = helpers.run(&job, &slot, &tx, &mut done);
      let end = match ran {
        Ok(Word::Failed(_)) => End::Failed,
        _ => End::Untouched,
      };
      // Whether or not there still is a window.
      past::did(&job, done.steps, done.stay, end);
      let last = ran.unwrap_or_else(|e| Word::Failed(e.to_string()));
      let given_up = slot.lock().unwrap_or_else(PoisonError::into_inner).given_up;
      // The window may be gone.
      let _ = tx.send_blocking(if given_up { Word::Done } else { last });
    });
    (running, rx)
  }

  fn run(
    &self,
    job: &Job,
    slot: &Mutex<Slot>,
    tx: &Sender<Word>,
    done: &mut Done,
  ) -> std::io::Result<Word> {
    let spare = self
      .spare
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take()
      .and_then(|mut c| matches!(c.try_wait(), Ok(None)).then_some(c));
    let mut child = match spare {
      Some(c) => c,
      None => spawn()?,
    };
    // Its windows may come to the front, as ours would.
    sys::let_lead(child.id());
    let output = child.stdout.take();
    let mut input = child.stdin.take();
    if let Some(input) = &mut input {
      job.write(input)?;
    }
    {
      let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
      if slot.given_up {
        let _ = child.kill();
      }
      slot.child = Some(child);
      slot.input = input.filter(|_| matches!(job, Job::Offers { .. }));
    }
    self.warm();
    let mut last = Word::Failed("The helper stopped unexpectedly".into());
    for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()) {
      match Word::parse(&line?) {
        Some(
          w @ (Word::Waiting(_)
          | Word::Offer(_)
          | Word::Offered
          | Word::Fact(_)
          | Word::Picture(..)
          | Word::Did(_)
          | Word::Stay(_)
          | Word::Folder(_)),
        ) => {
          match &w {
            Word::Did(step) => done.steps.push(step.clone()),
            Word::Stay(count) => done.stay += count,
            _ => {}
          }
          let _ = tx.send_blocking(w);
        }
        Some(w) => last = w,
        None => {}
      }
    }
    if let Some(child) = &mut slot.lock().unwrap_or_else(PoisonError::into_inner).child {
      // Its output is closed: it has ended or is about to.
      let _ = child.try_wait();
    }
    Ok(last)
  }
}

/// The helper's side: waits for one job, does it, answers.
pub fn serve() {
  sys::prepare_helper();
  // No job comes if the window closed first.
  let Ok(job) = Job::read(&mut std::io::stdin().lock()) else {
    return;
  };
  say(&match sys::perform(&job) {
    Ok(()) => Word::Done,
    Err(why) => Word::Failed(why),
  });
}

/// Tells the window. It may have closed meanwhile; the job goes on.
pub fn say(word: &Word) {
  let mut out = std::io::stdout().lock();
  let _ = writeln!(out, "{}", word.line());
  let _ = out.flush();
}
