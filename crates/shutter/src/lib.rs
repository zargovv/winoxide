//! Shutter: frame it, take it. Print Screen freezes every screen; frame
//! anything, mark it up, and it is already copied. It runs in Winoxide's
//! background while it is switched on.

mod app;
mod assets;
mod bar;
mod dock;
mod film;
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
use lithe::Shortcut;
use plugin::{About, Control, Keys, Link, Plugin};
use shutter_core::settings::Shortcuts;

use app::Shutter;
use panel::Page;

pub struct Screenshots;

const ID: &str = "shutter";
const FRAME: &str = "frame";
const SOON: &str = "soon";
const SCREEN: &str = "screen";
const AGAIN: &str = "again";
const RECORD: &str = "record";
const PICTURES: &str = "pictures";
const FOLDER: &str = "folder";
const SETTINGS: &str = "settings";
/// Its shortcuts, in the order of [`Shortcuts`].
const KEYS: [&str; 4] = ["frame-keys", "screen-keys", "again-keys", "record-keys"];

impl Plugin for Screenshots {
  fn about(&self) -> About {
    About::background(ID, "Shutter", 4)
  }

  fn controls(&self) -> Vec<Control> {
    let en = &i18n::EN;
    let settings = platform::load_settings();
    let text = |keys: &str| keys::text(&lithe::Shortcut::parse(keys));
    let on = &settings.shortcuts;
    let (glyph, record) = if film::rolls() {
      ("stop", en.stop_recording)
    } else {
      ("record", en.record)
    };
    vec![
      Control::act(FRAME, "aperture", en.frame_something).hint(text(&on.frame)),
      Control::act(SOON, "timer", en.frame_in_3),
      Control::act(SCREEN, "screen", en.take_screen).hint(text(&on.screen)),
      Control::act(AGAIN, "repeat", en.same_area)
        .hint(text(&on.again))
        .enabled(settings.last_frame.is_some()),
      Control::act(RECORD, glyph, record).hint(text(&on.record)),
      Control::act(PICTURES, "roll", en.recent).apart(),
      Control::act(FOLDER, "folder", en.open_folder),
      Control::act(SETTINGS, "settings", en.settings),
    ]
  }

  fn keys(&self) -> Vec<Keys> {
    let en = &i18n::EN;
    let (now, usual) = (platform::load_settings().shortcuts, Shortcuts::default());
    let names = [en.frame_something, en.take_screen, en.same_area, en.record];
    let each = KEYS.into_iter().zip(names);
    let each = each.zip(now.all().into_iter().zip(usual.all()));
    let each = each.map(|((id, label), (now, usual))| Keys {
      id,
      label: label.into(),
      now: Shortcut::parse(now),
      usual: Shortcut::parse(usual),
      // It listens to the keyboard itself: no other program can have it all.
      is_free: |_| true,
    });
    each.collect()
  }

  fn assign(&self, keys: &'static str, to: &Shortcut) -> Result<(), String> {
    let Some(path) = platform::settings_path() else {
      return Err("There is no folder for its settings".into());
    };
    let mut settings = platform::load_settings();
    let all = KEYS.into_iter().zip(settings.shortcuts.all_mut());
    for (_, one) in all.filter(|(id, _)| *id == keys) {
      *one = to.to_string();
    }
    settings.save(&path).map_err(|e| e.to_string())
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
    keys::claim(ID, []);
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
      RECORD => self.record_key(cx),
      SOON => Self::start_in(3, cx),
      PICTURES => panel::toggle(self, Page::Pictures, platform::cursor_pos(), cx),
      SETTINGS => panel::toggle(self, Page::Settings, platform::cursor_pos(), cx),
      FOLDER => {
        let folder = self.folder();
        let _ = std::fs::create_dir_all(&folder);
        platform::show(folder);
      }
      keys if KEYS.contains(&keys) => {
        let kept = cx.background_spawn(async { platform::load_settings().shortcuts });
        cx.spawn(async move |this, cx| {
          let kept = kept.await;
          this.update(cx, |a, _| a.take_keys(kept)).ok();
        })
        .detach();
      }
      _ => {}
    }
  }
}
