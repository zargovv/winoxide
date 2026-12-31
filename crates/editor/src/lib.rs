//! Winoxide Editor: cuts, moves and joins videos and sound on a timeline,
//! and writes them out with Windows' own encoders. What reads and writes
//! media runs in a process of its own (`editor-core`).

mod app;
mod export;
mod hold;
mod leaving;
mod menu;
mod project;
mod stage;
mod timeline;
mod title;
mod view;

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use gpui::AppContext as _;
use plugin::{About, At, More, Opening, Plugin, Windows};

macro_rules! glyphs {
  ($($name:literal in $dir:literal),* $(,)?) => {
    &[$((
      concat!($name, ".svg"),
      include_bytes!(concat!("../../../assets/", $dir, "/", $name, ".svg")),
    )),*]
  };
}

const GLYPHS: lithe::assets::Files = glyphs!(
  "export" in "editor",
  "fade" in "editor",
  "fit" in "editor",
  "level" in "editor",
  "star" in "editor",
  "redo" in "editor",
  "save" in "editor",
  "undo" in "editor",
  "unlink" in "editor",
  "chevron" in "icons",
  "cut" in "icons",
  "disk" in "icons",
  "file" in "icons",
  "folder" in "icons",
  "hidden" in "icons",
  "large" in "icons",
  "music" in "icons",
  "open" in "icons",
  "plus" in "icons",
  "trash" in "icons",
  "videos" in "icons",
  "pause" in "taskbar",
  "play" in "taskbar",
  "speaker" in "taskbar",
  "text" in "shutter/icons",
);

const TITLE: &str = "Winoxide Editor";

/// Files that go with the next one opened, onto the same timeline.
static MORE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// These go onto the timeline too, after the file opened next.
pub fn also(files: Vec<PathBuf>) {
  MORE
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .extend(files);
}

fn with_more(first: Option<PathBuf>) -> Vec<PathBuf> {
  let more = std::mem::take(&mut *MORE.lock().unwrap_or_else(PoisonError::into_inner));
  first.into_iter().chain(more).collect()
}

pub struct Editor;

impl Plugin for Editor {
  fn about(&self) -> About {
    let windows = Windows {
      title: TITLE,
      taskbar: "Winoxide.Editor",
      glyphs: GLYPHS,
      smallest: (720., 520.),
      another: Some("New project"),
    };
    About::app("editor", "Editor", 9, windows)
  }

  fn window(&self, at: Option<At>, more: &More, cx: &mut gpui::App) -> Opening {
    let file = at.and_then(|at| Some(at.folder.join(at.pick?)));
    // A file opened while a project is open goes onto its timeline.
    let open = cx.windows();
    let open = open
      .iter()
      .find_map(gpui::AnyWindowHandle::downcast::<app::Editor>);
    if let (Some(window), Some(_)) = (open, &file)
      && window
        .update(cx, |this, window, cx| {
          this.add(with_more(file.clone()), None, None, cx);
          window.activate_window();
        })
        .is_ok()
    {
      return gpui::Task::ready(Ok(window.into()));
    }
    let home = more.home();
    plugin::open(&self.about(), None, cx, move |window, cx| {
      let files = with_more(file);
      let view = cx.new(|cx| app::Editor::new(files, home, window, cx));
      if let Ok(script) = std::env::var("EDITOR_DEMO") {
        lithe::script::run(view.downgrade(), &script, cx, app::Editor::demo);
      }
      view
    })
  }
}
