//! Deleting: to the Recycle Bin, or for good, which is asked about.

use std::path::PathBuf;

use files_core::job::Job;
use gpui::{Context, SharedString, Window};
use look::{AskHost, Asked, Question, Tone};

use crate::app::{Explorer, names};
use crate::drag::describe;

/// So many are named in the question.
const NAMED: usize = 3;

/// What the question says about these.
fn about(names: &[String]) -> (SharedString, Vec<SharedString>) {
  let title = match names {
    [one] => format!("Delete “{one}” permanently?"),
    many => format!("Delete {} items permanently?", many.len()),
  };
  let mut words = Vec::new();
  if names.len() > 1 {
    let mut list = names[..names.len().min(NAMED)].join(", ");
    if names.len() > NAMED {
      list = format!("{list} and {} more", names.len() - NAMED);
    }
    words.push(list.into());
  }
  words.push("This skips the Recycle Bin and can't be undone.".into());
  (title.into(), words)
}

impl Explorer {
  /// To the Recycle Bin.
  pub fn recycle(&mut self, cx: &mut Context<Self>) {
    if !self.paths.is_empty() {
      self.mark_place();
      self.start(Job::Recycle(self.paths.to_vec()), cx);
    }
  }

  /// The keyboard goes on beside what is about to go.
  fn mark_place(&mut self) {
    let entries = self.entries.clone();
    self.picked.will_go(&names(&entries, &self.shown));
  }

  /// Asks whether what is selected is to be gone for good. The answer is about
  /// just these files, whatever is selected by then.
  pub fn ask_erase(&mut self, cx: &mut Context<Self>) {
    if self.paths.is_empty() {
      return;
    }
    let paths = self.paths.to_vec();
    let names: Vec<String> = paths
      .iter()
      .map(|p| describe(std::slice::from_ref(p)))
      .collect();
    let (title, words) = about(&names);
    self.asked.ask(Question {
      glyph: "trash",
      title,
      words,
      yes: "Delete permanently",
      act: paths,
      other: None,
      tone: Tone::Danger,
    });
    cx.notify();
  }
}

impl AskHost for Explorer {
  type Answer = Vec<PathBuf>;

  fn asked(&mut self) -> &mut Asked<Vec<PathBuf>> {
    &mut self.asked
  }

  fn agreed(&mut self, paths: Vec<PathBuf>, _: &mut Window, cx: &mut Context<Self>) {
    if paths == *self.paths {
      self.mark_place();
    }
    self.start(Job::Erase(paths), cx);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_question_says_what_it_is_about() {
    let names = |n: usize| (0..n).map(|i| format!("{i}.txt")).collect::<Vec<_>>();
    let (title, words) = about(&names(1));
    assert_eq!(title, "Delete “0.txt” permanently?");
    assert_eq!(words.len(), 1);
    let (title, words) = about(&names(3));
    assert_eq!(title, "Delete 3 items permanently?");
    assert_eq!(words[0], "0.txt, 1.txt, 2.txt");
    let (_, words) = about(&names(12));
    assert_eq!(words[0], "0.txt, 1.txt, 2.txt and 9 more");
  }
}
