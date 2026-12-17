//! Picks a color from the screen. A shortcut from anywhere freezes the
//! screens; a box under the pointer shows its pixels up close, with the color's
//! name and its numbers. A click copies it. See `docs/picker.md`.

mod app;
mod card;
mod color;
mod format;
mod frozen;
mod lens;
mod names;
mod overlay;
mod place;

use std::cell::{Cell, RefCell};
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use async_channel::{Receiver, Sender};
use gpui::{AppContext as _, QuitMode};
use keys::{Heard, Hearing};
use lithe::Shortcut;
use plugin::{About, Control, Keys, Link, Plugin, Value};

use app::Picker;
use format::Choices;
use frozen::Frozen;

pub struct ColorPicker;

const ID: &str = "picker";
const PICK: &str = "pick";
const SHORTCUT: &str = "shortcut";
const USUAL: &str = "alt-`";

macro_rules! glyphs {
  ($($name:literal in $dir:literal),* $(,)?) => {
    &[$((
      concat!($name, ".svg"),
      include_bytes!(concat!("../../../assets/", $dir, "/", $name, ".svg")),
    )),*]
  };
}

const GLYPHS: lithe::assets::Files = glyphs!(
  "check" in "picker",
  "style" in "picker",
  "hidden" in "icons",
  "copy" in "icons",
);

/// What was assigned, or left empty; until then, the usual one. Waits for the
/// disk.
fn shortcut() -> Shortcut {
  Shortcut::parse(format::shortcut().as_deref().unwrap_or(USUAL))
}

/// A scripted run (`PICKER_DEMO`): it takes no shortcut, shows a screen of its
/// own making, and leaves the clipboard and the pointer alone.
fn script() -> Option<String> {
  std::env::var("PICKER_DEMO").ok()
}

impl Plugin for ColorPicker {
  fn about(&self) -> About {
    About::background(ID, "Color picker", 8).tool("picker")
  }

  fn controls(&self) -> Vec<Control> {
    vec![Control::act(PICK, "picker", "Pick a color").hint(keys::text(&shortcut()))]
  }

  fn keys(&self) -> Vec<Keys> {
    vec![Keys {
      id: SHORTCUT,
      label: "Pick a color from the screen".into(),
      now: shortcut(),
      usual: Shortcut::parse(USUAL),
      is_free: |s| script().is_some() || keys::is_free(s),
    }]
  }

  fn assign(&self, _: &'static str, to: &Shortcut) -> Result<(), String> {
    format::keep_shortcut(&to.to_string()).map_err(|e| e.to_string())
  }

  fn run(&self, link: Link) {
    let wire = Rc::new(Line::new(link));
    wire.listen();
    let mut script = script().filter(|s| !s.trim().is_empty());
    // Nothing is drawn until a color is wanted: till then, this only sleeps.
    while !wire.over.get() {
      let frozen = if script.is_some() {
        None
      } else {
        match gpui::block_on(wire.next()) {
          Some(Word::Pick) => Some(Frozen::take()),
          Some(Word::Listen) => {
            wire.listen();
            continue;
          }
          None => break,
        }
      };
      show(&wire, frozen, script.take());
    }
    keys::claim(ID, []);
  }
}

/// What reaches the plugin's thread.
enum Word {
  Pick,
  /// The shortcut is another one now.
  Listen,
}

/// Between this plugin, Winoxide and the keyboard.
struct Line {
  link: Link,
  ear: RefCell<Option<Hearing>>,
  heard: (Sender<Heard>, Receiver<Heard>),
  /// It was told to stop.
  over: Cell<bool>,
}

impl Line {
  fn new(link: Link) -> Self {
    Self {
      link,
      ear: RefCell::new(None),
      heard: async_channel::unbounded(),
      over: Cell::new(false),
    }
  }

  /// Takes the shortcut as it is now. Waits for the disk.
  fn listen(&self) {
    let shortcut = shortcut();
    keys::claim(ID, [(shortcut.clone(), "picking a color".into())]);
    // The last one lets go of its own first.
    self.ear.take();
    if shortcut.is_empty() || script().is_some() {
      return;
    }
    let tell = self.heard.0.clone();
    let ear = Hearing::start("picker-keys", &shortcut, move |heard| {
      let _ = tell.try_send(heard);
    });
    match ear {
      Ok(ear) => *self.ear.borrow_mut() = Some(ear),
      Err(_) => self.say_taken(),
    }
  }

  fn say_taken(&self) {
    let keys = keys::text(&shortcut());
    self.link.home().say(
      &format!("{keys} doesn't pick a color"),
      "Another program has it. Choose another in Winoxide's menu, under Shortcuts.",
    );
  }

  /// The next thing to do. None: it is over.
  async fn next(&self) -> Option<Word> {
    loop {
      let mut told = pin!(self.link.next());
      let mut heard = pin!(self.heard.1.recv());
      let first = std::future::poll_fn(|cx| {
        if let Poll::Ready(told) = told.as_mut().poll(cx) {
          return Poll::Ready(Ok(told));
        }
        // Both ends are here: it never closes.
        heard.as_mut().poll(cx).map(Err)
      });
      match first.await {
        Ok(None) => {
          self.over.set(true);
          return None;
        }
        Ok(Some((PICK, Value::Done))) | Err(Ok(Heard::Pressed)) => return Some(Word::Pick),
        Ok(Some((SHORTCUT, _))) => return Some(Word::Listen),
        Err(Ok(Heard::Taken)) => self.say_taken(),
        Ok(Some(_)) | Err(Err(_)) => {}
      }
    }
  }
}

/// Has a color picked, and then waits a while for the next one, with its
/// windows still there.
fn show(line: &Rc<Line>, frozen: Option<Frozen>, script: Option<String>) {
  let choices = Choices::load();
  let line = line.clone();
  gpui_platform::application()
    .with_assets(lithe::Assets::new(GLYPHS))
    .with_quit_mode(QuitMode::Explicit)
    .run(move |cx| {
      let picker = cx.new(|_| Picker::new(choices));
      if let Some(script) = script {
        lithe::script::run(picker.downgrade(), &script, cx, Picker::demo_step);
      }
      if let Some(frozen) = frozen {
        picker.update(cx, |p, cx| p.start(frozen, cx));
      }
      cx.spawn(async move |cx| {
        loop {
          let idle = picker.read_with(cx, |p, _| p.idle());
          let Some(word) = until(line.next(), idle).await else {
            break;
          };
          match word {
            Word::Pick => picker.update(cx, Picker::press),
            // The file is small, and nothing is drawn while a field listens.
            Word::Listen => line.listen(),
          }
        }
        cx.update(|cx| {
          for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
          }
          drop(picker);
          cx.quit();
        });
      })
      .detach();
    });
}

/// The next word, or None if it is over, or nobody picked a color for a while.
async fn until(
  next: impl Future<Output = Option<Word>>,
  idle: async_channel::Receiver<()>,
) -> Option<Word> {
  let mut next = pin!(next);
  let mut idle = pin!(idle.recv());
  std::future::poll_fn(|cx| {
    if let Poll::Ready(word) = next.as_mut().poll(cx) {
      return Poll::Ready(word);
    }
    match idle.as_mut().poll(cx) {
      Poll::Ready(Ok(())) => Poll::Ready(None),
      _ => Poll::Pending,
    }
  })
  .await
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_usual_shortcut_can_be_had() {
    let usual = Shortcut::parse(USUAL);
    assert_eq!(keys::text(&usual), "Alt+`");
    assert_eq!(keys::judge(ID, &usual), keys::Judged::Fine);
  }
}
