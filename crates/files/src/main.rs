//! Winoxide Explorer: find a file, open it, put it somewhere else.
//!
//! Run as `files --work` it is a helper that does one job and exits (see
//! `files_core::helper`): what can hang, hangs there.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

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

use files_core::helper;
use gpui::{App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

const TITLE: &str = "Winoxide Explorer";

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

fn main() {
  let began = std::time::Instant::now();
  let arg = std::env::args_os().nth(1);
  if arg.as_ref().is_some_and(|a| a == helper::FLAG) {
    helper::serve();
    return;
  }
  let start = arg.map(PathBuf::from).filter(|p| p.is_absolute());
  gpui_platform::application()
    .with_assets(lithe::Assets::new(ICONS))
    .run(move |cx: &mut App| {
      lithe::text_field::bind_keys(cx);
      lithe::platform::steady_text(cx);
      let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
          None,
          size(px(1080.), px(720.)),
          cx,
        ))),
        titlebar: Some(TitlebarOptions {
          title: Some(TITLE.into()),
          appears_transparent: true,
          traffic_light_position: None,
        }),
        window_min_size: Some(size(px(760.), px(420.))),
        window_background: lithe::platform::mica(),
        app_id: Some("winoxide.files".into()),
        ..Default::default()
      };
      let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| app::Explorer::new(start, began, window, cx));
        if let Ok(script) = std::env::var("FILES_DEMO") {
          lithe::script::run(view.downgrade(), &script, cx, app::Explorer::demo);
        }
        view
      });
      cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
          eprintln!("could not open the window: {e:#}");
          cx.update(|cx| cx.quit());
        }
      })
      .detach();
      cx.on_window_closed(|cx, _| cx.quit()).detach();
      cx.activate(true);
    });
}
