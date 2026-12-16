//! Winoxide in the tray: starts the Explorer and the Task Manager, or brings
//! them forward. Started again while it runs, it opens its menu.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod popup;
mod shell;
mod sys;

use gpui::{App, AppContext as _, QuitMode};
use lithe::platform::tray::Tray;

use shell::{Event, Shell};

const ICONS: lithe::assets::Files = lithe::embed!(
  "../../../assets/icons/",
  "check.svg",
  "chevron.svg",
  "close.svg",
  "program.svg",
  "window.svg",
);

fn main() {
  let (tx, events) = async_channel::unbounded();
  let again = tx.clone();
  let only = sys::claim_single_run(move || {
    let _ = again.send_blocking(Event::Again);
  });
  if !only {
    return;
  }
  let by_hand = !std::env::args().any(|a| a == sys::AT_STARTUP);
  gpui_platform::application()
    .with_assets(lithe::Assets::new(ICONS))
    .with_quit_mode(QuitMode::Explicit)
    .run(move |cx: &mut App| {
      lithe::platform::steady_text(cx);
      let tray = Tray::start("Winoxide", "Winoxide", move |e| {
        let _ = tx.send_blocking(Event::Tray(e));
      });
      let shell = cx.new(|_| Shell::new(tray));
      if let Ok(script) = std::env::var("LAUNCHER_DEMO") {
        lithe::script::run(shell.downgrade(), &script, cx, Shell::demo);
      }
      cx.spawn(async move |cx| {
        if by_hand {
          // Windows 11 keeps new icons behind the arrow: say where it is.
          let soon = std::time::Duration::from_secs(1);
          cx.background_executor().timer(soon).await;
          shell.update(cx, |s, _| {
            s.say(
              "Winoxide is in the tray",
              "Click its icon to open the Explorer or the Task Manager.",
            );
          });
        }
        while let Ok(event) = events.recv().await {
          shell.update(cx, |s, cx| s.heard(&event, cx));
        }
      })
      .detach();
    });
}
