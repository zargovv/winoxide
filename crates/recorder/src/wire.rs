//! What the recording process is told and says: a line of JSON each.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// A part of the whole desktop, in its own pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
  pub x: i32,
  pub y: i32,
  pub w: i32,
  pub h: i32,
}

/// What is recorded, and where to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
  clippy::struct_excessive_bools,
  reason = "independent switches, as the user sees them"
)]
pub struct Wish {
  /// The screen it is on, and the part of it.
  pub screen: Area,
  pub part: Area,
  /// Pictures a second.
  pub fps: u32,
  /// With the pointer.
  pub pointer: bool,
  /// With what the computer plays, and what the microphone hears. Both can be
  /// changed while it records.
  pub sound: bool,
  pub microphone: bool,
  pub to: PathBuf,
  /// Made-up pictures and tones instead of the screen and what is heard, for
  /// trying it out.
  pub made_up: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
  Start(Wish),
  Pause(bool),
  Sound(bool),
  Microphone(bool),
  /// Puts the file together. [`Said::Done`] follows.
  Stop,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Said {
  /// It records.
  Began,
  /// How long the recording is, in microseconds. Several times a second.
  At(i64),
  /// Why the microphone can't be heard. It goes on without.
  Deaf(String),
  /// The file is whole.
  Done { long: i64, bytes: u64 },
  /// Why there is no recording.
  Failed(String),
}

/// # Errors
/// If nobody listens any more.
pub fn send(what: &impl Serialize, to: &mut impl Write) -> io::Result<()> {
  serde_json::to_writer(&mut *to, what)?;
  to.write_all(b"\n")?;
  to.flush()
}

/// # Errors
/// If nothing more comes, or it isn't what is expected.
pub fn receive<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<T> {
  let mut line = String::new();
  if from.read_line(&mut line)? == 0 {
    return Err(io::ErrorKind::UnexpectedEof.into());
  }
  Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_sent_arrives() {
    let wish = Wish {
      screen: Area {
        x: -1920,
        y: 0,
        w: 1920,
        h: 1080,
      },
      part: Area::default(),
      fps: 30,
      pointer: true,
      sound: true,
      microphone: false,
      made_up: false,
      to: "C:\\Записи\\a \"b\".mp4".into(),
    };
    let all = [Ask::Start(wish), Ask::Pause(true), Ask::Stop];
    let mut bytes = Vec::new();
    for ask in &all {
      send(ask, &mut bytes).expect("written to memory");
    }
    let mut from = bytes.as_slice();
    for ask in all {
      assert_eq!(receive::<Ask>(&mut from).expect("it was sent"), ask);
    }
    assert!(receive::<Ask>(&mut from).is_err());
  }
}
