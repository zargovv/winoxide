//! What a helper process is asked to do, and what it answers.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
  /// Takes over a drag while the mouse button is held.
  Drag(Vec<PathBuf>),
  Copy {
    paths: Vec<PathBuf>,
    to: PathBuf,
  },
  Move {
    paths: Vec<PathBuf>,
    to: PathBuf,
  },
  Recycle(Vec<PathBuf>),
  Rename {
    path: PathBuf,
    name: OsString,
  },
  NewFolder {
    within: PathBuf,
    name: OsString,
  },
  Open(PathBuf),
  /// Shows it in Windows Explorer.
  Reveal(PathBuf),
  /// Puts files on the clipboard.
  Keep {
    paths: Vec<PathBuf>,
    cut: bool,
  },
  Paste(PathBuf),
}

/// More than any selection needs; a guard against nonsense.
const LIMIT: u32 = 1 << 26;

fn put(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
  let len = u32::try_from(bytes.len())
    .ok()
    .filter(|l| *l < LIMIT)
    .ok_or(io::ErrorKind::InvalidInput)?;
  out.write_all(&len.to_le_bytes())?;
  out.write_all(bytes)
}

fn length(from: &mut impl Read) -> io::Result<u32> {
  let mut len = [0; 4];
  from.read_exact(&mut len)?;
  let len = u32::from_le_bytes(len);
  if len < LIMIT {
    Ok(len)
  } else {
    Err(io::ErrorKind::InvalidData.into())
  }
}

fn get(from: &mut impl Read) -> io::Result<OsString> {
  let mut bytes = vec![0; length(from)? as usize];
  from.read_exact(&mut bytes)?;
  // SAFETY: written by `put` from `as_encoded_bytes`, by this same program:
  // both ends of the pipe are one executable.
  Ok(unsafe { OsString::from_encoded_bytes_unchecked(bytes) })
}

impl Job {
  fn parts(&self) -> (&'static str, Vec<&OsStr>) {
    match self {
      Job::Drag(paths) => ("drag", refs(None, paths)),
      Job::Copy { paths, to } => ("copy", refs(Some(to), paths)),
      Job::Move { paths, to } => ("move", refs(Some(to), paths)),
      Job::Recycle(paths) => ("recycle", refs(None, paths)),
      Job::Rename { path, name } => ("rename", vec![path.as_os_str(), name]),
      Job::NewFolder { within, name } => ("folder", vec![within.as_os_str(), name]),
      Job::Open(path) => ("open", vec![path.as_os_str()]),
      Job::Reveal(path) => ("reveal", vec![path.as_os_str()]),
      Job::Keep { paths, cut } => (if *cut { "cut" } else { "keep" }, refs(None, paths)),
      Job::Paste(to) => ("paste", vec![to.as_os_str()]),
    }
  }

  /// # Errors
  /// If the other end is gone.
  pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
    let (kind, parts) = self.parts();
    let mut message = Vec::new();
    put(&mut message, kind.as_bytes())?;
    message.extend((parts.len() as u32).to_le_bytes());
    for p in parts {
      put(&mut message, p.as_encoded_bytes())?;
    }
    out.write_all(&message)?;
    out.flush()
  }

  /// # Errors
  /// If the other end is gone or wrote something else.
  pub fn read(from: &mut impl Read) -> io::Result<Self> {
    let kind = get(from)?;
    let count = length(from)?;
    let mut parts = Vec::new();
    for _ in 0..count {
      parts.push(get(from)?);
    }
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let mut parts = parts.into_iter();
    let mut next = || parts.next().ok_or_else(bad);
    Ok(match kind.to_str().ok_or_else(bad)? {
      "open" => Job::Open(next()?.into()),
      "reveal" => Job::Reveal(next()?.into()),
      "paste" => Job::Paste(next()?.into()),
      "rename" => Job::Rename {
        path: next()?.into(),
        name: next()?,
      },
      "folder" => Job::NewFolder {
        within: next()?.into(),
        name: next()?,
      },
      kind @ ("copy" | "move") => {
        let to = next()?.into();
        let paths = parts.map(PathBuf::from).collect();
        if kind == "copy" {
          Job::Copy { paths, to }
        } else {
          Job::Move { paths, to }
        }
      }
      "drag" => Job::Drag(parts.map(PathBuf::from).collect()),
      "recycle" => Job::Recycle(parts.map(PathBuf::from).collect()),
      kind @ ("keep" | "cut") => Job::Keep {
        paths: parts.map(PathBuf::from).collect(),
        cut: kind == "cut",
      },
      _ => return Err(bad()),
    })
  }
}

fn refs<'a>(first: Option<&'a PathBuf>, paths: &'a [PathBuf]) -> Vec<&'a OsStr> {
  first
    .into_iter()
    .chain(paths)
    .map(|p| p.as_os_str())
    .collect()
}

/// A line a helper writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
  /// The button is up, but this program hasn't answered yet.
  Waiting(String),
  Done,
  Failed(String),
}

impl Word {
  #[must_use]
  pub fn line(&self) -> String {
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");
    match self {
      Word::Waiting(who) => format!("waiting {}", one_line(who)),
      Word::Done => "done".into(),
      Word::Failed(why) => format!("failed {}", one_line(why)),
    }
  }

  #[must_use]
  pub fn parse(line: &str) -> Option<Self> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
      "waiting" => Some(Word::Waiting(rest.into())),
      "done" => Some(Word::Done),
      "failed" => Some(Word::Failed(rest.into())),
      _ => None,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn jobs_survive_the_pipe() {
    let paths = vec![PathBuf::from("/a b/ü\n"), PathBuf::from("/c")];
    let to = PathBuf::from("/to");
    for job in [
      Job::Drag(paths.clone()),
      Job::Copy {
        paths: paths.clone(),
        to: to.clone(),
      },
      Job::Move {
        paths: paths.clone(),
        to: to.clone(),
      },
      Job::Recycle(paths.clone()),
      Job::Rename {
        path: to.clone(),
        name: "x".into(),
      },
      Job::NewFolder {
        within: to.clone(),
        name: "x".into(),
      },
      Job::Open(to.clone()),
      Job::Reveal(to.clone()),
      Job::Keep {
        paths: paths.clone(),
        cut: true,
      },
      Job::Keep { paths, cut: false },
      Job::Paste(to),
    ] {
      let mut wire = Vec::new();
      job.write(&mut wire).expect("writes to memory");
      assert_eq!(Job::read(&mut wire.as_slice()).expect("reads back"), job);
    }
  }

  #[test]
  fn nonsense_is_refused() {
    assert!(Job::read(&mut &b""[..]).is_err());
    assert!(Job::read(&mut &[0xff; 40][..]).is_err());
    let mut wire = Vec::new();
    Job::Open("/x".into())
      .write(&mut wire)
      .expect("writes to memory");
    wire.pop();
    assert!(Job::read(&mut wire.as_slice()).is_err(), "cut short");
  }

  #[test]
  fn words_stay_on_their_line() {
    for w in [
      Word::Waiting("Paint - a b".into()),
      Word::Done,
      Word::Failed("no".into()),
    ] {
      assert_eq!(Word::parse(&w.line()), Some(w));
    }
    assert_eq!(Word::Failed("a\nb".into()).line(), "failed a b");
    assert_eq!(Word::parse("noise"), None);
  }
}
