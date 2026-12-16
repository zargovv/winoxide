//! How Winoxide runs an app: on a thread of its own, with a gpui application
//! of its own, so that one that hangs doesn't hold up the others. Nobody
//! waits for an app: it is told what to do over a channel.

mod host;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};
use gpui::{AnyWindowHandle, Task};

pub use host::{Opening, open};

/// What Winoxide knows of an app without starting it.
#[derive(Clone, Copy)]
pub struct About {
  /// On the command line: `winoxide --open explorer`.
  pub id: &'static str,
  pub name: &'static str,
  /// Of its windows.
  pub title: &'static str,
  /// Its windows' place in the taskbar.
  pub taskbar: &'static str,
  /// The number of its icon in our program.
  pub icon: u16,
  pub glyphs: lithe::assets::Files,
  pub smallest: (f32, f32),
}

/// What an app is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
  /// The folder to show, for an app that shows folders.
  pub at: Option<PathBuf>,
  /// A window more, even if one is open.
  pub another: bool,
}

/// An app: it has windows, and runs while they are open.
pub trait App: Sync {
  fn about(&self) -> About;
  /// Opens a window, on the app's own thread. The app may keep the sender to
  /// ask for more of them.
  fn window(&self, at: Option<PathBuf>, more: &Sender<Ask>, cx: &mut gpui::App) -> Opening;
}

type Opened = Task<gpui::Result<AnyWindowHandle>>;

/// The way to an app. It costs nothing until the app is asked for something.
pub struct Door {
  app: &'static dyn App,
  /// To its thread, once there is one.
  asks: Mutex<Option<Sender<Ask>>>,
  windows: Arc<AtomicUsize>,
}

impl Door {
  #[must_use]
  pub fn new(app: &'static dyn App) -> Self {
    Self {
      app,
      asks: Mutex::default(),
      windows: Arc::default(),
    }
  }

  #[must_use]
  pub fn about(&self) -> About {
    self.app.about()
  }

  /// Whether it has a window.
  #[must_use]
  pub fn is_open(&self) -> bool {
    self.windows.load(Ordering::SeqCst) > 0
  }

  /// Asks for a window. Returns at once.
  ///
  /// # Errors
  /// If the app has no thread yet and gets none.
  pub fn ask(&self, ask: Ask) -> std::io::Result<()> {
    self.ask_with(ask, |asks, more| {
      let (app, windows) = (self.app, self.windows.clone());
      std::thread::Builder::new()
        .name(app.about().id.into())
        .spawn(move || host::serve(app, &asks, &more, &windows))
        .map(|_| ())
    })
  }

  fn ask_with(
    &self,
    ask: Ask,
    start: impl FnOnce(Receiver<Ask>, Sender<Ask>) -> std::io::Result<()>,
  ) -> std::io::Result<()> {
    let mut asks = self.asks.lock().unwrap_or_else(PoisonError::into_inner);
    // There is no one to hear it if the app's thread died.
    let Some(ask) = (match &*asks {
      Some(there) => there
        .try_send(ask)
        .err()
        .map(async_channel::TrySendError::into_inner),
      None => Some(ask),
    }) else {
      return Ok(());
    };
    self.windows.store(0, Ordering::SeqCst);
    let (tx, rx) = async_channel::unbounded();
    // The receiver is still here: it can't be refused.
    let _ = tx.try_send(ask);
    start(rx, tx.clone())?;
    *asks = Some(tx);
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct Nothing;
  impl App for Nothing {
    fn about(&self) -> About {
      About {
        id: "nothing",
        name: "",
        title: "",
        taskbar: "",
        icon: 1,
        glyphs: &[],
        smallest: (0.0, 0.0),
      }
    }
    fn window(&self, _: Option<PathBuf>, _: &Sender<Ask>, _: &mut gpui::App) -> Opening {
      Task::ready(Err(
        std::io::Error::from(std::io::ErrorKind::Unsupported).into(),
      ))
    }
  }

  #[test]
  fn an_app_that_died_is_started_again() {
    let door = Door::new(&Nothing);
    let mut first = None;
    let ask = |another| Ask { at: None, another };
    door
      .ask_with(ask(false), |rx, _| {
        first = Some(rx);
        Ok(())
      })
      .expect("started");
    // Alive, it is only told.
    door
      .ask_with(ask(true), |_, _| unreachable!("started twice"))
      .expect("told");
    let rx = first.take().expect("the first thread's end");
    assert_eq!(rx.try_recv(), Ok(ask(false)));
    assert_eq!(rx.try_recv(), Ok(ask(true)));
    door.windows.store(1, Ordering::SeqCst);
    drop(rx);
    let mut again = None;
    door
      .ask_with(ask(true), |rx, _| {
        again = Some(rx.try_recv());
        Ok(())
      })
      .expect("started again");
    assert_eq!(again, Some(Ok(ask(true))), "what it was asked isn't lost");
    assert!(!door.is_open(), "its windows went with it");
  }
}
