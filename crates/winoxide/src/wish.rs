//! What a start of the program is for, and how a second start hands it to
//! the first.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::apps::App;

/// Given when Windows starts us, which is no reason to say anything.
pub const AT_STARTUP: &str = "--startup";
/// Given by the guard after a crash.
pub const AGAIN: &str = "--again";
/// Given by a run that the user had restarted, with its process: it still has
/// to end.
pub const AFTER: &str = "--after";
/// Given by the guard after two crashes in a row: without what runs in the
/// background.
pub const BARE: &str = "--bare";
const OPEN: &str = "--open";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
  /// Started by hand: the menu, if we run already.
  Menu,
  /// Started by Windows.
  Quiet,
  /// Started by the guard.
  Again,
  /// Started by the guard for the second time.
  Bare,
  /// Started by the run before, once that process has ended.
  After(u32),
  Open(App, Option<PathBuf>),
}

impl Wish {
  /// `--open explorer [folder]`, `--open viewer [file]`, or just a folder.
  pub fn of(args: &[OsString]) -> Self {
    let folder = |a: Option<&OsString>| a.map(PathBuf::from).filter(|p| p.is_absolute());
    let Some(first) = args.first() else {
      return Self::Menu;
    };
    if first == AT_STARTUP {
      return Self::Quiet;
    }
    if first == AGAIN {
      return Self::Again;
    }
    if first == BARE {
      return Self::Bare;
    }
    if first == AFTER {
      let process = args.get(1).and_then(|a| a.to_str()?.parse().ok());
      return process.map_or(Self::Quiet, Self::After);
    }
    if first == OPEN {
      let app = args.get(1).and_then(|a| a.to_str()).and_then(App::of_id);
      return app.map_or(Self::Menu, |app| Self::Open(app, folder(args.get(2))));
    }
    folder(args.first()).map_or(Self::Menu, |at| Self::Open(App::Explorer, Some(at)))
  }

  /// As arguments again, for the run that is there. None if it is not to be
  /// troubled.
  pub fn args(&self) -> Option<Vec<OsString>> {
    Some(match self {
      Self::Menu => Vec::new(),
      Self::Quiet | Self::Again | Self::Bare | Self::After(_) => return None,
      Self::Open(app, at) => {
        let id = OsString::from(app.id());
        let at = at.as_deref().map(Path::as_os_str).map(OsStr::to_owned);
        [OPEN.into(), id].into_iter().chain(at).collect()
      }
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn of(args: &[&str]) -> Wish {
    Wish::of(&args.iter().map(OsString::from).collect::<Vec<_>>())
  }

  #[test]
  fn a_start_says_what_it_is_for() {
    let at = if cfg!(windows) { r"C:\a b" } else { "/a b" };
    let there = Wish::Open(App::Explorer, Some(at.into()));
    assert_eq!(of(&[]), Wish::Menu);
    assert_eq!(of(&["--startup"]), Wish::Quiet);
    assert_eq!(of(&["--bare"]), Wish::Bare);
    assert_eq!(of(&["--after", "12"]), Wish::After(12));
    assert_eq!(of(&["--open", "tasks"]), Wish::Open(App::Tasks, None));
    assert_eq!(of(&["--open", "explorer", at]), there);
    assert_eq!(of(&[at]), there);
    let seen = Wish::Open(App::Viewer, Some(at.into()));
    assert_eq!(of(&["--open", "viewer", at]), seen);
    assert_eq!(of(&["--open", "nothing"]), Wish::Menu);
    assert_eq!(of(&["relative"]), Wish::Menu);
  }

  #[test]
  fn it_survives_being_handed_on() {
    let at = if cfg!(windows) { r"C:\a b" } else { "/a b" };
    for wish in [
      Wish::Menu,
      Wish::Open(App::Tasks, None),
      Wish::Open(App::Explorer, Some(at.into())),
    ] {
      assert_eq!(Wish::of(&wish.args().expect("handed on")), wish);
    }
    assert_eq!(Wish::Quiet.args(), None);
  }
}
