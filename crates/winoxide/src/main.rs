//! Winoxide: the Explorer and the Task Manager, from the tray. Each app has a
//! window thread of its own in this process (see `plugin`).
//!
//! What can hang or needs admin rights runs in processes of their own, which
//! are this same program ([`helper`] has them all): file work and drags, what
//! looks at files, what reads photos and videos, what reads and writes media,
//! what records the screen, what ends processes as an administrator, and
//! [`guard`].

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod crash;
mod guard;
mod popup;
mod shell;
mod shortcuts;
mod summon;
mod sys;
mod wish;

use std::ffi::OsString;
use std::process::ExitCode;
use std::time::Duration;

use gpui::{App, AppContext as _, QuitMode};
use lithe::platform::tray::Tray;

use shell::{Event, Shell};
use wish::Wish;

/// What the menu draws: our own glyphs, and those of the plugins' controls.
macro_rules! glyphs {
  ($($name:literal in $dir:literal),* $(,)?) => {
    &[$((
      concat!($name, ".svg"),
      include_bytes!(concat!("../../../assets/", $dir, "/", $name, ".svg")),
    )),*]
  };
}

const ICONS: lithe::assets::Files = glyphs!(
  "chevron" in "icons",
  "close" in "icons",
  "program" in "icons",
  "newwindow" in "icons",
  "restart" in "icons",
  "aperture" in "shutter/icons",
  "screen" in "shutter/icons",
  "repeat" in "shutter/icons",
  "timer" in "shutter/icons",
  "record" in "shutter/icons",
  "stop" in "shutter/icons",
  "roll" in "shutter/icons",
  "folder" in "shutter/icons",
  "settings" in "shutter/icons",
  "tray" in "taskbar",
  "performance" in "icons",
  "kept" in "icons",
  "picker" in "picker",
  "keys" in "icons",
  "info" in "icons",
  "copy" in "icons",
);

/// Puts Windows' own taskbar back, whatever happened to us.
const RESTORE: &str = "--restore";

/// The jobs of a process that isn't Winoxide itself.
fn helper(args: &[OsString]) -> Option<ExitCode> {
  let text = || -> Vec<String> {
    let text = args.iter().map(|a| a.to_string_lossy().into_owned());
    text.collect()
  };
  match args.first()?.to_str()? {
    files_core::helper::FLAG => files_core::helper::serve(),
    files_core::looks::FLAG => files_core::looks::serve(),
    viewer_core::helper::FLAG => viewer_core::helper::serve(),
    editor_core::helper::FLAG => editor_core::helper::serve(),
    recorder::helper::FLAG => recorder::helper::serve(),
    // Its number is Windows' own: more than an `ExitCode` holds.
    tasks_core::action::FLAG => std::process::exit(tasks::perform(&text()) as i32),
    guard::FLAG => guard::serve(&text()),
    RESTORE => taskbar::put_back(),
    _ => return None,
  }
  Some(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
  let args: Vec<OsString> = std::env::args_os().skip(1).collect();
  let part = args
    .first()
    .filter(|a| a.as_encoded_bytes().starts_with(b"--"));
  crash::listen(&part.map_or("Winoxide".into(), |a| a.to_string_lossy()));
  if let Some(code) = helper(&args) {
    return code;
  }
  settings::ours::note();
  let wish = Wish::of(&args);
  if let Wish::After(process) = wish {
    sys::wait_for(process);
  }
  let (tx, events) = async_channel::unbounded();
  let again = tx.clone();
  let asked = tx.clone();
  let only = sys::claim_single_run(wish.args().as_deref(), move |args| {
    let _ = again.send_blocking(Event::Wish(Wish::of(&args)));
  });
  if !only {
    return ExitCode::SUCCESS;
  }
  guard::post(&wish);
  let bare = wish == Wish::Bare;
  gpui_platform::application()
    .with_assets(lithe::Assets::new(ICONS))
    .with_quit_mode(QuitMode::Explicit)
    .run(move |cx: &mut App| {
      lithe::platform::steady_text(cx);
      // Windows logs off, and we end in the middle of this.
      cx.on_app_quit(|_| {
        let_go();
        async {}
      })
      .detach();
      let tray = Tray::start("Winoxide", "Winoxide", move |e| {
        let _ = tx.send_blocking(Event::Tray(e));
      });
      let shell = cx.new(|cx| Shell::new(tray, asked, bare, cx));
      if let Ok(script) = std::env::var("WINOXIDE_DEMO") {
        lithe::script::run(shell.downgrade(), &script, cx, Shell::demo);
      }
      cx.background_spawn(async { sys::carry_startup_over() })
        .detach();
      cx.spawn(async move |cx| {
        match wish {
          Wish::Open(..) => shell.update(cx, |s, cx| s.heard(Event::Wish(wish), cx)),
          Wish::Quiet | Wish::After(_) => {}
          Wish::Menu | Wish::Again | Wish::Bare => {
            // Not before the icon is there.
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let (title, body) = match wish {
              Wish::Again => (
                "Winoxide stopped unexpectedly",
                "It was started again. What is known about it is in its menu, under About.",
              ),
              Wish::Bare => (
                "Winoxide kept stopping",
                "What runs in the background, such as Shutter or the taskbar, was left off this time. Its menu turns it on.",
              ),
              // Windows 11 keeps new icons behind the arrow: say where it is.
              _ => (
                "Winoxide is in the tray",
                "Click its icon to open the Explorer or the Task Manager.",
              ),
            };
            shell.update(cx, |s, _| s.say(title, body));
          }
        }
        while let Ok(event) = events.recv().await {
          shell.update(cx, |s, cx| s.heard(event, cx));
        }
      })
      .detach();
    });
  let_go();
  ExitCode::SUCCESS
}

/// Puts back what is Windows'. The taskbar has no time to end by itself when
/// all of it ends.
fn let_go() {
  taskbar::put_back_by(std::process::id());
  cursor::let_go();
}
