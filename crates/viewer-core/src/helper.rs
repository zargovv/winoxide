//! The process' side. It reads what it is told on a thread, so that it ends
//! with the window also while a codec is busy.

use std::io::{self, BufWriter, Stdout, Write as _};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::sys;
use crate::wire::{Said, Tell};

/// The argument that makes our program one that shows photos and videos.
pub const FLAG: &str = "--show";

/// What reaches the loop.
pub(crate) enum Word {
  Told(Tell),
  /// Something happened in the player of the file with that number.
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "only Windows' player says something")
  )]
  Happened(u32, u32),
  /// What came of a picture that was to be copied or saved.
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "only Windows keeps pictures")
  )]
  Kept(Said),
  /// The window is gone.
  Over,
}

/// How many pictures are still to be copied or saved. The process stays for
/// them when the window is closed.
static KEEPING: AtomicUsize = AtomicUsize::new(0);
/// But not longer than that.
const KEEPS: Duration = Duration::from_secs(20);

/// One of them is done, or failed.
#[cfg_attr(
  not(target_os = "windows"),
  expect(dead_code, reason = "only Windows keeps pictures")
)]
pub(crate) fn kept() {
  KEEPING.fetch_sub(1, Ordering::SeqCst);
}

/// Ends the process, once what the user asked to keep is kept.
fn leave() -> ! {
  let began = Instant::now();
  while KEEPING.load(Ordering::SeqCst) > 0 && began.elapsed() < KEEPS {
    std::thread::sleep(Duration::from_millis(10));
  }
  std::process::exit(0);
}

/// Says something to the window.
pub(crate) struct Voice(BufWriter<Stdout>);

impl Voice {
  pub fn say(&mut self, said: &Said) {
    if said
      .send(&mut self.0)
      .and_then(|()| self.0.flush())
      .is_err()
    {
      // Nobody listens any more.
      if KEEPING.load(Ordering::SeqCst) == 0 {
        std::process::exit(0);
      }
    }
  }
}

/// Shows one file after the other, until the window is closed.
pub fn serve() {
  let (words, heard) = mpsc::channel();
  let told = words.clone();
  let listening = std::thread::Builder::new().spawn(move || {
    let mut input = io::stdin().lock();
    while let Ok(tell) = Tell::receive(&mut input) {
      // Counted here: the loop may be busy when the window is closed.
      if matches!(tell, Tell::Copy(_) | Tell::Save(_)) {
        KEEPING.fetch_add(1, Ordering::SeqCst);
      }
      if told.send(Word::Told(tell)).is_err() {
        break;
      }
    }
    let _ = told.send(Word::Over);
    leave();
  });
  if listening.is_ok() {
    sys::show(&words, &heard, Voice(BufWriter::new(io::stdout())));
    leave();
  }
}

/// What is still worth doing of all that waits: of the files to show only the
/// last, and nothing that was about those before it; of the places to go to in
/// a video also only the last. What is to be kept is never left out.
pub(crate) fn latest(words: Vec<Word>) -> Vec<Word> {
  let is_show = |w: &Word| matches!(w, Word::Told(Tell::Show { .. }));
  let from = words.iter().rposition(is_show).unwrap_or(0);
  let is_seek = |w: &Word| matches!(w, Word::Told(Tell::Seek(..)));
  let is_room = |w: &Word| matches!(w, Word::Told(Tell::Room(..)));
  let stays = |w: &Word| {
    let keeps = matches!(w, Word::Told(Tell::Copy(_) | Tell::Save(_)));
    keeps || matches!(w, Word::Kept(_) | Word::Over)
  };
  let last_seek = words.iter().rposition(is_seek);
  let last_room = words.iter().rposition(is_room);
  let all = words.into_iter().enumerate().filter(|(i, word)| {
    (*i >= from || is_room(word) || stays(word))
      && (!is_seek(word) || Some(*i) == last_seek)
      && (!is_room(word) || Some(*i) == last_room)
  });
  all.map(|(_, word)| word).collect()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::wire::Sound;

  #[test]
  fn only_the_last_file_is_shown() {
    let show = |n| Tell::Show {
      n,
      path: "/a".into(),
      room: (1, 1),
      sound: Sound {
        volume: 1.0,
        muted: false,
      },
      repeat: false,
    };
    let all = [
      Tell::Seek(1.0, false),
      Tell::Copy(0),
      show(1),
      Tell::Seek(2.0, false),
      Tell::Play(true),
      show(2),
      Tell::Turn(1),
      Tell::Seek(3.0, false),
      Tell::Seek(4.0, true),
    ];
    let left = latest(all.into_iter().map(Word::Told).collect());
    let left: Vec<Tell> = left
      .into_iter()
      .filter_map(|w| match w {
        Word::Told(tell) => Some(tell),
        Word::Happened(..) | Word::Kept(_) | Word::Over => None,
      })
      .collect();
    let wanted = [Tell::Copy(0), show(2), Tell::Turn(1), Tell::Seek(4.0, true)];
    assert_eq!(left, wanted);
    assert!(latest(Vec::new()).is_empty());
  }
}
