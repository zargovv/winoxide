//! Explorer's model. Nothing here touches the window, and whatever may wait
//! for a disk or another program runs on a thread or in a process of its own
//! (see `docs/decisions.md`).

pub mod about;
pub mod folder;
pub mod format;
pub mod groups;
pub mod helper;
pub mod job;
pub mod looks;
pub mod names;
pub mod order;
pub mod path;
pub mod pins;
pub mod selection;
pub mod session;
pub mod state;
pub mod sys;
pub mod views;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::SystemTime;

/// A file or folder, as its folder lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  pub name: OsString,
  /// The name as text, for showing and searching.
  pub label: String,
  pub folder: bool,
  pub size: u64,
  pub modified: Option<SystemTime>,
  pub hidden: bool,
}

impl Entry {
  /// The extension in lower case, empty without one.
  #[must_use]
  pub fn extension(&self) -> String {
    std::path::Path::new(&self.label)
      .extension()
      .map(|e| e.to_string_lossy().to_lowercase())
      .unwrap_or_default()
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
