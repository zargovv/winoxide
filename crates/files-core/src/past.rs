//! What file work did, so that it can be taken back, and done again. All
//! windows share it, like the files.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::job::Job;

/// One thing that happened to one file or folder, as Windows' engine told it.
/// Each can be taken back by one of the same kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
  /// Renamed too.
  Moved { from: PathBuf, to: PathBuf },
  /// It is new there: a copy, a folder, or back from the Recycle Bin.
  Made(PathBuf),
  /// In the Recycle Bin, where it is the file `bin`.
  Binned { from: PathBuf, bin: PathBuf },
}

impl Step {
  /// Where the file was, or is if it is new.
  #[must_use]
  pub fn place(&self) -> &Path {
    match self {
      Self::Moved { from, .. } | Self::Binned { from, .. } => from,
      Self::Made(at) => at,
    }
  }

  pub(crate) fn parts(&self) -> [&OsStr; 3] {
    let (kind, a, b) = match self {
      Self::Moved { from, to } => ("moved", from.as_os_str(), to.as_os_str()),
      Self::Made(at) => ("made", at.as_os_str(), OsStr::new("")),
      Self::Binned { from, bin } => ("binned", from.as_os_str(), bin.as_os_str()),
    };
    [OsStr::new(kind), a, b]
  }

  pub(crate) fn of([kind, a, b]: [OsString; 3]) -> Option<Self> {
    let (a, b) = (PathBuf::from(a), PathBuf::from(b));
    match kind.to_str()? {
      "moved" => Some(Self::Moved { from: a, to: b }),
      "made" => Some(Self::Made(a)),
      "binned" => Some(Self::Binned { from: a, bin: b }),
      _ => None,
    }
  }
}

/// What one job did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deed {
  /// What the user calls it: `rename`.
  pub what: &'static str,
  pub steps: Vec<Step>,
  /// So many more things were done that can't be taken back: they took the
  /// place of something else.
  pub stay: usize,
}

impl Deed {
  /// None if there is nothing to take back.
  fn of(job: &Job, steps: Vec<Step>, stay: usize) -> Option<Self> {
    let renamed = |s: &Step| matches!(s, Step::Moved { from, to } if from.parent() == to.parent());
    let what = match job {
      Job::NewFolder { .. } => "new folder",
      Job::NewFile { .. } => "new file",
      Job::Recycle(_) => "delete",
      _ if steps.iter().all(renamed) => "rename",
      _ if steps.iter().any(|s| matches!(s, Step::Moved { .. })) => "move",
      _ => "copy",
    };
    (!steps.is_empty()).then_some(Self { what, steps, stay })
  }
}

/// Which way through the past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
  Back,
  Again,
}

/// So many are remembered.
const MOST: usize = 50;

#[derive(Default)]
struct Past {
  done: Vec<Deed>,
  undone: Vec<Deed>,
  /// It is being taken back, or done again.
  under: Option<(Way, Deed)>,
}

impl Past {
  fn of(&mut self, way: Way) -> &mut Vec<Deed> {
    match way {
      Way::Back => &mut self.done,
      Way::Again => &mut self.undone,
    }
  }

  fn add(&mut self, deed: Deed) {
    self.done.push(deed);
    self.undone.clear();
    if self.done.len() > MOST {
      self.done.remove(0);
    }
  }

  fn take(&mut self, way: Way) -> Option<Deed> {
    if self.under.is_some() {
      return None;
    }
    let deed = self.of(way).pop()?;
    self.under = Some((way, deed.clone()));
    Some(deed)
  }

  /// What was taken is over: `steps` is what it did, to be taken back the
  /// other way.
  fn over(&mut self, steps: Vec<Step>, stay: usize, end: End) {
    let Some((way, deed)) = self.under.take() else {
      return;
    };
    let other = match way {
      Way::Back => Way::Again,
      Way::Again => Way::Back,
    };
    if !steps.is_empty() {
      let what = deed.what;
      self.of(other).push(Deed { what, steps, stay });
    } else if end == End::Untouched {
      self.of(way).push(deed);
    }
  }
}

/// What was moved twice, as when names were swapped, was moved once.
fn merged(steps: Vec<Step>) -> Vec<Step> {
  let mut out: Vec<Step> = Vec::new();
  // Where the latest move to a place is in `out`.
  let mut came: HashMap<PathBuf, usize> = HashMap::new();
  for step in steps {
    let Step::Moved { from, to } = step else {
      out.push(step);
      continue;
    };
    let at = came.remove(&from).unwrap_or(out.len());
    came.insert(to.clone(), at);
    match out.get_mut(at) {
      Some(Step::Moved { to: was, .. }) => *was = to,
      _ => out.push(Step::Moved { from, to }),
    }
  }
  out.retain(|s| !matches!(s, Step::Moved { from, to } if from == to));
  out
}

/// How a job ended that did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
  /// It was called off, or didn't start: it can still be tried.
  Untouched,
  Failed,
}

static PAST: Mutex<Option<Past>> = Mutex::new(None);

fn with<R>(act: impl FnOnce(&mut Past) -> R) -> R {
  let mut past = PAST.lock().unwrap_or_else(PoisonError::into_inner);
  act(past.get_or_insert_default())
}

/// A job is over, and did this. What was taken back before can't be done
/// again after another one.
pub(crate) fn did(job: &Job, steps: Vec<Step>, stay: usize, end: End) {
  let steps = merged(steps);
  if matches!(job, Job::Undo(_)) {
    with(|p| p.over(steps, stay, end));
  } else if let Some(deed) = Deed::of(job, steps, stay) {
    with(|p| p.add(deed));
  }
}

/// The latest, to be taken back or done again with a [`Job::Undo`], which
/// has to be started then. None if there is nothing, or one is under way.
#[must_use]
pub fn take(way: Way) -> Option<Deed> {
  with(|p| p.take(way))
}

/// What [`take`] would give, in the user's words.
#[must_use]
pub fn next(way: Way) -> Option<&'static str> {
  with(|p| {
    let free = p.under.is_none();
    p.of(way).last().filter(|_| free).map(|d| d.what)
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_name_in_between_is_forgotten() {
    let swap = vec![
      moved("/3", "/4"),
      moved("/1", "/~1"),
      moved("/2", "/~2"),
      moved("/~1", "/2"),
      moved("/~2", "/1"),
      moved("/5", "/~5"),
      moved("/~5", "/5"),
    ];
    let once = [moved("/3", "/4"), moved("/1", "/2"), moved("/2", "/1")];
    assert_eq!(merged(swap), once);
  }

  fn moved(from: &str, to: &str) -> Step {
    Step::Moved {
      from: from.into(),
      to: to.into(),
    }
  }

  #[test]
  fn a_deed_is_called_what_the_user_did() {
    let of = |job: Job, steps: Vec<Step>| Deed::of(&job, steps, 0).map(|d| d.what);
    let paste = || Job::Paste("/b".into());
    assert_eq!(of(paste(), vec![moved("/a/x", "/b/x")]), Some("move"));
    assert_eq!(of(paste(), vec![Step::Made("/b/x".into())]), Some("copy"));
    let rename = Job::Rename {
      path: "/a/x".into(),
      name: "y".into(),
    };
    assert_eq!(of(rename, vec![moved("/a/x", "/a/y")]), Some("rename"));
    assert_eq!(of(paste(), Vec::new()), None, "nothing to take back");
  }

  #[test]
  fn it_goes_back_and_forth() {
    let mut past = Past::default();
    let deed = |n: usize| Deed {
      what: "move",
      steps: vec![moved("/a", &format!("/{n}"))],
      stay: 0,
    };
    past.add(deed(1));
    past.add(deed(2));
    assert_eq!(past.take(Way::Again), None);
    assert_eq!(past.take(Way::Back), Some(deed(2)));
    assert_eq!(past.take(Way::Back), None, "one at a time");
    past.over(vec![moved("/2", "/a")], 0, End::Untouched);
    let again = past.take(Way::Again).expect("it can be done again");
    assert_eq!(again.steps, [moved("/2", "/a")]);
    past.over(deed(2).steps, 0, End::Untouched);
    assert_eq!(past.take(Way::Back), Some(deed(2)));
    past.over(Vec::new(), 0, End::Untouched);
    assert_eq!(past.take(Way::Back), Some(deed(2)), "it was called off");
    past.over(Vec::new(), 0, End::Failed);
    assert_eq!(past.take(Way::Again), None, "there is nothing to go to");
    assert_eq!(past.take(Way::Back), Some(deed(1)));
    past.over(vec![moved("/1", "/a")], 0, End::Untouched);
    past.add(deed(3));
    assert_eq!(past.take(Way::Again), None, "something else was done");
    for n in 0..MOST + 5 {
      past.add(deed(n));
    }
    assert_eq!(past.done.len(), MOST);
  }
}
