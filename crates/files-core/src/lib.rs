//! Explorer's model. Nothing here touches the window, and whatever may wait
//! for a disk or another program runs on a thread or in a process of its own
//! (see `docs/decisions.md`).

pub mod about;
pub mod finder;
pub mod folder;
pub mod format;
pub mod groups;
pub mod helper;
pub mod job;
pub mod looks;
pub mod names;
pub mod order;
pub mod past;
pub mod path;
pub mod pins;
pub mod renames;
pub mod search;
pub mod selection;
pub mod session;
pub mod state;
pub mod sys;
pub mod views;

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A file or folder, as its folder lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  /// The way to it from the folder it is shown in: its name, unless it was
  /// found further down.
  pub name: OsString,
  /// Its own name as text, for showing and searching.
  pub label: String,
  pub folder: bool,
  pub size: u64,
  pub modified: Option<SystemTime>,
  pub hidden: bool,
}

impl Entry {
  /// What tells it from all others in the list.
  #[must_use]
  pub fn key(&self) -> Cow<'_, str> {
    self.name.to_string_lossy()
  }

  /// The folder within the one shown that it was found in.
  #[must_use]
  pub fn place(&self) -> Option<Cow<'_, str>> {
    let folder = Path::new(&self.name).parent()?;
    let folder = folder.to_string_lossy();
    (!folder.is_empty()).then_some(folder)
  }

  /// The extension in lower case, empty without one.
  #[must_use]
  pub fn extension(&self) -> String {
    std::path::Path::new(&self.label)
      .extension()
      .map(|e| e.to_string_lossy().to_lowercase())
      .unwrap_or_default()
  }

  /// Whether it is a program in TypeScript. Its files end like those of
  /// recorded television, which are large and made of packets of one size.
  #[must_use]
  pub fn is_typescript(&self) -> bool {
    const PACKET: u64 = 188;
    let whole = self.size >= 64 << 10 && self.size.is_multiple_of(PACKET);
    let film = whole || self.size >= 8 << 20;
    !self.folder && !film && self.extension() == "ts"
  }
}

/// Where the sidebar can take you.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
  pub name: String,
  pub path: PathBuf,
}

/// A disk, as far as it has answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
  /// Such as `C:\`.
  pub root: PathBuf,
  pub label: String,
  pub network: bool,
  /// Total and free bytes, once known.
  pub space: Option<(u64, u64)>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_program_is_not_taken_for_a_video() {
    let is = |name: &str, size: u64| {
      let entry = Entry {
        name: name.into(),
        label: name.into(),
        folder: false,
        size,
        modified: None,
        hidden: false,
      };
      entry.is_typescript()
    };
    assert!(is("app.ts", 1880) && is("App.TS", 90_000));
    assert!(!is("news.ts", 188 * 4000) && !is("half a film.ts", 50_000_001));
    assert!(!is("a.mp4", 100) && !is("a.tsx", 100));
  }
}
