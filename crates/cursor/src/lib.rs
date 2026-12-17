//! Keeps the cursor on the screen it is on, until it is let go: for a game in
//! a window, or a screen whose edge is hard to hit with another behind it. A
//! shortcut does it from anywhere. See `docs/cursor.md`.

mod pen;
mod sys;

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use lithe::Shortcut;
use plugin::{About, Control, Keys, Link, Plugin, Value};
use settings::Settings;

pub use sys::let_go;

pub struct Cursor;

const ID: &str = "cursor";
const NAME: &str = "Cursor";
/// The cursor is kept.
const KEEP: &str = "keep";

static SETTINGS: Settings = Settings::new("cursor.txt");
const SHORTCUT: &str = "shortcut";
const USUAL: &str = "ctrl-alt-home";

/// What was assigned, or left empty; until then, the usual one. Waits for the
/// disk.
fn shortcut() -> Shortcut {
  let kept = SETTINGS.get(SHORTCUT);
  Shortcut::parse(kept.as_deref().unwrap_or(USUAL))
}

impl Plugin for Cursor {
  fn about(&self) -> About {
    About::background(ID, NAME, 6).tool("kept")
  }

  fn controls(&self) -> Vec<Control> {
    vec![
      Control::switch(KEEP, "Keep it on this screen", sys::is_kept())
        .hint(keys::text(&shortcut()))
        .live(),
    ]
  }

  fn keys(&self) -> Vec<Keys> {
    vec![Keys {
      id: SHORTCUT,
      label: "Keep it on its screen, or let it go".into(),
      now: shortcut(),
      usual: Shortcut::parse(USUAL),
      is_free: sys::is_free,
    }]
  }

  fn assign(&self, _: &'static str, to: &Shortcut) -> Result<(), String> {
    let kept = SETTINGS.put(SHORTCUT, &to.to_string());
    kept.map_err(|e| e.to_string())
  }

  fn run(&self, link: Link) {
    let first = shortcut();
    claim(&first);
    let keeper = match sys::Keeper::start(link.home(), &first) {
      Ok(keeper) => keeper,
      Err(e) => {
        keys::claim(ID, []);
        return link.give_up(&format!("It could not start: {e}"));
      }
    };
    // Nothing is drawn here: all there is to do is to wait.
    while let Some((what, value)) = wait(link.next()) {
      match (what, value) {
        (KEEP, Value::On(on)) => keeper.keep(on),
        (SHORTCUT, _) => {
          let now = shortcut();
          claim(&now);
          keeper.assign(&now);
        }
        _ => {}
      }
    }
    drop(keeper);
    keys::claim(ID, []);
  }
}

/// So that no other plugin takes it.
fn claim(shortcut: &Shortcut) {
  keys::claim(
    ID,
    [(shortcut.clone(), "keeping the cursor on a screen".into())],
  );
}

struct Awake(Thread);

impl Wake for Awake {
  fn wake(self: Arc<Self>) {
    self.0.unpark();
  }
}

/// Sleeps until the future is done.
fn wait<T>(what: impl Future<Output = T>) -> T {
  let waker = Waker::from(Arc::new(Awake(std::thread::current())));
  let mut cx = Context::from_waker(&waker);
  let mut what = pin!(what);
  loop {
    if let Poll::Ready(done) = what.as_mut().poll(&mut cx) {
      return done;
    }
    std::thread::park();
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_usual_shortcut_can_be_had() {
    let usual = Shortcut::parse(USUAL);
    assert_eq!(keys::text(&usual), "Ctrl+Alt+Home");
    assert_eq!(keys::judge(ID, &usual), keys::Judged::Fine);
  }

  #[test]
  fn waiting_ends_when_something_comes() {
    let mut turns = 0;
    let done = wait(std::future::poll_fn(|cx| {
      turns += 1;
      cx.waker().wake_by_ref();
      if turns < 3 {
        Poll::Pending
      } else {
        Poll::Ready(turns)
      }
    }));
    assert_eq!(done, 3);
  }
}
