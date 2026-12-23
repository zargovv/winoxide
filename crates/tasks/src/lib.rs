//! Winoxide Task Manager: see what is using the machine, and stop it.

mod app;
mod chrome;
mod graph;
mod held;
mod lists;
mod menu;
mod performance;
mod processes;
mod run;
mod split;

use std::time::Instant;

use gpui::AppContext as _;
use lithe::Shortcut;
use plugin::{About, At, Keys, More, Opening, Plugin, Windows};
use settings::Settings;
use tasks_core::action::Action;
use tasks_core::sys;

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

static SETTINGS: Settings = Settings::new("tasks.txt");
const SHORTCUT: &str = "shortcut";
/// Windows' own for its Task Manager.
pub const USUAL: &str = "ctrl-shift-escape";

pub struct TaskManager;

impl Plugin for TaskManager {
  fn about(&self) -> About {
    let windows = Windows {
      title: "Winoxide Task Manager",
      taskbar: "Winoxide.TaskManager",
      glyphs: ICONS,
      smallest: (820., 480.),
      another: None,
    };
    About::app("tasks", "Task Manager", 3, windows).tool("performance")
  }

  /// Winoxide itself listens for it: the app only runs while it is open.
  fn keys(&self) -> Vec<Keys> {
    let kept = SETTINGS.get(SHORTCUT);
    vec![Keys {
      id: SHORTCUT,
      label: "Open Task Manager".into(),
      now: Shortcut::parse(kept.as_deref().unwrap_or(USUAL)),
      usual: Shortcut::parse(USUAL),
      // Windows has the usual one itself, and that is heard before it.
      is_free: |s| *s == Shortcut::parse(USUAL) || keys::is_free(s),
    }]
  }

  fn assign(&self, _: &'static str, to: &Shortcut) -> Result<(), String> {
    let kept = SETTINGS.put(SHORTCUT, &to.to_string());
    kept.map_err(|e| e.to_string())
  }

  fn window(&self, _: Option<At>, more: &More, cx: &mut gpui::App) -> Opening {
    let began = Instant::now();
    let home = more.home();
    // The first snapshot is taken while the window is still being made.
    let (tx, updates) = async_channel::bounded(256);
    sys::start(tx);
    plugin::open(&self.about(), None, cx, move |window, cx| {
      let view = cx.new(|cx| app::Tasks::new(updates, home, began, window, cx));
      if let Ok(script) = std::env::var("TASKS_DEMO") {
        lithe::script::run(view.downgrade(), &script, cx, app::Tasks::demo);
      }
      view
    })
  }
}

/// Performs the one action the arguments describe, in a process of its own:
/// that is how a single action gets admin rights (see `tasks_core::action`).
/// The number is what the process is to end with: 0 if it was done.
#[must_use]
pub fn perform(args: &[String]) -> u32 {
  match Action::from_args(args).map(|a| sys::perform(&a)) {
    Some(Ok(())) => 0,
    Some(Err(e)) => {
      eprintln!("{}", e.message);
      e.code
    }
    None => {
      eprintln!("not an action: {args:?}");
      1
    }
  }
}
