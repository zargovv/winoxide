//! What a part of Winoxide is, and how it is run: on a thread of its own,
//! with a gpui application of its own, so that one that hangs doesn't hold up
//! the others. Nobody waits for a plugin: it is told what to do over a
//! channel, and what it can be told is data ([`Control`]).

mod control;
mod door;
mod host;
pub mod pick;
mod pulse;
mod scene;
pub mod shelf;
mod sign;
pub mod unsaved;

use gpui::{AnyWindowHandle, Task};
use lithe::Shortcut;

pub use control::{Control, Keys, Value, What};
pub use door::{Ask, At, Door, Home, Link};
pub use host::{More, Sheet, open, open_sheet};
pub use pulse::PATIENCE;
pub use scene::PartOfScreen;
pub use sign::{Shown, Sign};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  /// Has windows, and runs while they are open.
  App,
  /// Runs while it is switched on.
  Background,
}

/// What Winoxide knows of a plugin without starting it.
#[derive(Clone, Copy)]
pub struct About {
  /// On the command line, and in what is remembered.
  pub id: &'static str,
  pub name: &'static str,
  pub kind: Kind,
  /// The number of its icon in our program.
  pub icon: u16,
  /// It is a tool, with a button at the top of Winoxide's menu and this glyph
  /// on it. An app is opened there. In the background, it is what its first
  /// control does; it has no switch of its own, and always runs.
  pub tool: Option<&'static str>,
  pub windows: Windows,
}

/// How an app's windows are.
#[derive(Clone, Copy, Default)]
pub struct Windows {
  pub title: &'static str,
  /// Their place in the taskbar.
  pub taskbar: &'static str,
  pub glyphs: lithe::assets::Files,
  pub smallest: (f32, f32),
  /// What opening one more is called, if there can be several.
  pub another: Option<&'static str>,
}

impl About {
  #[must_use]
  pub fn app(id: &'static str, name: &'static str, icon: u16, windows: Windows) -> Self {
    Self {
      id,
      name,
      kind: Kind::App,
      icon,
      tool: None,
      windows,
    }
  }

  #[must_use]
  pub fn background(id: &'static str, name: &'static str, icon: u16) -> Self {
    Self {
      id,
      name,
      kind: Kind::Background,
      icon,
      tool: None,
      windows: Windows::default(),
    }
  }

  #[must_use]
  pub fn tool(self, glyph: &'static str) -> Self {
    Self {
      tool: Some(glyph),
      ..self
    }
  }
}

pub type Opening = Task<gpui::Result<AnyWindowHandle>>;

/// A part of Winoxide.
pub trait Plugin: Sync {
  fn about(&self) -> About;

  /// What the user can do with it from outside, as it is now. Never called
  /// on a window's thread, nor on the plugin's: it may read a file, but not
  /// wait for the plugin. Which ones there are doesn't change.
  fn controls(&self) -> Vec<Control> {
    Vec::new()
  }

  /// Remembers what the user did with a control. Called as
  /// [`controls`](Self::controls) is, whether the plugin runs or not; if it
  /// does, its thread is told next.
  ///
  /// # Errors
  /// In words for the user.
  fn set(&self, _control: &'static str, _value: Value) -> Result<(), String> {
    Ok(())
  }

  /// Its shortcuts that work from anywhere, as they are now. Called as
  /// [`controls`](Self::controls) is.
  fn keys(&self) -> Vec<Keys> {
    Vec::new()
  }

  /// Remembers a shortcut the user chose. Called as [`set`](Self::set) is; if
  /// the plugin runs, its thread hears the shortcut's id next, with
  /// [`Value::Done`].
  ///
  /// # Errors
  /// In words for the user.
  fn assign(&self, _keys: &'static str, _to: &Shortcut) -> Result<(), String> {
    Ok(())
  }

  /// An app: opens a window, on the app's own thread.
  fn window(&self, _at: Option<At>, _more: &More, _cx: &mut gpui::App) -> Opening {
    Task::ready(Err(
      std::io::Error::from(std::io::ErrorKind::Unsupported).into(),
    ))
  }

  /// An app: the user did something with a control. On the app's own thread.
  fn told(&self, _control: &'static str, _value: Value, _cx: &mut gpui::App) {}

  /// A background plugin: its life, on the thread it was given, until
  /// [`Link::next`] says that it is over.
  fn run(&self, _link: Link) {}
}
