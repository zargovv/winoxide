//! Taking back what was done to files, and doing it again. What that was is
//! remembered in `files_core::past`, for all windows together.

use files_core::job::Job;
use files_core::past::{self, Step, Way};
use gpui::Context;

use crate::app::Explorer;
use crate::drag::describe;

/// `the move of 3 items`.
fn about(what: &str, steps: &[Step]) -> String {
  let places: Vec<_> = steps.iter().map(|s| s.place().to_path_buf()).collect();
  format!("the {what} of {}", describe(&places))
}

/// How the user is told: what, and how much of it can't be undone.
fn told(what: &str, (_, stay): (usize, usize)) -> String {
  match stay {
    0 => what.to_string(),
    1 => format!("{what}. One item stays: it replaced another"),
    n => format!("{what}. {n} items stay: they replaced others"),
  }
}

/// What the menu calls it.
pub fn label(way: Way) -> Option<String> {
  let verb = match way {
    Way::Back => "Undo",
    Way::Again => "Redo",
  };
  past::next(way).map(|what| format!("{verb} {what}"))
}

impl Explorer {
  pub fn go_through(&mut self, way: Way, cx: &mut Context<Self>) {
    if self.undoing.is_some() {
      return;
    }
    let Some(deed) = past::take(way) else {
      let none = match way {
        Way::Back => "Nothing to undo",
        Way::Again => "Nothing to redo",
      };
      return self.tell(none, cx);
    };
    let verb = match way {
      Way::Back => "Undid",
      Way::Again => "Redid",
    };
    let what = format!("{verb} {}", about(deed.what, &deed.steps));
    self.undoing = Some(told(&what, (0, deed.stay)));
    // It is seen where it was, if that is here.
    let one = match deed.steps.as_slice() {
      [step] => step.place(),
      _ => std::path::Path::new(""),
    };
    if one.parent() == Some(&self.path) {
      let name = one.file_name().map(Into::into);
      self.expected = name.map(|name| (name, false));
    }
    self.start(Job::Undo(deed.steps), cx);
  }

  /// It is over, and that much of it was done.
  pub fn undone(&mut self, did: (usize, usize), cx: &mut Context<Self>) {
    let Some(what) = self.undoing.take() else {
      return;
    };
    // Called off in Windows' own dialog.
    if did.0 > 0 {
      self.tell(what, cx);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_user_is_told_what_was_undone() {
    let step = |n: usize| Step::Made(format!("/a/{n}.txt").into());
    assert_eq!(about("copy", &[step(1)]), "the copy of 1.txt");
    assert_eq!(about("copy", &[step(1), step(2)]), "the copy of 2 items");
    assert_eq!(told("Undid it", (0, 0)), "Undid it");
    let some = told("Undid it", (0, 2));
    assert_eq!(some, "Undid it. 2 items stay: they replaced others");
  }
}
