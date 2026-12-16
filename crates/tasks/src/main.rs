//! Winoxide Task Manager: see what is using the machine, and stop it.
//!
//! Run as `tasks --perform …` it performs one action and exits: that is how
//! a single action gets admin rights (see `tasks_core::action`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod chrome;
mod graph;
mod lists;
mod menu;
mod performance;
mod processes;
mod split;

use std::process::ExitCode;

use gpui::{App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use tasks_core::action::{Action, FLAG};
use tasks_core::sys;

const TITLE: &str = "Winoxide Task Manager";

const ICONS: lithe::assets::Files = lithe::embed!(
  "../../../assets/icons/",
  "arrow.svg",
  "chevron.svg",
  "close.svg",
  "copy.svg",
  "end.svg",
  "folder.svg",
  "open.svg",
  "performance.svg",
  "play.svg",
  "processes.svg",
  "program.svg",
  "restart.svg",
  "search.svg",
  "services.svg",
  "sort.svg",
  "startup.svg",
  "stop.svg",
);

/// Performs the one action the arguments describe.
fn perform(args: &[String]) -> ExitCode {
  match Action::from_args(args).map(|a| sys::perform(&a)) {
    Some(Ok(())) => ExitCode::SUCCESS,
    Some(Err(e)) => {
      eprintln!("{}", e.message);
      ExitCode::FAILURE
    }
    None => {
      eprintln!("not an action: {args:?}");
      ExitCode::from(2)
    }
  }
}

fn main() -> ExitCode {
  let began = std::time::Instant::now();
  let args: Vec<String> = std::env::args().skip(1).collect();
  if args.first().is_some_and(|a| a == FLAG) {
    return perform(&args);
  }
  if !sys::claim_single_run(TITLE) {
    return ExitCode::SUCCESS;
  }
  // The first snapshot is taken while the window is still being made.
  let (tx, updates) = async_channel::bounded(256);
  sys::start(tx);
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
        window_min_size: Some(size(px(820.), px(480.))),
        window_background: lithe::platform::mica(),
        app_id: Some("winoxide.tasks".into()),
        ..Default::default()
      };
      let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| app::Tasks::new(updates, began, window, cx));
        if let Ok(script) = std::env::var("TASKS_DEMO") {
          lithe::script::run(view.downgrade(), &script, cx, app::Tasks::demo);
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
  ExitCode::SUCCESS
}
