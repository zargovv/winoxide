//! Finding files by their names, also in the folders within a folder.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use crate::order::{self, Sort};
use crate::{Entry, folder};

/// What was typed: every word has to be in a name, in any order. A word with
/// `*` or `?` stands for a whole name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
  words: Vec<String>,
}

impl Query {
  #[must_use]
  pub fn new(typed: &str) -> Self {
    let words = typed.split_whitespace().map(str::to_lowercase);
    Self {
      words: words.collect(),
    }
  }

  /// Nothing was typed: everything is wanted.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.words.is_empty()
  }

  #[must_use]
  pub fn takes(&self, name: &str) -> bool {
    if self.is_empty() {
      return true;
    }
    let name = name.to_lowercase();
    self.words.iter().all(|word| {
      if word.contains(['*', '?']) {
        stands_for(word, &name)
      } else {
        name.contains(word.as_str())
      }
    })
  }
}

/// Whether a pattern stands for all of a name: `*` for anything, `?` for one
/// letter.
fn stands_for(pattern: &str, name: &str) -> bool {
  let (pattern, name): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
  let (mut p, mut n) = (0, 0);
  // The last `*`, and how much of the name it stands for so far.
  let mut star: Option<(usize, usize)> = None;
  while n < name.len() {
    if pattern.get(p) == Some(&'*') {
      star = Some((p, n));
      p += 1;
    } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
      p += 1;
      n += 1;
    } else if let Some((at, until)) = &mut star {
      *until += 1;
      (p, n) = (*at + 1, *until);
    } else {
      return false;
    }
  }
  pattern[p..].iter().all(|c| *c == '*')
}

/// How far a search has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
  /// How many folders it has looked in.
  Looking(usize),
  /// In all of them.
  Done,
  /// It has found so much that it stopped.
  Enough,
}

#[derive(Debug)]
pub struct News {
  /// Named by their way from where the search began.
  pub found: Vec<Entry>,
  pub progress: Progress,
}

/// More isn't looked through by anybody.
pub const MOST: usize = 2000;

/// How often it tells of what it found.
const EVERY: Duration = Duration::from_millis(200);

/// Looks through the folders within `root`, the nearest first, until the
/// receiver is dropped. What is in `root` itself isn't told: it is on view.
#[must_use]
pub fn below(root: PathBuf, query: Query, hidden: bool, sort: Sort) -> Receiver<News> {
  let (tx, rx) = async_channel::bounded(1);
  std::thread::spawn(move || look(&root, &query, hidden, sort, &tx));
  rx
}

fn look(root: &Path, query: &Query, hidden: bool, sort: Sort, tx: &Sender<News>) {
  let mut ahead: VecDeque<PathBuf> = VecDeque::from([PathBuf::new()]);
  let mut found = Vec::new();
  let (mut all, mut looked) = (0, 0);
  let mut told = Instant::now();
  while let Some(at) = ahead.pop_front() {
    if tx.is_closed() {
      return;
    }
    // What can't be opened has nothing to find for this user.
    let mut entries = folder::read_below(&root.join(&at)).unwrap_or_default();
    entries.retain(|(e, _)| hidden || !e.hidden);
    let named = |e: &Entry| at.join(&e.name);
    let mut within: Vec<&(Entry, bool)> = entries.iter().filter(|(_, enters)| *enters).collect();
    within.sort_by(|(a, _), (b, _)| order::natural(&a.label, &b.label));
    ahead.extend(within.into_iter().map(|(e, _)| named(e)));
    if at.as_os_str().is_empty() {
      continue;
    }
    looked += 1;
    let fits = entries.into_iter().map(|(e, _)| e);
    let mut fits: Vec<Entry> = fits.filter(|e| query.takes(&e.label)).collect();
    order::arrange(&mut fits, sort);
    fits.truncate(MOST - all);
    all += fits.len();
    for mut e in fits {
      e.name = named(&e).into();
      found.push(e);
    }
    if all >= MOST {
      break;
    }
    if told.elapsed() >= EVERY {
      let news = News {
        found: std::mem::take(&mut found),
        progress: Progress::Looking(looked),
      };
      if tx.send_blocking(news).is_err() {
        return;
      }
      told = Instant::now();
    }
  }
  let progress = if all >= MOST {
    Progress::Enough
  } else {
    Progress::Done
  };
  let _ = tx.send_blocking(News { found, progress });
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_word_has_to_be_there() {
    let q = |typed: &str, name: &str| Query::new(typed).takes(name);
    assert!(q("", "anything"));
    assert!(q("  Note ", "my notes.txt"));
    assert!(q("2024 report", "Report of 2024.pdf"));
    assert!(!q("2024 report", "Report of 2025.pdf"));
    assert!(q("*.PDF", "a.pdf") && !q("*.pdf", "a.pdf.txt"));
    assert!(q("img_???.jpg", "IMG_001.JPG") && !q("img_???.jpg", "img_1.jpg"));
    assert!(q("*a*b*", "xxaxxbxx") && !q("*a*b", "ab c"));
    assert!(q("*.rs mod", "mod.rs") && !q("*.rs mod", "lib.rs"));
  }

  #[test]
  fn folders_within_are_looked_through_the_nearest_first() {
    let dir = std::env::temp_dir().join(format!("winoxide-search-{}", std::process::id()));
    let put = |at: &str| {
      let file = dir.join(at);
      std::fs::create_dir_all(file.parent().expect("it is in a folder")).expect("makes a folder");
      std::fs::write(file, b"1").expect("writes a file");
    };
    for at in ["note.txt", "b/deep/note.txt", "b/other.txt", "c/note 2.txt"] {
      put(at);
    }
    let news = below(dir.clone(), Query::new("note"), false, Sort::default());
    let mut found = Vec::new();
    while let Ok(n) = news.recv_blocking() {
      found.extend(n.found);
      if n.progress == Progress::Done {
        break;
      }
    }
    std::fs::remove_dir_all(&dir).expect("cleans up");
    let names: Vec<PathBuf> = found.iter().map(|e| PathBuf::from(&e.name)).collect();
    let nearest = ["c/note 2.txt", "b/deep/note.txt"].map(PathBuf::from);
    assert_eq!(names, nearest, "what is on view isn't told again");
    assert_eq!(found[1].label, "note.txt");
    let place = found[1].place().map(|p| PathBuf::from(p.into_owned()));
    assert_eq!(place, Some(PathBuf::from("b/deep")));
  }
}
