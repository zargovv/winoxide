//! Elsewhere nothing is shown.

use std::io;
use std::process::Child;
use std::sync::mpsc::{Receiver, Sender};

use lithe::VideoFrame;

use crate::helper::{Voice, Word};
use crate::wire::{Said, Tell};

pub struct Source;

impl Source {
  #[expect(clippy::unnecessary_wraps, reason = "Windows may refuse")]
  pub fn of(_child: &Child) -> io::Result<Self> {
    Ok(Self)
  }

  #[expect(clippy::unused_self, reason = "Windows' is needed for it")]
  pub fn take(&self, _handle: u64, _size: (u32, u32)) -> io::Result<Texture> {
    Err(io::ErrorKind::Unsupported.into())
  }
}

pub struct Texture;

impl Texture {
  #[expect(clippy::unused_self, reason = "Windows' is needed for it")]
  pub fn frame(&self) -> Option<VideoFrame> {
    None
  }
}

pub fn show(_: &Sender<Word>, words: &Receiver<Word>, mut voice: Voice) {
  while let Ok(word) = words.recv() {
    let all = crate::helper::latest(vec![word]);
    if let Some(Word::Told(Tell::Show { n, .. })) = all.first() {
      voice.say(&Said::Failed(*n, "Only Windows shows files yet".into()));
    }
  }
}
