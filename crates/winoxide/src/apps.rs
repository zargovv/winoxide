//! The apps Winoxide has, and the way to each.

use std::path::PathBuf;

use plugin::{Ask, Door};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
  Explorer,
  Tasks,
}

impl App {
  pub const ALL: [Self; 2] = [Self::Explorer, Self::Tasks];

  fn plugin(self) -> &'static dyn plugin::App {
    match self {
      Self::Explorer => &files::Explorer,
      Self::Tasks => &tasks::TaskManager,
    }
  }

  pub fn label(self) -> &'static str {
    self.plugin().about().name
  }

  pub fn id(self) -> &'static str {
    self.plugin().about().id
  }

  pub fn of_id(id: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|a| a.id() == id)
  }
}

/// The ways to the apps, in the order of [`App::ALL`].
pub struct Doors([Door; 2]);

impl Doors {
  pub fn new() -> Self {
    Self(App::ALL.map(|a| Door::new(a.plugin())))
  }

  fn of(&self, app: App) -> &Door {
    &self.0[app as usize]
  }

  pub fn is_open(&self, app: App) -> bool {
    self.of(app).is_open()
  }

  /// Opens the app, or brings it forward. Returns at once.
  pub fn ask(&self, app: App, at: Option<PathBuf>, another: bool) -> Result<(), String> {
    self
      .of(app)
      .ask(Ask { at, another })
      .map_err(|e| e.to_string())
  }
}

/// An app as it is right now.
pub struct Found {
  pub app: App,
  pub open: bool,
  pub icon: Option<icons::Icon>,
}

/// The apps' pictures, read from our own file: not on a window's thread.
pub fn pictures() -> [Option<icons::Icon>; 2] {
  App::ALL.map(|a| icons::ours(a.plugin().about().icon))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_app_has_its_own_door_icon_and_place() {
    let doors = Doors::new();
    let mut icons = vec![1];
    for app in App::ALL {
      let about = app.plugin().about();
      assert_eq!(App::of_id(about.id), Some(app));
      assert_eq!(doors.of(app).about().id, about.id);
      assert!(!icons.contains(&about.icon), "1 is Winoxide's own");
      icons.push(about.icon);
    }
    assert_eq!(App::of_id("nothing"), None);
  }
}
