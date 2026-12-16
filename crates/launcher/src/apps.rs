//! The apps there are to start, and where they are.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
  Explorer,
  Tasks,
}

impl App {
  pub const ALL: [Self; 2] = [Self::Explorer, Self::Tasks];

  pub fn label(self) -> &'static str {
    match self {
      Self::Explorer => "Explorer",
      Self::Tasks => "Task Manager",
    }
  }

  /// How the titles of its windows end.
  #[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "used on Windows only")
  )]
  pub fn title(self) -> &'static str {
    match self {
      Self::Explorer => "Winoxide Explorer",
      Self::Tasks => "Winoxide Task Manager",
    }
  }

  /// Its program, which is kept beside ours and named like it:
  /// `winoxide-launcher.exe` starts `winoxide-files.exe`.
  pub fn beside(self, ours: &Path) -> Option<PathBuf> {
    let part = match self {
      Self::Explorer => "files",
      Self::Tasks => "tasks",
    };
    let name = ours.file_name()?.to_str()?;
    let named = name.replace("launcher", part);
    (named != name).then(|| ours.with_file_name(named))
  }
}

/// An app as it is right now.
pub struct Found {
  pub app: App,
  /// Its program, if it is there.
  pub program: Option<PathBuf>,
  pub open: bool,
  pub icon: Option<icons::Icon>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_apps_are_beside_the_launcher() {
    let at = |ours: &str, app: App| app.beside(Path::new(ours));
    assert_eq!(
      at("/w/winoxide-launcher.exe", App::Explorer),
      Some("/w/winoxide-files.exe".into())
    );
    assert_eq!(
      at("/w/launcher.exe", App::Tasks),
      Some("/w/tasks.exe".into())
    );
    // Renamed: it must not take itself for one of them.
    assert_eq!(at("/w/tray.exe", App::Tasks), None);
  }
}
