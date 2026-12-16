//! Winoxide Explorer: find a file, open it, put it somewhere else.

mod app;
mod chrome;
mod drag;
mod list;
mod menu;
mod pictures;
mod places;
mod sweep;
mod tabs;

use std::path::PathBuf;
use std::time::Instant;

use async_channel::Sender;
use gpui::AppContext as _;
use plugin::{About, App, Ask, Opening};

const ICONS: lithe::assets::Files = lithe::embed!(
  "../../../assets/icons/",
  "arrow.svg",
  "back.svg",
  "chevron.svg",
  "close.svg",
  "copy.svg",
  "cut.svg",
  "desktop.svg",
  "disk.svg",
  "documents.svg",
  "down.svg",
  "downloads.svg",
  "file.svg",
  "folder.svg",
  "forward.svg",
  "hidden.svg",
  "home.svg",
  "info.svg",
  "link.svg",
  "more.svg",
  "music.svg",
  "network.svg",
  "newfolder.svg",
  "open.svg",
  "paste.svg",
  "pictures.svg",
  "pin.svg",
  "plus.svg",
  "rename.svg",
  "reset.svg",
  "restart.svg",
  "search.svg",
  "sort.svg",
  "tab.svg",
  "terminal.svg",
  "trash.svg",
  "unpin.svg",
  "move.svg",
  "up.svg",
  "videos.svg",
  "newwindow.svg",
  "window.svg",
);

const TITLE: &str = "Winoxide Explorer";

pub struct Explorer;

impl App for Explorer {
  fn about(&self) -> About {
    About {
      id: "explorer",
      name: "Explorer",
      title: TITLE,
      taskbar: "Winoxide.Explorer",
      icon: 2,
      glyphs: ICONS,
      smallest: (760., 420.),
    }
  }

  fn window(&self, at: Option<PathBuf>, more: &Sender<Ask>, cx: &mut gpui::App) -> Opening {
    let began = Instant::now();
    let more = more.clone();
    // A script is for the first window, not for those it opens.
    let script = std::env::var("FILES_DEMO").ok();
    let script = script.filter(|_| cx.windows().is_empty());
    plugin::open(&self.about(), cx, move |window, cx| {
      let view = cx.new(|cx| app::Explorer::new(at, more, began, window, cx));
      if let Some(script) = script {
        lithe::script::run(view.downgrade(), &script, cx, app::Explorer::demo);
      }
      view
    })
  }
}
