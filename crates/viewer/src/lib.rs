//! Winoxide Viewer: one window for photos and videos. What reads them runs in
//! a process of its own (`viewer-core`).

mod app;
mod bar;
mod folder;
mod menu;
mod readout;
mod stage;
mod wheel;
mod zoom;

use gpui::{AnyWindowHandle, AppContext as _};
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
  "closer" in "viewer",
  "farther" in "viewer",
  "full" in "viewer",
  "window-again" in "viewer",
  "repeat" in "viewer",
  "rotate" in "viewer",
  "chevron" in "icons",
  "copy" in "icons",
  "cut" in "icons",
  "file" in "icons",
  "music" in "icons",
  "folder" in "icons",
  "link" in "icons",
  "pictures" in "icons",
  "open" in "icons",
  "restart" in "icons",
  "trash" in "icons",
  "cross" in "taskbar",
  "next" in "taskbar",
  "pause" in "taskbar",
  "play" in "taskbar",
  "previous" in "taskbar",
  "speaker" in "taskbar",
  "wave" in "taskbar",
  "wave-far" in "taskbar",
);

const TITLE: &str = "Winoxide Viewer";

pub struct Viewer;

impl Plugin for Viewer {
  fn about(&self) -> About {
    let windows = Windows {
      title: TITLE,
      taskbar: "Winoxide.Viewer",
      glyphs: GLYPHS,
      smallest: (620., 400.),
      another: None,
    };
    About::app("viewer", "Viewer", 7, windows)
  }

  fn window(&self, at: Option<At>, more: &More, cx: &mut gpui::App) -> Opening {
    let file = at.and_then(|at| Some(at.folder.join(at.pick?)));
    // One window shows one file after the other.
    let open = cx.windows();
    let open = open
      .iter()
      .find_map(AnyWindowHandle::downcast::<app::Viewer>);
    if let (Some(window), Some(file)) = (open, &file)
      && window
        .update(cx, |this, _, cx| this.open(file, 0, cx))
        .is_ok()
    {
      return gpui::Task::ready(Ok(window.into()));
    }
    let home = more.home();
    plugin::open(&self.about(), None, cx, move |window, cx| {
      let view = cx.new(|cx| app::Viewer::new(file, home, window, cx));
      if let Ok(script) = std::env::var("VIEWER_DEMO") {
        lithe::script::run(view.downgrade(), &script, cx, app::Viewer::demo);
      }
      view
    })
  }
}
