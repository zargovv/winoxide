//! What a helper process is asked to do, and what it answers.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use crate::past::Step;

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
  /// Deletes for good, without asking: that was done.
  Erase(Vec<PathBuf>),
  Rename {
    path: PathBuf,
    name: OsString,
  },
  /// Several at once: where each is, and the name it shall have.
  RenameAll(Vec<(PathBuf, OsString)>),
  NewFolder {
    within: PathBuf,
    name: OsString,
  },
  /// An empty file.
  NewFile {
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
  /// Takes back what a job did, or what this one did.
  Undo(Vec<Step>),
  /// Asks which program opens it.
  OpenWith(PathBuf),
  /// Windows' own sheet about them.
  Properties(Vec<PathBuf>),
  /// Finds out what only other programs' code knows of a file: its picture,
  /// its tags, what opens it.
  Facts(PathBuf),
  /// A command line there.
  Terminal(PathBuf),
  /// What other programs offer to do with `paths`, or with the folder itself
  /// if there are none. `all` adds what Windows offers. The helper then waits
  /// to be told which one (see [`crate::helper::Running::choose`]).
  Offers {
    within: PathBuf,
    paths: Vec<PathBuf>,
    all: bool,
  },
}

/// More than any selection needs; a guard against nonsense.
const LIMIT: u32 = 1 << 26;

pub(crate) fn put(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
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

pub(crate) fn get(from: &mut impl Read) -> io::Result<OsString> {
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
      Job::Erase(paths) => ("erase", refs(None, paths)),
      Job::Rename { path, name } => ("rename", vec![path.as_os_str(), name]),
      Job::RenameAll(all) => {
        let parts = all.iter().flat_map(|(path, name)| [path.as_os_str(), name]);
        ("rename-all", parts.collect())
      }
      Job::NewFolder { within, name } => ("folder", vec![within.as_os_str(), name]),
      Job::NewFile { within, name } => ("file", vec![within.as_os_str(), name]),
      Job::Open(path) => ("open", vec![path.as_os_str()]),
      Job::Reveal(path) => ("reveal", vec![path.as_os_str()]),
      Job::Keep { paths, cut } => (if *cut { "cut" } else { "keep" }, refs(None, paths)),
      Job::Paste(to) => ("paste", vec![to.as_os_str()]),
      Job::Undo(steps) => ("undo", steps.iter().flat_map(Step::parts).collect()),
      Job::OpenWith(path) => ("with", vec![path.as_os_str()]),
      Job::Properties(paths) => ("properties", refs(None, paths)),
      Job::Facts(path) => ("facts", vec![path.as_os_str()]),
      Job::Terminal(path) => ("terminal", vec![path.as_os_str()]),
      Job::Offers { within, paths, all } => (
        if *all { "all" } else { "offers" },
        refs(Some(within), paths),
      ),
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
      "facts" => Job::Facts(next()?.into()),
      "reveal" => Job::Reveal(next()?.into()),
      "paste" => Job::Paste(next()?.into()),
      "undo" => {
        let mut steps = Vec::new();
        while let Some(kind) = parts.next() {
          let step = [
            kind,
            parts.next().ok_or_else(bad)?,
            parts.next().ok_or_else(bad)?,
          ];
          steps.push(Step::of(step).ok_or_else(bad)?);
        }
        Job::Undo(steps)
      }
      "rename-all" => {
        let mut all = Vec::new();
        while let Some(path) = parts.next() {
          all.push((path.into(), parts.next().ok_or_else(bad)?));
        }
        Job::RenameAll(all)
      }
      "with" => Job::OpenWith(next()?.into()),
      "terminal" => Job::Terminal(next()?.into()),
      "properties" => Job::Properties(parts.map(PathBuf::from).collect()),
      kind @ ("offers" | "all") => Job::Offers {
        within: next()?.into(),
        paths: parts.map(PathBuf::from).collect(),
        all: kind == "all",
      },
      "rename" => Job::Rename {
        path: next()?.into(),
        name: next()?,
      },
      "folder" => Job::NewFolder {
        within: next()?.into(),
        name: next()?,
      },
      "file" => Job::NewFile {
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
      "erase" => Job::Erase(parts.map(PathBuf::from).collect()),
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

/// Something another program offers to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
  /// How deep in submenus; what follows one level deeper belongs to it.
  pub depth: usize,
  /// What to choose it by.
  pub id: u32,
  pub label: String,
  pub enabled: bool,
  /// Starts a new group.
  pub apart: bool,
  /// The side of its picture, and the picture: blue, green, red, alpha.
  pub picture: Option<(u32, Vec<u8>)>,
}

impl Offer {
  fn line(&self) -> String {
    let (side, bytes) = self
      .picture
      .as_ref()
      .map_or((0, &[][..]), |(s, b)| (*s, b.as_slice()));
    let mut out = format!(
      "offer {} {} {} {} {side} ",
      self.depth,
      self.id,
      u8::from(self.enabled),
      u8::from(self.apart)
    );
    out.push_str(&hex(bytes));
    out.push(' ');
    out.push_str(&one_line(&self.label));
    out
  }

  fn parse(rest: &str) -> Option<Self> {
    let mut parts = rest.splitn(7, ' ');
    let depth = parts.next()?.parse().ok()?;
    let id = parts.next()?.parse().ok()?;
    let [enabled, apart] = [parts.next()?, parts.next()?].map(|f| f == "1");
    let side: u32 = parts.next()?.parse().ok()?;
    let bytes = pixels(side, parts.next()?);
    Some(Self {
      depth,
      id,
      enabled,
      apart,
      picture: bytes.map(|b| (side, b)),
      label: parts.next()?.into(),
    })
  }
}

fn hex(bytes: &[u8]) -> String {
  let mut out = String::with_capacity(bytes.len() * 2);
  for b in bytes {
    // Writing to text can't fail.
    let _ = write!(out, "{b:02x}");
  }
  out
}

/// A square picture, if all of it is there.
fn pixels(side: u32, hex: &str) -> Option<Vec<u8>> {
  let whole = (1..=256).contains(&side) && hex.len() == (side * side * 8) as usize;
  unhex(whole.then_some(hex)?)
}

fn unhex(hex: &str) -> Option<Vec<u8>> {
  let bytes = hex.as_bytes().chunks(2);
  let bytes = bytes.map(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
  bytes.collect()
}

/// A path as text that is read back as the very same.
fn exact(text: &OsStr) -> String {
  hex(text.as_encoded_bytes())
}

fn inexact(hex: &str) -> Option<OsString> {
  let bytes = unhex(hex)?;
  // SAFETY: written by `exact`, by this same program: both ends of the pipe
  // are one executable.
  Some(unsafe { OsString::from_encoded_bytes_unchecked(bytes) })
}

fn one_line(s: &str) -> String {
  s.replace(['\r', '\n'], " ")
}

/// How many pixels wide and tall the picture of a file is.
pub const FACTS_SIDE: u32 = 112;

/// Something known about a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fact {
  /// The heading it belongs under, as Windows calls it. None for what stands
  /// by itself.
  pub group: String,
  pub label: String,
  pub value: String,
}

impl Fact {
  fn line(&self) -> String {
    let part = |s: &str| one_line(s).replace('\t', " ");
    let Self {
      group,
      label,
      value,
    } = self;
    format!("fact {}\t{}\t{}", part(group), part(label), part(value))
  }

  fn parse(rest: &str) -> Option<Self> {
    let mut parts = rest.splitn(3, '\t').map(String::from);
    Some(Self {
      group: parts.next()?,
      label: parts.next()?,
      value: parts.next()?,
    })
  }
}

/// A line a helper writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
  /// The button is up, but this program hasn't answered yet.
  Waiting(String),
  Offer(Offer),
  Fact(Fact),
  /// A file's picture: its side, and blue, green, red, alpha.
  Picture(u32, Vec<u8>),
  /// What was to be opened leads to a folder, which is ours to show.
  Folder(PathBuf),
  /// Something was done that can be taken back.
  Did(Step),
  /// And so many things that can't.
  Stay(usize),
  /// That was all of them.
  Offered,
  Done,
  Failed(String),
}

impl Word {
  #[must_use]
  pub fn line(&self) -> String {
    match self {
      Word::Waiting(who) => format!("waiting {}", one_line(who)),
      Word::Offer(o) => o.line(),
      Word::Fact(f) => f.line(),
      Word::Picture(side, bytes) => format!("picture {side} {}", hex(bytes)),
      Word::Folder(path) => format!("folder {}", one_line(&path.to_string_lossy())),
      Word::Did(step) => {
        let [kind, a, b] = step.parts();
        format!("did {} {} {}", kind.to_string_lossy(), exact(a), exact(b))
      }
      Word::Stay(count) => format!("stay {count}"),
      Word::Offered => "offered".into(),
      Word::Done => "done".into(),
      Word::Failed(why) => format!("failed {}", one_line(why)),
    }
  }

  #[must_use]
  pub fn parse(line: &str) -> Option<Self> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
      "waiting" => Some(Word::Waiting(rest.into())),
      "offer" => Offer::parse(rest).map(Word::Offer),
      "fact" => Fact::parse(rest).map(Word::Fact),
      "picture" => {
        let (side, bytes) = rest.split_once(' ')?;
        let side = side.parse().ok()?;
        pixels(side, bytes).map(|b| Word::Picture(side, b))
      }
      "folder" => Some(Word::Folder(rest.into())),
      "did" => {
        let mut parts = rest.split(' ');
        let kind = parts.next()?.into();
        let step = [kind, inexact(parts.next()?)?, inexact(parts.next()?)?];
        Step::of(step).map(Word::Did)
      }
      "stay" => rest.parse().ok().map(Word::Stay),
      "offered" => Some(Word::Offered),
      "done" => Some(Word::Done),
      "failed" => Some(Word::Failed(rest.into())),
      _ => None,
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn steps() -> Vec<Step> {
    vec![
      Step::Moved {
        from: "/a b/ü\n".into(),
        to: "/c".into(),
      },
      Step::Made("/d e".into()),
      Step::Binned {
        from: "/f".into(),
        bin: "/bin/$R1".into(),
      },
    ]
  }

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
      Job::Erase(paths.clone()),
      Job::Rename {
        path: to.clone(),
        name: "x".into(),
      },
      Job::RenameAll(vec![
        (to.clone(), "x".into()),
        ("/a b/ü".into(), "ü".into()),
      ]),
      Job::NewFolder {
        within: to.clone(),
        name: "x".into(),
      },
      Job::NewFile {
        within: to.clone(),
        name: "x.txt".into(),
      },
      Job::Open(to.clone()),
      Job::Reveal(to.clone()),
      Job::Keep {
        paths: paths.clone(),
        cut: true,
      },
      Job::Keep { paths, cut: false },
      Job::Paste(to.clone()),
      Job::Undo(steps()),
      Job::Undo(Vec::new()),
      Job::OpenWith(to.clone()),
      Job::Terminal(to.clone()),
      Job::Properties(vec![to.clone()]),
      Job::Facts(to.clone()),
      Job::Offers {
        within: to.clone(),
        paths: Vec::new(),
        all: true,
      },
      Job::Offers {
        within: to.clone(),
        paths: vec![to],
        all: false,
      },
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
    let did = steps().into_iter().map(Word::Did);
    let words = [
      Word::Stay(3),
      Word::Waiting("Paint - a b".into()),
      Word::Done,
      Word::Offered,
      Word::Offer(Offer::default()),
      Word::Offer(Offer {
        depth: 1,
        id: 70_000,
        label: "Add to \"a b.rar\"".into(),
        enabled: true,
        apart: true,
        picture: Some((1, vec![0, 9, 255, 16])),
      }),
      Word::Failed("no".into()),
      Word::Picture(1, vec![1, 2, 3, 255]),
      Word::Folder("/a b/ü".into()),
      Word::Fact(Fact {
        group: "Image".into(),
        label: "Width".into(),
        value: "640 pixels".into(),
      }),
    ];
    for w in did.chain(words) {
      assert_eq!(Word::parse(&w.line()), Some(w));
    }
    assert_eq!(Word::Failed("a\nb".into()).line(), "failed a b");
    assert_eq!(Word::parse("noise"), None);
  }
}
