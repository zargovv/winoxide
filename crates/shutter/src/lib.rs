//! Shutter: frame it, take it. Print Screen freezes every screen; frame
//! anything, mark it up, and it is already copied. It runs in Winoxide's
//! background while it is switched on.

mod app;
mod assets;
mod dock;
mod i18n;
mod overlay;
mod paint;
mod panel;
mod platform;
mod session;
mod shot;
mod theme;

use std::borrow::Cow;

use gpui::{AppContext as _, QuitMode};
use plugin::{About, Control, Link, Plugin};

use app::Shutter;
use panel::Page;

pub struct Screenshots;

const FRAME: &str = "frame";
const SOON: &str = "soon";
const SCREEN: &str = "screen";
const AGAIN: &str = "again";
const PICTURES: &str = "pictures";
const FOLDER: &str = "folder";
const SETTINGS: &str = "settings";

impl Plugin for Screenshots {
  fn about(&self) -> About {
    About::background("shutter", "Shutter", 4)
  }

  fn controls(&self) -> Vec<Control> {
    let en = &i18n::EN;
    let settings = platform::load_settings();
    let keys = |keys: &str| panel::shortcut_text(&lithe::Shortcut::parse(keys));
    let on = &settings.shortcuts;
    vec![
      Control::act(FRAME, "aperture", en.frame_something).hint(keys(&on.frame)),
      Control::act(SOON, "timer", en.frame_in_3),
      Control::act(SCREEN, "screen", en.take_screen).hint(keys(&on.screen)),
      Control::act(AGAIN, "repeat", en.same_area)
        .hint(keys(&on.again))
        .enabled(settings.last_frame.is_some()),
      Control::act(PICTURES, "roll", en.recent).apart(),
      Control::act(FOLDER, "folder", en.open_folder),
      Control::act(SETTINGS, "settings", en.settings),
    ]
  }

  fn run(&self, link: Link) {
    gpui_platform::application()
      .with_assets(lithe::Assets::new(assets::ICONS))
      .with_quit_mode(QuitMode::Explicit)
      .run(move |cx| live(link, cx));
  }
}

/// From being switched on to being switched off.
fn live(link: Link, cx: &mut gpui::App) {
  let fonts = assets::FONTS.iter().map(|f| Cow::Borrowed(*f)).collect();
  if let Err(e) = cx.text_system().add_fonts(fonts) {
    eprintln!("shutter: fonts not loaded: {e}");
  }
  lithe::text_field::bind_keys(cx);
  let home = link.home();
  platform::at_home(home.clone());
  if platform::runs_elsewhere() {
    home.say(
      "Shutter runs twice",
      "The Shutter you had before is still running. Quit it, so that only one takes your keys.",
    );
  }
  let app = cx.new(Shutter::new);
  let pump = app::pump(&app, cx);
  let ears = platform::listen();
  // Development: a timed script of actions (see `Shutter::demo_step`).
  if let Ok(script) = std::env::var("SHUTTER_DEMO") {
    lithe::script::run(app.downgrade(), &script, cx, Shutter::demo_step);
  }
  cx.spawn(async move |cx| {
    while let Some((control, _)) = link.next().await {
      app.update(cx, |a, cx| a.told(control, cx));
    }
    // The keys are the user's again first.
    drop(ears);
    platform::set_sink(None);
    drop(pump);
    cx.update(|cx| {
      for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| window.remove_window());
      }
      drop(app);
      cx.quit();
    });
  })
  .detach();
}

impl Shutter {
  /// Something was chosen in Winoxide's menu.
  fn told(&mut self, control: &str, cx: &mut gpui::Context<Self>) {
    use platform::{Event, Hotkey};
    match control {
      FRAME => self.start(cx),
      SCREEN => self.event(&Event::Hotkey(Hotkey::Screen), cx),
      AGAIN => self.again(cx),
      SOON => Self::start_in(3, cx),
      PICTURES => panel::toggle(self, Page::Pictures, platform::cursor_pos(), cx),
      SETTINGS => panel::toggle(self, Page::Settings, platform::cursor_pos(), cx),
      FOLDER => {
        let folder = self.folder();
        let _ = std::fs::create_dir_all(&folder);
        platform::open(&folder);
      }
      _ => {}
    }
  }
}
