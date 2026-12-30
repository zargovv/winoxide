//! A floating taskbar: as wide as what is on it, with round corners, one on
//! each screen. Windows' own is put aside while it runs (`sys::Aside`).
//! See `docs/taskbar.md`.

#![cfg_attr(
  not(target_os = "windows"),
  allow(dead_code, reason = "only Windows has a taskbar to replace")
)]

mod apps;
mod bar;
mod board;
mod brought;
mod buttons;
mod day;
mod drag;
mod draw;
mod jump;
mod links;
mod lone;
mod media;
mod mica;
mod mixer;
mod model;
mod notes;
mod notice;
mod pages;
mod panel;
mod peek;
mod pinned;
mod plan;
mod queue;
mod sky;
mod start;
mod state;
mod strip;
mod switch;
mod switcher;
mod switching;
mod sys;
mod told;
mod weather;
mod widgets;

use gpui::{AppContext as _, QuitMode};
use plugin::{About, Control, Link, Plugin, Value};
use settings::Settings;

use panel::Together;
use state::{State, When};
use weather::{Degrees, Place};

pub use sys::{put_back, put_back_by};

pub struct Bar;

static SETTINGS: Settings = Settings::new("taskbar.txt");
const TRAY: &str = "tray";
const WHEN: &str = "maximized";
const KEPT_FREE: &str = "kept-free";
const THEIRS: &str = "icons";
const APPS: &str = "apps";
const PEEK: &str = "resting";
const WIDGETS: &str = "playing";
const WEATHER: &str = "weather";
const DEGREES: &str = "degrees";
/// Where the weather is asked for.
const PLACE: &str = "weather-place";
const PANELS: &str = "panels";
const OPENS: &str = "start";
const WIN_KEY: &str = "windows-key";
const DIGITS: &str = "windows-numbers";
const ALT_TAB: &str = "alt-tab";
/// Windows' own bar, for a while.
const LENT: &str = "lend";
const LEND: &str = "Windows' taskbar for a moment";

const ICONS: lithe::assets::Files = &[
  ("sun.svg", include_bytes!("../../../assets/taskbar/sun.svg")),
  (
    "sun-behind.svg",
    include_bytes!("../../../assets/taskbar/sun-behind.svg"),
  ),
  (
    "moon-behind.svg",
    include_bytes!("../../../assets/taskbar/moon-behind.svg"),
  ),
  (
    "cloud.svg",
    include_bytes!("../../../assets/taskbar/cloud.svg"),
  ),
  (
    "cloud-low.svg",
    include_bytes!("../../../assets/taskbar/cloud-low.svg"),
  ),
  (
    "cloud-high.svg",
    include_bytes!("../../../assets/taskbar/cloud-high.svg"),
  ),
  (
    "drops.svg",
    include_bytes!("../../../assets/taskbar/drops.svg"),
  ),
  (
    "flakes.svg",
    include_bytes!("../../../assets/taskbar/flakes.svg"),
  ),
  (
    "bolt.svg",
    include_bytes!("../../../assets/taskbar/bolt.svg"),
  ),
  (
    "mist.svg",
    include_bytes!("../../../assets/taskbar/mist.svg"),
  ),
  (
    "place.svg",
    include_bytes!("../../../assets/taskbar/place.svg"),
  ),
  (
    "play.svg",
    include_bytes!("../../../assets/taskbar/play.svg"),
  ),
  (
    "pause.svg",
    include_bytes!("../../../assets/taskbar/pause.svg"),
  ),
  (
    "previous.svg",
    include_bytes!("../../../assets/taskbar/previous.svg"),
  ),
  (
    "next.svg",
    include_bytes!("../../../assets/taskbar/next.svg"),
  ),
  (
    "music.svg",
    include_bytes!("../../../assets/icons/music.svg"),
  ),
  (
    "start.svg",
    include_bytes!("../../../assets/taskbar/start.svg"),
  ),
  (
    "speaker.svg",
    include_bytes!("../../../assets/taskbar/speaker.svg"),
  ),
  (
    "wave.svg",
    include_bytes!("../../../assets/taskbar/wave.svg"),
  ),
  (
    "wave-far.svg",
    include_bytes!("../../../assets/taskbar/wave-far.svg"),
  ),
  (
    "cross.svg",
    include_bytes!("../../../assets/taskbar/cross.svg"),
  ),
  (
    "battery.svg",
    include_bytes!("../../../assets/taskbar/battery.svg"),
  ),
  (
    "wifi.svg",
    include_bytes!("../../../assets/taskbar/wifi.svg"),
  ),
  (
    "wired.svg",
    include_bytes!("../../../assets/taskbar/wired.svg"),
  ),
  (
    "offline.svg",
    include_bytes!("../../../assets/taskbar/offline.svg"),
  ),
  (
    "bluetooth.svg",
    include_bytes!("../../../assets/taskbar/bluetooth.svg"),
  ),
  (
    "airplane.svg",
    include_bytes!("../../../assets/taskbar/airplane.svg"),
  ),
  (
    "night.svg",
    include_bytes!("../../../assets/taskbar/night.svg"),
  ),
  (
    "access.svg",
    include_bytes!("../../../assets/taskbar/access.svg"),
  ),
  (
    "nearby.svg",
    include_bytes!("../../../assets/taskbar/nearby.svg"),
  ),
  (
    "captions.svg",
    include_bytes!("../../../assets/taskbar/captions.svg"),
  ),
  (
    "cast.svg",
    include_bytes!("../../../assets/taskbar/cast.svg"),
  ),
  (
    "project.svg",
    include_bytes!("../../../assets/taskbar/project.svg"),
  ),
  (
    "power.svg",
    include_bytes!("../../../assets/taskbar/power.svg"),
  ),
  (
    "search.svg",
    include_bytes!("../../../assets/icons/search.svg"),
  ),
  ("back.svg", include_bytes!("../../../assets/icons/back.svg")),
  (
    "bell.svg",
    include_bytes!("../../../assets/taskbar/bell.svg"),
  ),
  (
    "lock.svg",
    include_bytes!("../../../assets/taskbar/lock.svg"),
  ),
  (
    "tray.svg",
    include_bytes!("../../../assets/taskbar/tray.svg"),
  ),
  (
    "chevron.svg",
    include_bytes!("../../../assets/icons/chevron.svg"),
  ),
  (
    "close.svg",
    include_bytes!("../../../assets/icons/close.svg"),
  ),
  ("pin.svg", include_bytes!("../../../assets/icons/pin.svg")),
  (
    "unpin.svg",
    include_bytes!("../../../assets/icons/unpin.svg"),
  ),
  (
    "newwindow.svg",
    include_bytes!("../../../assets/icons/newwindow.svg"),
  ),
  (
    "window.svg",
    include_bytes!("../../../assets/icons/window.svg"),
  ),
  (
    "program.svg",
    include_bytes!("../../../assets/icons/program.svg"),
  ),
  (
    "folder.svg",
    include_bytes!("../../../assets/icons/folder.svg"),
  ),
  (
    "performance.svg",
    include_bytes!("../../../assets/icons/performance.svg"),
  ),
];

/// The settings as they were left.
#[expect(
  clippy::struct_excessive_bools,
  reason = "each is about something else"
)]
struct Choices {
  /// The tray is apart.
  apart: bool,
  /// What becomes of the bar.
  when: When,
  /// Other programs' icons are on it.
  icons: bool,
  /// Each bar shows the windows of all screens.
  all: bool,
  /// The pointer on an app shows its windows, not only its name.
  peek: bool,
  /// What plays is shown beside the apps.
  widgets: bool,
  /// The weather is, too, for this place and in these degrees.
  weather: bool,
  place: Option<Place>,
  degrees: Degrees,
  /// A click on Start opens Windows' own.
  theirs: bool,
  /// The Windows key opens ours.
  win_key: bool,
  /// With a number, it opens the app at that place.
  digits: bool,
  /// Alt+Tab opens our switcher.
  alt_tab: bool,
  /// Which of the panels are one.
  together: Together,
  /// The screens where the space is kept free though it is tucked elsewhere.
  kept_free: Vec<String>,
}

fn choices() -> Choices {
  let apart = SETTINGS.get(TRAY).is_some_and(|v| v == "apart");
  let when = SETTINGS.get(WHEN);
  let when = When::ALL
    .into_iter()
    .find(|w| Some(w.id()) == when.as_deref());
  Choices {
    apart,
    when: when.unwrap_or_default(),
    icons: SETTINGS.get(THEIRS).is_none_or(|v| v != "windows"),
    all: SETTINGS.get(APPS).is_some_and(|v| v == "all"),
    peek: SETTINGS.get(PEEK).is_some_and(|v| v == "windows"),
    widgets: SETTINGS.get(WIDGETS).is_none_or(|v| v != "off"),
    weather: SETTINGS.is_on(WEATHER),
    place: SETTINGS.get(PLACE).and_then(|p| Place::of(&p)),
    degrees: {
      let kept = SETTINGS.get(DEGREES);
      let mut all = Degrees::ALL.into_iter();
      all
        .find(|d| Some(d.id()) == kept.as_deref())
        .unwrap_or_default()
    },
    theirs: SETTINGS.get(OPENS).is_some_and(|v| v == "windows"),
    win_key: SETTINGS.get(WIN_KEY).is_none_or(|v| v != "off"),
    digits: SETTINGS.get(DIGITS).is_none_or(|v| v != "off"),
    alt_tab: SETTINGS.get(ALT_TAB).is_none_or(|v| v != "off"),
    together: {
      let kept = SETTINGS.get(PANELS);
      let mut all = Together::ALL.into_iter();
      all
        .find(|t| Some(t.id()) == kept.as_deref())
        .unwrap_or_default()
    },
    kept_free: SETTINGS
      .get(KEPT_FREE)
      .map(|all| all.split(';').map(Into::into).collect())
      .unwrap_or_default(),
  }
}

impl Plugin for Bar {
  fn about(&self) -> About {
    About::background("taskbar", "Taskbar", 5)
  }

  fn controls(&self) -> Vec<Control> {
    let Choices {
      apart,
      when,
      icons,
      all,
      peek,
      widgets,
      weather,
      degrees,
      together,
      theirs: start,
      win_key,
      digits,
      alt_tab,
      ..
    } = choices();
    let rests = ["Its name", "Its windows, live"];
    let whose = ["Open on that screen", "Open on any screen"];
    let theirs = ["In this taskbar", "In Windows' own taskbar"];
    let tray = ["Together with the apps", "Apart, in the corner"];
    vec![
      Control::act(LENT, "tray", LEND),
      Control::choice(APPS, "Each screen shows apps", &whose, usize::from(all)).apart(),
      Control::choice(PEEK, "Resting on an app shows", &rests, usize::from(peek)),
      Control::switch(WIDGETS, "Show what is playing", widgets),
      Control::switch(WEATHER, "Show the weather", weather),
      Control::choice(
        DEGREES,
        "Temperatures",
        &Degrees::ALL.map(Degrees::label),
        degrees as usize,
      ),
      Control::choice(
        OPENS,
        "A click on Start opens",
        &["Winoxide's menu", "Windows' own"],
        usize::from(start),
      ),
      Control::switch(WIN_KEY, "The Windows key opens Winoxide's menu", win_key),
      Control::switch(DIGITS, "Windows+1 to 9 open the apps on the bar", digits),
      Control::switch(
        ALT_TAB,
        "Alt+Tab shows windows in Winoxide's switcher",
        alt_tab,
      ),
      Control::choice(
        PANELS,
        "A click on the tray opens",
        &Together::ALL.map(Together::label),
        together as usize,
      ),
      Control::choice(TRAY, "Tray and date", &tray, usize::from(apart)),
      Control::choice(
        WHEN,
        "When a window needs the space",
        &When::ALL.map(When::label),
        when as usize,
      ),
      Control::choice(THEIRS, "Tray icons", &theirs, usize::from(!icons)),
    ]
  }

  fn set(&self, control: &'static str, value: Value) -> Result<(), String> {
    let done = match (control, value) {
      (APPS, Value::At(at)) => SETTINGS.put(APPS, if at == 1 { "all" } else { "own" }),
      (PEEK, Value::At(at)) => SETTINGS.put(PEEK, if at == 1 { "windows" } else { "name" }),
      (WIDGETS, Value::On(on)) => SETTINGS.put(WIDGETS, if on { "on" } else { "off" }),
      (WEATHER, Value::On(on)) => SETTINGS.put(WEATHER, if on { "on" } else { "off" }),
      (DEGREES, Value::At(at)) => SETTINGS.put(DEGREES, Degrees::at(at).id()),
      (OPENS, Value::At(at)) => SETTINGS.put(OPENS, if at == 1 { "windows" } else { "ours" }),
      (WIN_KEY, Value::On(on)) => SETTINGS.put(WIN_KEY, if on { "on" } else { "off" }),
      (DIGITS, Value::On(on)) => SETTINGS.put(DIGITS, if on { "on" } else { "off" }),
      (ALT_TAB, Value::On(on)) => SETTINGS.put(ALT_TAB, if on { "on" } else { "off" }),
      (PANELS, Value::At(at)) => SETTINGS.put(PANELS, Together::at(at).id()),
      (TRAY, Value::At(at)) => SETTINGS.put(TRAY, if at == 1 { "apart" } else { "together" }),
      (WHEN, Value::At(at)) => SETTINGS.put(WHEN, When::at(at).id()),
      (THEIRS, Value::At(at)) => SETTINGS.put(THEIRS, if at == 1 { "windows" } else { "here" }),
      _ => Ok(()),
    };
    done.map_err(|e| e.to_string())
  }

  fn run(&self, link: Link) {
    gpui_platform::application()
      .with_assets(lithe::Assets::new(ICONS))
      .with_quit_mode(QuitMode::Explicit)
      .run(move |cx| live(link, cx));
  }
}

/// From being switched on to being switched off.
fn live(link: Link, cx: &mut gpui::App) {
  lithe::platform::steady_text(cx);
  lithe::text_field::bind_keys(cx);
  let (events, heard) = async_channel::unbounded();
  let started = sys::Aside::put(events.clone()).and_then(|aside| {
    let watch = sys::Watch::start(events.clone(), aside.tell())?;
    Ok((aside, watch))
  });
  let (aside, watch) = match started {
    Ok(started) => started,
    Err(e) => {
      link.give_up(&format!("It could not start: {e}"));
      return cx.quit();
    }
  };
  let state = cx.new(|cx| State::new(link.home(), aside, events, choices(), cx));
  let (over, gave_up) = async_channel::bounded::<String>(1);
  let told = state.downgrade();
  let hearing = cx.spawn(async move |cx| {
    while let Ok(event) = heard.recv().await {
      if let sys::Event::GaveUp(why) = event {
        let _ = over.try_send(why);
        return;
      }
      if told.update(cx, |s, cx| s.heard(event, cx)).is_err() {
        return;
      }
    }
  });
  // Development: a timed script of actions (see `State::demo`).
  if let Ok(script) = std::env::var("TASKBAR_DEMO") {
    lithe::script::run(state.downgrade(), &script, cx, State::demo);
  }
  cx.spawn(async move |cx| {
    let orders = async {
      while let Some((control, value)) = link.next().await {
        state.update(cx, |s, cx| match (control, value) {
          (APPS, Value::At(at)) => s.show_all(at == 1, cx),
          (LENT, _) => s.lend(),
          (PEEK, Value::At(at)) => s.show_windows(at == 1, cx),
          (WIDGETS, Value::On(on)) => s.show_widgets(on, cx),
          (WEATHER, Value::On(on)) => s.show_weather(on, cx),
          (DEGREES, Value::At(at)) => s.measure(Degrees::at(at), cx),
          (OPENS, Value::At(at)) => s.open_with(at == 1, s.win_key, cx),
          (WIN_KEY, Value::On(on)) => s.open_with(s.theirs, on, cx),
          (DIGITS, Value::On(on)) => s.take_digits(on, cx),
          (ALT_TAB, Value::On(on)) => s.take_alt_tab(on, cx),
          (PANELS, Value::At(at)) => s.together = Together::at(at),
          (TRAY, Value::At(at)) => s.choose(at == 1, s.when, cx),
          (WHEN, Value::At(at)) => s.choose(s.apart, When::at(at), cx),
          (THEIRS, Value::At(at)) => s.take_icons(at == 0, cx),
          _ => {}
        });
      }
      None
    };
    let refused = async { gave_up.recv().await.ok() };
    if let Some(why) = first(orders, refused).await {
      link.give_up(&why);
    }
    drop(hearing);
    drop(watch);
    let rest = state.update(cx, |s, _| s.end());
    cx.update(|cx| {
      for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| window.remove_window());
      }
    });
    // Windows' taskbar is back before another run may put it aside.
    cx.background_spawn(async move { rest.end() }).await;
    cx.update(|cx| cx.quit());
  })
  .detach();
}

/// What the first of the two says; the other is dropped.
async fn first<T>(a: impl Future<Output = T>, b: impl Future<Output = T>) -> T {
  let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
  std::future::poll_fn(|cx| match a.as_mut().poll(cx) {
    std::task::Poll::Pending => b.as_mut().poll(cx),
    done @ std::task::Poll::Ready(_) => done,
  })
  .await
}
