//! Finding files by a few letters, wherever they are in some folders. What
//! has been looked at is remembered as long as the [`Finder`] is there, so
//! that each further letter takes no time.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender, TryRecvError};

use crate::search::Query;
use crate::{folder, sys};

/// So many are told of, the best first.
const TOLD: usize = 12;
/// How often it tells of more while it looks.
const EVERY: Duration = Duration::from_millis(120);
/// More names than that aren't remembered, nor looked for.
const MOST: usize = 400_000;
/// Full of what programs keep for themselves, which nobody looks for by name.
/// So are folders that begin with a dot.
const HEAPS: [&str; 3] = ["AppData", "node_modules", "__pycache__"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
  pub path: PathBuf,
  pub folder: bool,
}

#[derive(Debug)]
pub struct Answer {
  /// What was asked.
  pub typed: String,
  pub found: Vec<Hit>,
}

pub struct Finder {
  asks: Sender<String>,
  answers: Receiver<Answer>,
}

impl Finder {
  /// `roots` is asked on a thread of its own. Nothing is looked at before the
  /// first question.
  #[must_use]
  pub fn new(roots: impl FnOnce() -> Vec<PathBuf> + Send + 'static) -> Self {
    let (asks, asked) = async_channel::unbounded();
    let (tell, answers) = async_channel::bounded(1);
    std::thread::spawn(move || {
      if let Ok(typed) = asked.recv_blocking() {
        Looking::new(roots(), typed).go(&asked, &tell);
      }
    });
    Self { asks, answers }
  }

  /// Only the last question is answered.
  pub fn ask(&self, typed: &str) {
    let _ = self.asks.try_send(typed.into());
  }

  /// Each says all that was found for its question so far.
  #[must_use]
  pub fn answers(&self) -> Receiver<Answer> {
    self.answers.clone()
  }
}

/// The user's own folders, wherever they are.
#[must_use]
pub fn homes() -> Vec<PathBuf> {
  apart(sys::places().into_iter().map(|p| p.path))
}

/// Without those that are within another.
fn apart(all: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
  let mut out: Vec<PathBuf> = Vec::new();
  for path in all {
    if !out.iter().any(|o| path.starts_with(o)) {
      out.retain(|o| !o.starts_with(&path));
      out.push(path);
    }
  }
  out
}

struct Name {
  /// Its folder, in `folders`.
  within: usize,
  label: Box<str>,
  folder: bool,
}

struct Looking {
  ahead: VecDeque<PathBuf>,
  folders: Vec<PathBuf>,
  names: Vec<Name>,
  typed: String,
  query: Query,
  /// How well each fits, less is better, and which it is.
  best: Vec<(u32, usize)>,
}

impl Looking {
  fn new(roots: Vec<PathBuf>, typed: String) -> Self {
    Self {
      ahead: roots.into(),
      folders: Vec::new(),
      names: Vec::new(),
      query: Query::new(&typed),
      typed,
      best: Vec::new(),
    }
  }

  fn go(mut self, asked: &Receiver<String>, tell: &Sender<Answer>) {
    let (mut news, mut told) = (false, Instant::now());
    loop {
      // Once it has seen everything there is only waiting.
      let over = self.ahead.is_empty();
      if news && (over || told.elapsed() >= EVERY) {
        if tell.send_blocking(self.answer()).is_err() {
          return;
        }
        (news, told) = (false, Instant::now());
      }
      let mut ask = None;
      if over {
        match asked.recv_blocking() {
          Ok(typed) => ask = Some(typed),
          Err(_) => return,
        }
      }
      loop {
        match asked.try_recv() {
          Ok(typed) => ask = Some(typed),
          Err(TryRecvError::Empty) => break,
          Err(TryRecvError::Closed) => return,
        }
      }
      if let Some(typed) = ask {
        self.asked(typed);
        news = true;
        // Not to wait for the next time.
        told = told.checked_sub(EVERY).unwrap_or(told);
      } else if let Some(next) = self.ahead.pop_front() {
        // It is told when there is something, and when that was all.
        news |= self.look(next) || self.ahead.is_empty();
      }
    }
  }

  fn answer(&self) -> Answer {
    let found = self.best.iter().map(|(_, at)| {
      let name = &self.names[*at];
      Hit {
        path: self.folders[name.within].join(&*name.label),
        folder: name.folder,
      }
    });
    Answer {
      typed: self.typed.clone(),
      found: found.collect(),
    }
  }

  fn asked(&mut self, typed: String) {
    self.query = Query::new(&typed);
    self.typed = typed;
    self.best.clear();
    for at in 0..self.names.len() {
      self.consider(at);
    }
  }

  /// Whether it is among the best now. Of two that fit as well, the one seen
  /// first stays first: it is nearer.
  fn consider(&mut self, at: usize) -> bool {
    let Some(rank) = fits(&self.names[at].label, &self.query, &self.typed) else {
      return false;
    };
    let place = self.best.partition_point(|(r, _)| *r <= rank);
    if place >= TOLD {
      return false;
    }
    self.best.insert(place, (rank, at));
    self.best.truncate(TOLD);
    true
  }

  /// Reads one folder. Whether it had something of the best.
  fn look(&mut self, at: PathBuf) -> bool {
    let Ok(entries) = folder::read_below(&at) else {
      return false;
    };
    let within = self.folders.len();
    let mut new = false;
    let heap = |name: &str| name.starts_with('.') || HEAPS.contains(&name);
    for (e, enters) in entries.into_iter().filter(|(e, _)| !e.hidden) {
      if enters && !heap(&e.label) {
        self.ahead.push_back(at.join(&e.name));
      }
      self.names.push(Name {
        within,
        label: e.label.into(),
        folder: e.folder,
      });
      new |= self.consider(self.names.len() - 1);
    }
    self.folders.push(at);
    if self.names.len() >= MOST {
      self.ahead.clear();
    }
    new
  }
}

/// How well a name fits, less is better. None: it doesn't.
fn fits(label: &str, query: &Query, typed: &str) -> Option<u32> {
  if query.is_empty() || !query.takes(label) {
    return None;
  }
  let (label, typed) = (label.to_lowercase(), typed.trim().to_lowercase());
  let stem = label.rsplit_once('.').map_or(label.as_str(), |(s, _)| s);
  let mut words = label.split(|c: char| !c.is_alphanumeric());
  Some(if label == typed || stem == typed {
    0
  } else if label.starts_with(&typed) {
    1
  } else if words.any(|w| w.starts_with(&typed)) {
    2
  } else {
    3
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_question_is_answered_with_the_best() {
    let dir = std::env::temp_dir().join(format!("winoxide-finder-{}", std::process::id()));
    let put = |at: &str| {
      let file = dir.join(at);
      std::fs::create_dir_all(file.parent().expect("it is in a folder")).expect("makes a folder");
      std::fs::write(file, b"1").expect("writes a file");
    };
    for at in [
      "my plan.txt",
      "a/planet.png",
      "a/b/plan.md",
      "airplane.txt",
      "node_modules/plan.js",
    ] {
      put(at);
    }
    let roots = dir.clone();
    let finder = Finder::new(move || vec![roots]);
    let answers = finder.answers();
    let last = |typed: &str, count: usize| {
      finder.ask(typed);
      let mut found = Vec::new();
      while let Ok(answer) = answers.recv_blocking() {
        if answer.typed == typed {
          found = answer.found;
        }
        if found.len() >= count {
          break;
        }
      }
      let name = |h: &Hit| h.path.file_name().map(|n| n.to_string_lossy().into_owned());
      found.iter().filter_map(name).collect::<Vec<_>>()
    };
    let all = last("plan", 4);
    assert_eq!(
      all,
      ["plan.md", "planet.png", "my plan.txt", "airplane.txt"]
    );
    // From what is known, without reading anything again.
    std::fs::remove_dir_all(&dir).expect("cleans up");
    assert_eq!(last("planet", 1), ["planet.png"]);
    assert_eq!(last("b", 1), ["b"], "folders too");
  }

  #[test]
  fn no_folder_is_looked_through_twice() {
    let paths = ["/u/docs", "/u", "/u/pictures", "/other"].map(PathBuf::from);
    let left = apart(paths.into_iter());
    assert_eq!(left, ["/u", "/other"].map(PathBuf::from));
  }
}
