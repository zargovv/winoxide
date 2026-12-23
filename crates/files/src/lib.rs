//! Winoxide Explorer: find a file, open it, put it somewhere else.

mod address;
mod app;
mod choosing;
mod chrome;
mod deep;
mod drag;
mod erase;
mod folding;
mod into_text;
mod kept;
mod list;
mod menu;
mod pictures;
mod places;
mod several;
mod sheet;
mod sweep;
mod tabs;
mod thumbs;
mod undo;
mod views;

use std::time::Instant;

use files_core::{session::Session, state};
use gpui::AppContext as _;
use plugin::{About, At, Control, More, Opening, Plugin, Value, Windows};

const ICONS: lithe::assets::Files = lithe::embed!(
  "../../../assets/icons/",
  "arrow.svg",
  "back.svg",
  "chevron.svg",
  "close.svg",
  "copy.svg",
  "cut.svg",
  "desktop.svg",
  "details.svg",
  "disk.svg",
  "documents.svg",
  "down.svg",
  "downloads.svg",
  "file.svg",
  "folder.svg",
  "forward.svg",
  "grid.svg",
  "hidden.svg",
  "home.svg",
  "info.svg",
  "large.svg",
  "link.svg",
  "more.svg",
  "music.svg",
  "network.svg",
  "newfolder.svg",
  "newfile.svg",
  "group.svg",
  "open.svg",
  "paste.svg",
  "pictures.svg",
  "pin.svg",
  "plus.svg",
  "rename.svg",
  "reset.svg",
  "redo.svg",
  "restart.svg",
  "undo.svg",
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

const HIDDEN: &str = "show-hidden";
const VIEWED: &str = "view-here";

impl Plugin for Explorer {
  fn about(&self) -> About {
    let windows = Windows {
      title: TITLE,
      taskbar: "Winoxide.Explorer",
      glyphs: ICONS,
      smallest: (760., 420.),
      another: Some("New Explorer window"),
    };
    About::app("explorer", "Explorer", 2, windows)
  }

  fn controls(&self) -> Vec<Control> {
    let on = state::hidden_shown();
    let here = state::viewed_here();
    vec![
      Control::switch(HIDDEN, "Show hidden files", on),
      Control::switch(VIEWED, "Photos and videos in our viewer", here),
    ]
  }

  fn set(&self, control: &'static str, value: Value) -> Result<(), String> {
    match (control, value) {
      (HIDDEN, Value::On(on)) => {
        state::show_hidden(on);
        state::save_hidden().map_err(|e| e.to_string())
      }
      (VIEWED, Value::On(on)) => state::view_here(on).map_err(|e| e.to_string()),
      _ => Ok(()),
    }
  }

  fn told(&self, control: &'static str, value: Value, cx: &mut gpui::App) {
    let (HIDDEN, Value::On(on)) = (control, value) else {
      return;
    };
    for window in cx.windows() {
      if let Some(window) = window.downcast::<app::Explorer>() {
        // It may be closing.
        let _ = window.update(cx, |this, _, cx| this.take_hidden(on, cx));
      }
    }
  }

  fn window(&self, at: Option<At>, more: &More, cx: &mut gpui::App) -> Opening {
    let began = Instant::now();
    let more = more.clone();
    // A script is for the first window, not for those it opens.
    let script = std::env::var("FILES_DEMO").ok();
    let script = script.filter(|_| cx.windows().is_empty());
    // One more window starts afresh beside the others.
    let open = cx.windows();
    let first = open.iter().all(|w| w.downcast::<app::Explorer>().is_none());
    // One that chooses for another app starts where it is asked to.
    let picking = plugin::pick::take();
    let script = match &picking {
      Some(_) => std::env::var("FILES_CHOOSER_DEMO").ok(),
      None => script,
    };
    let first = first && picking.is_none();
    let last = first.then(Session::last).unwrap_or_default();
    let was = last.place.map(tabs::placed);
    plugin::open(&self.about(), was, cx, move |window, cx| {
      let view = cx.new(|cx| {
        let mut new = app::Explorer::new(at, last, more, began, window, cx);
        new.chooser = picking.map(|p| choosing::Chooser::new(p, window, cx));
        new
      });
      if let Some(script) = script {
        lithe::script::run(view.downgrade(), &script, cx, app::Explorer::demo);
      }
      view
    })
  }
}
