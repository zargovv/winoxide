//! The plugins Winoxide has, and the way to each.

use std::path::PathBuf;

use plugin::{Ask, Control, Door, Kind, Plugin, Value};
use settings::Settings;

/// Which background plugins are switched on.
static SETTINGS: Settings = Settings::new("winoxide.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
  Explorer,
  Tasks,
}

impl App {
  pub const ALL: [Self; 2] = [Self::Explorer, Self::Tasks];

  fn plugin(self) -> &'static dyn Plugin {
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

/// The ways to the plugins, in the order of [`App::ALL`].
pub struct Doors([Door; 2]);

impl Doors {
  pub fn new() -> Self {
    Self(App::ALL.map(|a| Door::new(a.plugin())))
  }

  fn of(&self, app: App) -> &Door {
    &self.0[app as usize]
  }

  /// Opens the app, or brings it forward. Returns at once.
  pub fn ask(&self, app: App, at: Option<PathBuf>, another: bool) -> Result<(), String> {
    let asked = self.of(app).ask(Ask { at, another });
    asked.map_err(|e| e.to_string())
  }

  /// Asks all of them for a sign of life; [`stuck`](Self::stuck) tells who
  /// gave none, once they had the time.
  pub fn ping(&self) {
    self.0.iter().for_each(Door::ping);
  }

  pub fn stuck(&self) -> Vec<App> {
    let all = App::ALL.into_iter();
    all.filter(|a| self.of(*a).is_stuck()).collect()
  }

  /// Does what the user asked for, and remembers it. Waits for the disk.
  pub fn change(&self, change: Change) -> Result<(), String> {
    match change {
      Change::Set(app, control, value) => self.of(app).set(control, value),
      Change::Switch(app, on) => {
        let door = self.of(app);
        door.switch(on).map_err(|e| e.to_string())?;
        let kept = SETTINGS.turn(app.id(), || on);
        kept.map_err(|e| format!("Not remembered for next time: {e}"))
      }
    }
  }

  /// Starts what was left switched on. Waits for the disk.
  pub fn wake(&self) -> Vec<(App, String)> {
    let all = App::ALL.into_iter().filter(|a| {
      let about = a.plugin().about();
      about.kind == Kind::Background && SETTINGS.is_on(about.id)
    });
    let started = all.map(|a| (a, self.of(a).switch(true)));
    started
      .filter_map(|(a, done)| Some((a, done.err()?.to_string())))
      .collect()
  }

  /// All there is to say of each. Waits for the disk.
  pub fn found(&self) -> Vec<Found> {
    let all = App::ALL.into_iter();
    let found = all.map(|app| {
      let (door, about) = (self.of(app), app.plugin().about());
      Found {
        app,
        kind: about.kind,
        another: about.windows.another,
        at_work: door.is_at_work(),
        stuck: door.is_stuck(),
        icon: icons::ours(about.icon),
        controls: door.controls(),
      }
    });
    found.collect()
  }
}

/// What the user does in the menu that lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
  Set(App, &'static str, Value),
  /// A background plugin, on or off.
  Switch(App, bool),
}

impl Change {
  pub fn app(self) -> App {
    match self {
      Self::Set(app, ..) | Self::Switch(app, _) => app,
    }
  }
}

/// A plugin as it is right now.
pub struct Found {
  pub app: App,
  pub kind: Kind,
  /// What one more window is called, if there can be several.
  pub another: Option<&'static str>,
  /// It has a window, or runs in the background.
  pub at_work: bool,
  pub stuck: bool,
  pub icon: Option<icons::Icon>,
  pub controls: Vec<Control>,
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
