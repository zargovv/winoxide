//! What goes through the pipes, both ways: a length, what it is, and its
//! parts.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// No message is longer: more is a mistake, and not read.
const MOST: u32 = 1 << 20;

/// How loud it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
  /// From 0 to 1, as a slider has it.
  pub volume: f32,
  pub muted: bool,
}

/// What the process is told.
#[derive(Clone, Debug, PartialEq)]
pub enum Tell {
  /// Shows a file, numbered `n`, in a room of so many pixels. What is said
  /// about it has that number.
  Show {
    n: u32,
    path: PathBuf,
    room: (u32, u32),
    sound: Sound,
    repeat: bool,
  },
  Room(u32, u32),
  /// The photo as large as it is, to look at it closely.
  Whole,
  /// The photo, turned by so many quarters.
  Turn(u8),
  Play(bool),
  /// To a time in seconds: precisely, or to somewhere near it that is found
  /// quickly.
  Seek(f64, bool),
  Sound(Sound),
  Repeat(bool),
  /// What is probably wanted next.
  Soon(Vec<PathBuf>),
  /// The picture of the file `n`, as large as it is, onto the clipboard.
  Copy(u32),
  /// The same as a file beside it.
  Save(u32),
  /// Which of a video's tracks of sound are heard, one bit each from the
  /// first: more than one are mixed.
  Voices(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  Photo,
  /// A photo that moves, such as a GIF.
  Moving,
  Video,
}

/// What a file is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
  pub kind: Kind,
  /// In its own pixels, the right way up.
  pub size: (u32, u32),
  /// A video's, in seconds. 0 if it doesn't say.
  pub length: f64,
  pub sound: bool,
}

/// What the process says. All of it is about the file `n`.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
  Is(u32, Facts),
  /// Pictures in `slot` are in this texture from now on. The handle is the
  /// process' own, and to be taken from it.
  Texture {
    n: u32,
    slot: u8,
    handle: u64,
    size: (u32, u32),
  },
  /// There is a new picture in that slot.
  Frame(u32, u8),
  Time {
    n: u32,
    at: f64,
    playing: bool,
  },
  Failed(u32, String),
  Copied(u32),
  /// Where the picture is now.
  Saved(u32, PathBuf),
  /// It was neither copied nor saved.
  Lost(u32, String),
  /// The tracks of sound of a video that has more than one, by what they
  /// are called: a name, a language, or nothing.
  Voices(u32, Vec<String>),
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
  fn of(tag: u8) -> Self {
    Self(vec![tag])
  }
  fn byte(mut self, n: u8) -> Self {
    self.0.push(n);
    self
  }
  fn flag(self, on: bool) -> Self {
    self.byte(u8::from(on))
  }
  fn int(mut self, n: u32) -> Self {
    self.0.extend(n.to_le_bytes());
    self
  }
  fn long(mut self, n: u64) -> Self {
    self.0.extend(n.to_le_bytes());
    self
  }
  fn pair(self, (a, b): (u32, u32)) -> Self {
    self.int(a).int(b)
  }
  fn real(self, n: f64) -> Self {
    self.long(n.to_bits())
  }
  fn sound(self, sound: Sound) -> Self {
    self.real(f64::from(sound.volume)).flag(sound.muted)
  }
  fn bytes(self, all: &[u8]) -> Self {
    let mut out = self.int(all.len() as u32);
    out.0.extend(all);
    out
  }
  fn path(self, path: &Path) -> Self {
    self.bytes(path.as_os_str().as_encoded_bytes())
  }

  fn send(self, to: &mut impl Write) -> io::Result<()> {
    let length = u32::try_from(self.0.len()).ok().filter(|l| *l <= MOST);
    let length = length.ok_or(io::ErrorKind::InvalidInput)?;
    to.write_all(&length.to_le_bytes())?;
    to.write_all(&self.0)?;
    to.flush()
  }
}

struct In(Vec<u8>, usize);

impl In {
  fn receive(from: &mut impl Read) -> io::Result<Self> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length);
    if length > MOST {
      return Err(io::ErrorKind::InvalidData.into());
    }
    let mut all = vec![0; length as usize];
    from.read_exact(&mut all)?;
    Ok(Self(all, 0))
  }

  fn take(&mut self, count: usize) -> io::Result<&[u8]> {
    let end = self.1.checked_add(count);
    let part = end.and_then(|end| self.0.get(self.1..end));
    let part = part.ok_or(io::ErrorKind::UnexpectedEof)?;
    self.1 += count;
    Ok(part)
  }
  fn byte(&mut self) -> io::Result<u8> {
    Ok(self.take(1)?[0])
  }
  fn flag(&mut self) -> io::Result<bool> {
    Ok(self.byte()? != 0)
  }
  fn int(&mut self) -> io::Result<u32> {
    let mut n = [0; 4];
    n.copy_from_slice(self.take(4)?);
    Ok(u32::from_le_bytes(n))
  }
  fn long(&mut self) -> io::Result<u64> {
    let mut n = [0; 8];
    n.copy_from_slice(self.take(8)?);
    Ok(u64::from_le_bytes(n))
  }
  fn pair(&mut self) -> io::Result<(u32, u32)> {
    Ok((self.int()?, self.int()?))
  }
  fn real(&mut self) -> io::Result<f64> {
    Ok(f64::from_bits(self.long()?))
  }
  fn sound(&mut self) -> io::Result<Sound> {
    Ok(Sound {
      volume: self.real()? as f32,
      muted: self.flag()?,
    })
  }
  fn bytes(&mut self) -> io::Result<Vec<u8>> {
    let count = self.int()? as usize;
    Ok(self.take(count)?.to_vec())
  }
  fn path(&mut self) -> io::Result<PathBuf> {
    let bytes = self.bytes()?;
    // SAFETY: both ends are the same program, which wrote it with
    // `as_encoded_bytes`.
    Ok(unsafe { OsString::from_encoded_bytes_unchecked(bytes) }.into())
  }
}

impl Tell {
  pub(crate) fn send(&self, to: &mut impl Write) -> io::Result<()> {
    let out = match self {
      Self::Show {
        n,
        path,
        room,
        sound,
        repeat,
      } => {
        let out = Out::of(0).int(*n).path(path).pair(*room);
        out.sound(*sound).flag(*repeat)
      }
      Self::Room(wide, tall) => Out::of(1).pair((*wide, *tall)),
      Self::Whole => Out::of(2),
      Self::Turn(quarters) => Out::of(3).byte(*quarters),
      Self::Play(on) => Out::of(4).flag(*on),
      Self::Seek(to, exact) => Out::of(5).real(*to).flag(*exact),
      Self::Sound(sound) => Out::of(6).sound(*sound),
      Self::Repeat(on) => Out::of(7).flag(*on),
      Self::Soon(all) => {
        let out = Out::of(8).int(all.len() as u32);
        all.iter().fold(out, |out, path| out.path(path))
      }
      Self::Copy(n) => Out::of(9).int(*n),
      Self::Save(n) => Out::of(10).int(*n),
      Self::Voices(on) => Out::of(11).int(*on),
    };
    out.send(to)
  }

  pub(crate) fn receive(from: &mut impl Read) -> io::Result<Self> {
    let mut got = In::receive(from)?;
    Ok(match got.byte()? {
      0 => Self::Show {
        n: got.int()?,
        path: got.path()?,
        room: got.pair()?,
        sound: got.sound()?,
        repeat: got.flag()?,
      },
      1 => Self::Room(got.int()?, got.int()?),
      2 => Self::Whole,
      3 => Self::Turn(got.byte()?),
      4 => Self::Play(got.flag()?),
      5 => Self::Seek(got.real()?, got.flag()?),
      6 => Self::Sound(got.sound()?),
      7 => Self::Repeat(got.flag()?),
      8 => {
        let count = got.int()?;
        let all: io::Result<_> = (0..count).map(|_| got.path()).collect();
        Self::Soon(all?)
      }
      9 => Self::Copy(got.int()?),
      10 => Self::Save(got.int()?),
      11 => Self::Voices(got.int()?),
      _ => return Err(io::ErrorKind::InvalidData.into()),
    })
  }
}

impl Said {
  pub(crate) fn send(&self, to: &mut impl Write) -> io::Result<()> {
    let out = match self {
      Self::Is(n, facts) => {
        let kind = match facts.kind {
          Kind::Photo => 0,
          Kind::Moving => 1,
          Kind::Video => 2,
        };
        let out = Out::of(0).int(*n).byte(kind).pair(facts.size);
        out.real(facts.length).flag(facts.sound)
      }
      Self::Texture {
        n,
        slot,
        handle,
        size,
      } => Out::of(1).int(*n).byte(*slot).long(*handle).pair(*size),
      Self::Frame(n, slot) => Out::of(2).int(*n).byte(*slot),
      Self::Time { n, at, playing } => Out::of(3).int(*n).real(*at).flag(*playing),
      Self::Failed(n, why) => Out::of(4).int(*n).bytes(why.as_bytes()),
      Self::Copied(n) => Out::of(5).int(*n),
      Self::Saved(n, path) => Out::of(6).int(*n).path(path),
      Self::Lost(n, why) => Out::of(7).int(*n).bytes(why.as_bytes()),
      Self::Voices(n, names) => {
        let out = Out::of(8).int(*n).int(names.len() as u32);
        names
          .iter()
          .fold(out, |out, name| out.bytes(name.as_bytes()))
      }
    };
    out.send(to)
  }

  pub(crate) fn receive(from: &mut impl Read) -> io::Result<Self> {
    let mut got = In::receive(from)?;
    let (tag, n) = (got.byte()?, got.int()?);
    Ok(match tag {
      0 => {
        let kind = match got.byte()? {
          0 => Kind::Photo,
          1 => Kind::Moving,
          2 => Kind::Video,
          _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        let facts = Facts {
          kind,
          size: got.pair()?,
          length: got.real()?,
          sound: got.flag()?,
        };
        Self::Is(n, facts)
      }
      1 => Self::Texture {
        n,
        slot: got.byte()?,
        handle: got.long()?,
        size: got.pair()?,
      },
      2 => Self::Frame(n, got.byte()?),
      3 => Self::Time {
        n,
        at: got.real()?,
        playing: got.flag()?,
      },
      4 => Self::Failed(n, String::from_utf8_lossy(&got.bytes()?).into_owned()),
      5 => Self::Copied(n),
      6 => Self::Saved(n, got.path()?),
      7 => Self::Lost(n, String::from_utf8_lossy(&got.bytes()?).into_owned()),
      8 => {
        let count = got.int()?.min(64);
        let mut names = Vec::new();
        for _ in 0..count {
          names.push(String::from_utf8_lossy(&got.bytes()?).into_owned());
        }
        Self::Voices(n, names)
      }
      _ => return Err(io::ErrorKind::InvalidData.into()),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_told_arrives() {
    let sound = Sound {
      volume: 0.25,
      muted: true,
    };
    let all = [
      Tell::Show {
        n: 7,
        path: "/a b/ü.mp4".into(),
        room: (800, 600),
        sound,
        repeat: true,
      },
      Tell::Room(1, 2),
      Tell::Whole,
      Tell::Turn(3),
      Tell::Play(false),
      Tell::Seek(12.5, true),
      Tell::Sound(sound),
      Tell::Repeat(true),
      Tell::Soon(vec!["/x".into(), "/y".into()]),
      Tell::Copy(7),
      Tell::Save(8),
      Tell::Voices(0b101),
    ];
    let mut pipe = Vec::new();
    for tell in &all {
      tell.send(&mut pipe).expect("writes to memory");
    }
    let mut from = pipe.as_slice();
    for tell in all {
      assert_eq!(Tell::receive(&mut from).expect("is whole"), tell);
    }
    assert!(Tell::receive(&mut from).is_err(), "nothing is left");
  }

  #[test]
  fn what_is_said_arrives() {
    let facts = |kind| Facts {
      kind,
      size: (1920, 1080),
      length: 61.5,
      sound: true,
    };
    let all = [
      Said::Is(1, facts(Kind::Photo)),
      Said::Is(1, facts(Kind::Moving)),
      Said::Is(2, facts(Kind::Video)),
      Said::Texture {
        n: 1,
        slot: 2,
        handle: u64::MAX,
        size: (3, 4),
      },
      Said::Frame(1, 2),
      Said::Time {
        n: 1,
        at: 0.5,
        playing: true,
      },
      Said::Failed(9, "It – no".into()),
      Said::Copied(1),
      Said::Saved(2, "/a b/ü 0-01.png".into()),
      Said::Lost(3, "Full".into()),
      Said::Voices(
        4,
        vec!["English".into(), String::new(), "Commentary".into()],
      ),
    ];
    let mut pipe = Vec::new();
    for said in &all {
      said.send(&mut pipe).expect("writes to memory");
    }
    let mut from = pipe.as_slice();
    for said in all {
      assert_eq!(Said::receive(&mut from).expect("is whole"), said);
    }
  }

  #[test]
  fn nonsense_is_refused() {
    assert!(Tell::receive(&mut [1, 0, 0, 0, 99].as_slice()).is_err());
    assert!(Said::receive(&mut [1, 0, 0, 0, 0].as_slice()).is_err());
    assert!(Tell::receive(&mut [255; 8].as_slice()).is_err(), "too long");
  }
}
