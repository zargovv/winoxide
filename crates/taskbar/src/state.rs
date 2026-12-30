//! What all bars share: the windows there are, the pins, the icons, the
//! clock. Each screen's bar only draws it.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_channel::Sender as Events;
use gpui::{
  AppContext as _, Bounds, Context, Point, RenderImage, SharedString, Task,
  WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
  size,
};
use icons::Icon;
use lithe::platform::desktop::{self, Monitor};
use plugin::{At, Home, PartOfScreen, Sign};

use crate::Choices;
use crate::apps::{App, goes_by_id, is_file};
use crate::bar::View;
use crate::board::{Board, Folder, Tile, Which};
use crate::brought::{Stock, missing};
use crate::buttons::{AppButton, Buttons};
use crate::media::{Ask, Can, Cover, Guess, Media, Stage, belongs, ordered};
use crate::mica::material;
use crate::model::{Entry, Order, Pin, Seen, Win, arrange, entries, read_pins, write_pins};
use crate::notice::{Notice, Places, Press};
use crate::panel::Together;
use crate::plan::{HEIGHT, MARGIN};
use crate::queue::{Give, queue};
use crate::switching::AltTab;
use crate::sys::{
  self, Aside, End, Event, Layout, Layouts, Linked, Links, Listener, Mixer, Mode, Net, Network,
  Notes, Now, Player, Radio, SYSTEM, Sound, Tray, Voice, Volume, WinKey,
};
use crate::told::{Progress, Tales};
use crate::weather::Weather;

const PINS: &str = "taskbar-pins.txt";
/// The apps in Start ([`Board`]).
const STARTERS: &str = "start-pins.txt";
/// The list of apps is asked for again after this.
const STALE: Duration = Duration::from_secs(20);
const PLACES: &str = "taskbar-tray.txt";
/// One of our own apps.
pub struct Ours {
  /// As its windows call themselves.
  pub id: &'static str,
  /// As Winoxide calls it.
  pub app: &'static str,
  pub name: &'static str,
  /// Its icon in our program.
  pub icon: u16,
  /// Offered in Start, and on the bar at first. The Viewer isn't: it shows
  /// a file, and has nothing to show without one.
  pub listed: bool,
}

/// Our own apps: their windows have our icons and names, not the program's.
pub const OURS: [Ours; 4] = [
  Ours {
    id: "Winoxide.Explorer",
    app: "explorer",
    name: "Explorer",
    icon: 2,
    listed: true,
  },
  Ours {
    id: "Winoxide.TaskManager",
    app: "tasks",
    name: "Task Manager",
    icon: 3,
    listed: true,
  },
  Ours {
    id: "Winoxide.Viewer",
    app: "viewer",
    name: "Viewer",
    icon: 7,
    listed: false,
  },
  Ours {
    id: "Winoxide.Editor",
    app: "editor",
    name: "Editor",
    icon: 9,
    listed: true,
  },
];

/// One of ours, by the name its windows go by.
pub fn ours(id: &str) -> Option<&'static Ours> {
  OURS.iter().find(|o| o.id == id)
}
/// How tall a bar's window is: room for its menus.
const TALL: f32 = 560.0;
/// How large the icons are on the bar.
pub const ICON: f32 = 24.0;
/// Settings change several at a time.
const CHANGED: Duration = Duration::from_millis(400);
/// How long Windows may take to do what the user asked for.
const LATE: Duration = Duration::from_secs(5);
/// So many icons are looked up at a time.
const LOOKERS: usize = 4;
/// And to find a device that may be off.
const JOINS: Duration = Duration::from_secs(12);
/// How large icons are among those in Start.
pub const LARGE: f32 = 32.0;
/// How long what was paused stays in the widget.
const PAUSED: Duration = Duration::from_secs(300);
/// How long a program may take to pause, or to play on.
const PATIENCE: Duration = Duration::from_millis(2500);
/// A cover that is gone is still drawn for a moment.
const FADED: Duration = Duration::from_secs(2);
/// Monitors that change do so several times in a row.
const SETTLED: Duration = Duration::from_millis(800);
/// How often it is looked whether a game still has a screen, where the bars
/// wait for it to be done.
const GAME: Duration = Duration::from_secs(1);

/// What the user asked Windows for.
#[derive(Clone, Copy)]
enum Wish {
  Radio(Radio, bool),
  Mode(Mode),
}

/// A screen by where it is among the others: another arrangement is asked
/// anew.
fn named(monitor: &Monitor) -> String {
  let at = monitor.rect.origin;
  format!("{},{}", at.x.round(), at.y.round())
}

/// What becomes of the bar when a window needs its space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
  #[default]
  Tuck,
  Keep,
  Stretch,
}

impl When {
  pub const ALL: [Self; 3] = [Self::Tuck, Self::Keep, Self::Stretch];

  pub fn at(at: usize) -> Self {
    Self::ALL.get(at).copied().unwrap_or_default()
  }

  pub fn id(self) -> &'static str {
    match self {
      Self::Tuck => "tuck",
      Self::Keep => "keep",
      Self::Stretch => "stretch",
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Self::Tuck => "Tuck the taskbar away",
      Self::Keep => "Keep its space free",
      Self::Stretch => "Stretch it, if maximized",
    }
  }
}

/// A picture for each density there is, by its side in pixels: drawn at just
/// that size, it is as sharp as it was made.
#[derive(Clone, Default)]
pub struct Pictures(Vec<(u32, Arc<RenderImage>)>);

impl Pictures {
  fn of(icons: Vec<icons::Icon>) -> Self {
    let each = icons.into_iter();
    Self(
      each
        .filter_map(|i| Some((i.side, look::picture(i)?)))
        .collect(),
    )
  }

  #[must_use]
  pub fn at(&self, logical: f32, scale: f32) -> Option<Arc<RenderImage>> {
    let side = (logical * scale).round() as u32;
    let closest = self.0.iter().min_by_key(|(s, _)| s.abs_diff(side));
    closest.map(|(_, p)| p.clone())
  }
}

/// What an app looks like.
#[derive(Clone, Default)]
pub struct Known {
  pub icon: Pictures,
  pub name: SharedString,
}

/// What a program plays, and its cover.
#[derive(Clone)]
pub struct Playing {
  pub media: Media,
  pub picture: Option<Arc<RenderImage>>,
  /// Whose it is, if there is more than one.
  pub app: Option<String>,
}

/// The material of one screen, for dark and for light.
pub type Material = [Arc<RenderImage>; 2];

/// What is looked up: an app, its program, and how large its icon is to be.
type Asked = (String, String, Vec<u32>);

/// What is left to be put back once the bars are gone.
pub struct Rest(Option<Tray>, Option<Aside>, Option<Network>, Option<Player>);

impl Rest {
  /// Waits for other programs: not on a window's thread.
  pub fn end(self) {
    let Self(tray, aside, network, player) = self;
    drop(player);
    drop(network);
    drop(tray);
    if let Some(aside) = aside {
      aside.end();
    }
  }
}

/// The picture on a button, if it has one.
pub type Face = Option<Arc<RenderImage>>;

#[expect(
  clippy::struct_excessive_bools,
  reason = "each is about something else"
)]
pub struct State {
  pub home: Arc<dyn Home>,
  aside: Option<Aside>,
  pub sound: Option<Sound>,
  pub seen: Seen,
  order: Order,
  pub pins: Vec<Pin>,
  pub known: HashMap<String, Known>,
  asked: Give<Asked>,
  /// The sides icons are needed in.
  sides: Vec<u32>,
  pub(crate) events: Events<Event>,
  tray: Option<Tray>,
  /// Other programs' icons are to be shown here, and Windows' bar is aside.
  pub(crate) wanted: (bool, bool),
  pub notices: Vec<Notice>,
  pub places: Places,
  /// What apps tell on their icons, with the pictures of that.
  tales: Tales,
  badges: Vec<(Arc<Icon>, Arc<RenderImage>)>,
  /// The buttons apps have for their windows, with their pictures. Those that
  /// were replaced last may still be on the screen.
  pub buttons: HashMap<isize, Vec<(AppButton, Face)>>,
  replaced: Vec<Arc<RenderImage>>,
  pub pictures: HashMap<u64, (Arc<icons::Icon>, Arc<RenderImage>)>,
  network: Option<Network>,
  pub player: Option<Player>,
  pub media: Vec<Media>,
  covers: HashMap<String, (Arc<Cover>, Arc<RenderImage>)>,
  /// Their places, by the names their programs have.
  sources: Vec<String>,
  stage: Stage,
  leaving: Task<()>,
  /// What the user just asked of one of them, and what gives up on it.
  guess: Option<Guess>,
  guessing: Task<()>,
  /// The widgets are to be there.
  widgets: bool,
  pub weather: Weather,
  pub net: Net,
  /// By the index of its screen.
  pub materials: Vec<Material>,
  /// The wallpaper these were made from.
  paper: Option<SystemTime>,
  painting: Task<()>,
  pub now: Now,
  pub volume: Option<Volume>,
  pub mixer: Mixer,
  /// The screen whose bar shows it.
  mixed: Option<usize>,
  pub links: Links,
  /// Tells of them while a bar shows them, and the screen of that.
  linked: Option<(usize, Linked)>,
  /// What the user did a moment ago: what is told late doesn't take it back.
  wish: Option<(Wish, Instant)>,
  /// Which of the panels are one.
  pub together: Together,
  /// All apps there are, when they were asked for, and which are in Start.
  pub apps: Arc<Vec<App>>,
  pub listed: bool,
  asked_at: Option<Instant>,
  listing: Task<()>,
  pub board: Board,
  /// The user hasn't chosen those yet.
  unchosen: bool,
  /// Icons that are there in the size Start has them, too.
  large: HashSet<String>,
  /// Start is Windows' own.
  pub theirs: bool,
  /// The Windows key opens ours, and with a number what is there on the bar.
  /// And what listens for it.
  pub win_key: bool,
  digits: bool,
  listener_of_key: Option<WinKey>,
  pub(crate) tabs: AltTab,
  /// A test: the session isn't ended.
  dry: bool,
  /// Hibernate is offered: Windows has it switched on.
  pub can_hibernate: bool,
  /// A Bluetooth device that is to be connected, or not.
  joining: Option<(u128, bool, Instant)>,
  pub notes: Notes,
  listener: Option<Listener>,
  /// The screen whose bar shows them, and when the latest that was seen came.
  noting: Option<usize>,
  pub noted: i64,
  /// Those just taken away.
  gone: Option<(Vec<u32>, Instant)>,
  /// They are made up, for a picture.
  faked: bool,
  /// What the keyboard types.
  pub layouts: Layouts,
  /// What other plugins have going on.
  pub signs: Vec<Sign>,
  pub apart: bool,
  pub when: When,
  /// The screens where its space is kept free anyway.
  kept_free: Vec<String>,
  /// Each bar shows the windows of all screens.
  all: bool,
  /// Windows' own bar is out.
  pub lent: bool,
  /// Resting on an app shows its windows.
  pub peek: bool,
  pub bars: Vec<(Monitor, WindowHandle<View>, isize)>,
  /// Bars being made, for the latest set of screens.
  opening: Task<()>,
  /// All of them are where they belong.
  opened: bool,
  _clock: Task<()>,
  _signs: Task<()>,
  pub(crate) stock: Stock,
  _learning: Task<()>,
}

impl State {
  pub fn new(
    home: Arc<dyn Home>,
    aside: Aside,
    events: Events<Event>,
    Choices {
      apart,
      when,
      kept_free,
      icons,
      all,
      peek,
      widgets,
      weather,
      place,
      degrees,
      together,
      theirs,
      win_key,
      digits,
      alt_tab,
    }: Choices,
    cx: &mut Context<Self>,
  ) -> Self {
    let pins = kept_pins();
    let places = settings::path(PLACES).and_then(|f| std::fs::read_to_string(f).ok());
    let board = settings::path(STARTERS).and_then(|f| std::fs::read_to_string(f).ok());
    let board = board.map(|t| Board::of(&t));
    let places = places.map(|t| Places::of(&t)).unwrap_or_default();
    let sound = Sound::start(events.clone());
    if let Err(e) = &sound {
      eprintln!("taskbar: no volume: {e}");
    }
    // A check of ours doesn't look at what the user plays.
    let check = std::env::var("WINOXIDE_TASKBAR").is_ok_and(|v| v == "leave");
    let (player, listener) = Self::ears(check, &events);
    let (asked, learning) = Self::learning(cx);
    let mut state = Self {
      home,
      aside: Some(aside),
      sound: sound.ok(),
      seen: Seen::default(),
      order: Order::default(),
      pins,
      known: HashMap::new(),
      asked,
      sides: sides(ICON),
      network: Some(Network::start(events.clone())),
      player,
      media: Vec::new(),
      covers: HashMap::new(),
      sources: Vec::new(),
      stage: Stage::default(),
      leaving: Task::ready(()),
      guess: None,
      guessing: Task::ready(()),
      widgets,
      weather: Weather::new(weather, place, degrees),
      events,
      tray: None,
      wanted: (icons, false),
      notices: Vec::new(),
      places,
      tales: Tales::default(),
      badges: Vec::new(),
      buttons: HashMap::new(),
      replaced: Vec::new(),
      pictures: HashMap::new(),
      net: Net::default(),
      materials: Vec::new(),
      paper: None,
      painting: Task::ready(()),
      now: sys::now(),
      volume: None,
      mixer: Mixer::default(),
      mixed: None,
      links: Links::default(),
      linked: None,
      wish: None,
      together,
      apps: Arc::default(),
      listed: false,
      asked_at: None,
      listing: Task::ready(()),
      unchosen: board.is_none(),
      board: board.unwrap_or_default(),
      large: HashSet::new(),
      theirs,
      win_key,
      digits,
      listener_of_key: None,
      tabs: AltTab::new(alt_tab),
      dry: check,
      can_hibernate: false,
      joining: None,
      notes: Notes::default(),
      listener,
      noting: None,
      // Older ones are there, but aren't news.
      noted: SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |n| n.as_secs() as i64),
      gone: None,
      faked: false,
      layouts: Layouts::default(),
      signs: Vec::new(),
      apart,
      when,
      kept_free,
      all,
      peek,
      lent: false,
      bars: Vec::new(),
      opening: Self::open(Duration::ZERO, cx),
      opened: false,
      _clock: Self::clock(cx),
      _signs: Self::watch_signs(cx),
      stock: Stock::new(cx),
      _learning: learning,
    };
    // Looked at once, so that the panel has something to show at first.
    drop(Linked::start(Links::default(), state.events.clone()));
    state.learn();
    state.tend_weather(cx);
    Self::learn_power(cx);
    state.paint(Duration::ZERO, cx);
    state
  }

  /// Asks whether hibernating is switched on; it can change at any time, so
  /// also whenever the ways to leave are shown.
  pub fn learn_power(cx: &mut Context<Self>) {
    let asked = cx.background_spawn(async { sys::can_hibernate() });
    cx.spawn(async move |this, cx| {
      let can = asked.await;
      this
        .update(cx, |s, cx| {
          if s.can_hibernate != can {
            s.can_hibernate = can;
            cx.notify();
          }
        })
        .ok();
    })
    .detach();
  }

  /// What tells of music and of notifications.
  fn ears(check: bool, events: &Events<Event>) -> (Option<Player>, Option<Listener>) {
    let player = (!check).then(|| Player::start(events.clone()));
    let player = player.transpose().unwrap_or_else(|e| {
      eprintln!("taskbar: not told what plays: {e}");
      None
    });
    let hears = !check || std::env::var("TASKBAR_NOTES").is_ok();
    let listener = hears.then(|| Listener::start(events.clone()));
    let listener = listener.transpose().unwrap_or_else(|e| {
      eprintln!("taskbar: no notifications: {e}");
      None
    });
    (player, listener)
  }

  fn watch_signs(cx: &mut Context<Self>) -> Task<()> {
    let told = Sign::watch();
    cx.spawn(async move |this, cx| {
      loop {
        let seen = this.update(cx, |s, cx| {
          s.signs = Sign::all();
          cx.notify();
        });
        if seen.is_err() || told.recv().await.is_err() {
          return;
        }
      }
    })
  }

  /// The clock moves with the minute, and nothing in between.
  fn clock(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      loop {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let into = now.map_or(0, |n| n.as_millis() % 60_000);
        let left = Duration::from_millis(60_050 - into as u64);
        cx.background_executor().timer(left).await;
        if this.update(cx, Self::tick).is_err() {
          return;
        }
      }
    })
  }

  fn tick(&mut self, cx: &mut Context<Self>) {
    let now = sys::now();
    if now != self.now {
      self.now = now;
      cx.notify();
    }
    self.tend_weather(cx);
    // A slide show of wallpapers says nothing.
    if sys::papered() != self.paper {
      self.paint(Duration::ZERO, cx);
    }
  }

  /// Makes the bars' material anew, from what the wallpaper is now.
  fn paint(&mut self, after: Duration, cx: &mut Context<Self>) {
    self.paper = sys::papered();
    self.painting = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(after).await;
      let (tell, made) = async_channel::bounded(1);
      let thread = std::thread::Builder::new().name("taskbar-paper".into());
      let began = thread.spawn(move || {
        let screens = desktop::monitors();
        let rects: Vec<Bounds<f32>> = screens.iter().map(|m| m.rect).collect();
        let all = sys::around(&rects);
        let made: Vec<_> = screens
          .iter()
          .filter_map(|m| {
            let paper = sys::paper(m.rect, all)?;
            Some([true, false].map(|dark| material(&paper, m.rect, m.scale, dark)))
          })
          .collect();
        let _ = tell.send_blocking(made);
      });
      if began.is_err() {
        return;
      }
      let Ok(made) = made.recv().await else { return };
      let pictures = made.into_iter().filter_map(|both| {
        let [dark, light] = both.map(|(w, h, bgra)| look::painted(w, h, bgra));
        Some([dark?, light?])
      });
      let pictures: Vec<Material> = pictures.collect();
      this
        .update(cx, |s, cx| {
          for old in std::mem::replace(&mut s.materials, pictures) {
            for picture in old {
              cx.drop_image(picture, None);
            }
          }
          cx.notify();
        })
        .ok();
    });
  }

  /// Other programs' icons, as they are now.
  fn noticed(&mut self, now: Vec<Notice>, cx: &mut Context<Self>) {
    let mut old = std::mem::take(&mut self.pictures);
    for n in &now {
      let Some(icon) = &n.icon else { continue };
      let same = old.remove(&n.id);
      let same = same.filter(|(was, picture)| {
        let same = Arc::ptr_eq(was, icon);
        if !same {
          cx.drop_image(picture.clone(), None);
        }
        same
      });
      let picture = same
        .map(|(_, p)| p)
        .or_else(|| look::picture((**icon).clone()));
      if let Some(picture) = picture {
        self.pictures.insert(n.id, (icon.clone(), picture));
      }
    }
    for (_, picture) in old.into_values() {
      cx.drop_image(picture, None);
    }
    self.places.note(&now);
    self.notices = now;
  }

  /// What opens which Start.
  pub fn open_with(&mut self, theirs: bool, win_key: bool, cx: &mut Context<Self>) {
    (self.theirs, self.win_key) = (theirs, win_key);
    self.tend_key(cx);
    self.tell_shelf();
  }

  /// The Windows key with a number is for the apps here, or for Windows' own.
  pub fn take_digits(&mut self, on: bool, cx: &mut Context<Self>) {
    self.digits = on;
    self.tend_key(cx);
  }

  /// Listens for the Windows key only where something here opens with it.
  fn tend_key(&mut self, cx: &mut Context<Self>) {
    let on = (self.win_key && !self.theirs || self.digits) && self.wanted.1;
    if on && self.listener_of_key.is_none() {
      match WinKey::start(self.events.clone()) {
        Ok(key) => self.listener_of_key = Some(key),
        Err(e) => {
          let what = "The Windows key is Windows' own";
          self.home.say(what, &e.to_string());
        }
      }
    } else if !on && let Some(key) = self.listener_of_key.take() {
      cx.background_spawn(async move { drop(key) }).detach();
    }
    self.ask_key();
  }

  /// Beside Windows' own bar, the key is Windows'. So it is while Windows' own
  /// Start or search is open: it closes them. Over something that fills a
  /// screen, a game too, it opens ours, as Windows' would open there.
  fn ask_key(&self) {
    let there = self.listener_of_key.is_some() && !self.lent;
    let start = self.win_key && !self.theirs && !self.seen.start;
    WinKey::ask(there && start, there && self.digits);
  }

  /// The bars there are, that on the screen with the pointer first.
  fn nearest(&self) -> Vec<WindowHandle<View>> {
    let at = desktop::cursor().unwrap_or_default();
    let mut bars: Vec<_> = self.bars.iter().map(|(m, w, _)| (m, *w)).collect();
    bars.sort_by_key(|(m, _)| !m.rect.contains(&at));
    bars.into_iter().map(|(_, w)| w).collect()
  }

  /// The Windows key with a number, from 0 on: the app at that place on the
  /// bar, or another window of it.
  fn digit_pressed(&self, at: usize, another: bool, cx: &mut Context<Self>) {
    let bar = self.nearest().into_iter().next();
    cx.defer(move |cx| {
      if let Some(bar) = bar {
        let _ = bar.update(cx, |v, _, cx| v.press_app(at, another, cx));
      }
    });
  }

  /// Opens Start on the screen with the pointer, or closes it where it is.
  fn start_pressed(&self, cx: &mut Context<Self>) {
    let bars = self.nearest();
    cx.defer(move |cx| {
      let open = |w: &&WindowHandle<View>| w.read(cx).is_ok_and(View::starts);
      let Some(bar) = bars.iter().find(open).or(bars.first()) else {
        return;
      };
      bar.update(cx, View::toggle_start).ok();
    });
  }

  fn take_buttons(&mut self, now: Buttons, cx: &mut Context<Self>) {
    for old in std::mem::take(&mut self.replaced) {
      cx.drop_image(old, None);
    }
    let old = std::mem::take(&mut self.buttons).into_values().flatten();
    let mut old: Vec<_> = old
      .filter_map(|(b, picture)| Some((b.icon?, picture?)))
      .collect();
    let mut dressed = |button: AppButton| {
      let picture = button.icon.as_ref().and_then(|icon| {
        match old.iter().position(|(was, _)| Arc::ptr_eq(was, icon)) {
          Some(at) => Some(old.swap_remove(at).1),
          None => look::picture((**icon).clone()),
        }
      });
      (button, picture)
    };
    self.buttons = now
      .into_iter()
      .map(|(id, all)| (id, all.into_iter().map(&mut dressed).collect()))
      .collect();
    self.replaced = old.into_iter().map(|(_, picture)| picture).collect();
  }

  /// What apps show on their icons has changed.
  fn take_told(&mut self, now: Tales, cx: &mut Context<Self>) {
    let mut old = std::mem::take(&mut self.badges);
    for icon in now.badges() {
      let known = old.iter().position(|(was, _)| Arc::ptr_eq(was, icon));
      let picture = match known {
        Some(at) => Some(old.swap_remove(at).1),
        None => look::picture((**icon).clone()),
      };
      let picture = picture.map(|p| (icon.clone(), p));
      self.badges.extend(picture);
    }
    // They may still be fading out: those before them aren't anymore.
    if !old.is_empty() {
      for older in std::mem::take(&mut self.replaced) {
        cx.drop_image(older, None);
      }
    }
    self.replaced.extend(old.into_iter().map(|(_, p)| p));
    self.tales = now;
  }

  /// How far an app is with something, and the picture it has on its icon.
  #[must_use]
  pub fn told(&self, entry: &Entry) -> (Option<Progress>, Face) {
    let told = self.tales.of(&[&*entry.here, &*entry.elsewhere].concat());
    let badge = told.badge.and_then(|b| {
      let mut all = self.badges.iter();
      all.find(|(icon, _)| Arc::ptr_eq(icon, &b))
    });
    (told.progress, badge.map(|(_, picture)| picture.clone()))
  }

  /// The buttons an app's window has now, but for those that are there anyway
  /// beside what it `plays`.
  #[must_use]
  pub fn keys_of(&self, window: isize, plays: Option<&Playing>) -> Vec<(AppButton, Face)> {
    let all = self.buttons.get(&window).into_iter().flatten();
    let twice = |b: &AppButton| plays.is_some_and(|p| b.is_in(p.media.can));
    all
      .filter(|(b, _)| !b.is_hidden() && !twice(b))
      .cloned()
      .collect()
  }

  /// A window of this app here has buttons of its own.
  #[must_use]
  pub fn keyed(&self, entry: &Entry) -> bool {
    let plays = self.playing_in(entry);
    let mut here = entry.here.iter();
    here.any(|id| !self.keys_of(*id, plays.as_ref()).is_empty())
  }

  /// A button of an app's window was pressed.
  pub fn press_button(&self, window: isize, id: u32) {
    if let Err(why) = sys::press_button(window, id) {
      self.home.say("This app can't be reached", &why);
    }
  }

  /// Shows other programs' icons here, or leaves them to Windows.
  pub fn take_icons(&mut self, here: bool, cx: &mut Context<Self>) {
    self.wanted.0 = here;
    self.tend(cx);
    cx.notify();
  }

  fn tend(&mut self, cx: &mut Context<Self>) {
    let on = self.wanted == (true, true);
    if on && self.tray.is_none() {
      match Tray::start(self.events.clone()) {
        Ok(tray) => {
          sys::watch_tray(Some(tray.nudge()));
          self.tray = Some(tray);
        }
        Err(e) => self.home.say("No icons of other programs", &e.to_string()),
      }
    } else if !on && let Some(tray) = self.tray.take() {
      sys::watch_tray(None);
      self.noticed(Vec::new(), cx);
      self.take_buttons(Buttons::new(), cx);
      self.take_told(Tales::default(), cx);
      cx.background_spawn(async move { drop(tray) }).detach();
    }
  }

  /// Whether other programs' icons are shown here.
  #[must_use]
  pub fn has_tray(&self) -> bool {
    self.tray.is_some()
  }

  /// The icons on the bar, and those in the popup.
  #[must_use]
  pub fn icons(&self) -> (Vec<Notice>, Vec<Notice>) {
    self.places.sorted(&self.notices)
  }

  pub fn press(&self, id: u64, press: Press, place: Bounds<f32>) {
    let Some(tray) = &self.tray else { return };
    let at = desktop::cursor().unwrap_or(place.origin);
    if let Err(why) = tray.press(id, press, at, place)
      && press != Press::Over
    {
      self.home.say("This program can't be reached", &why);
    }
  }

  /// Puts a tray icon before another, or last, on the bar or in the popup.
  pub fn place(&mut self, key: &str, on_bar: bool, before: Option<&str>, cx: &mut Context<Self>) {
    let mut places = self.places.clone();
    places.put(key, on_bar, before);
    if places != self.places {
      self.places = places;
      cx.notify();
    }
  }

  pub fn keep_places(&self, cx: &Context<Self>) {
    self.keep(PLACES, self.places.text(), cx);
  }

  pub fn arrange(&mut self, app: &str, before: Option<&str>, cx: &mut Context<Self>) {
    if arrange(&mut self.pins, &mut self.order, app, before) {
      cx.notify();
    }
  }

  pub fn keep_pins(&self, cx: &Context<Self>) {
    self.keep(PINS, write_pins(&self.pins), cx);
  }

  fn keep(&self, file: &'static str, text: String, cx: &Context<Self>) {
    let (home, turn) = (self.home.clone(), settings::turn());
    cx.background_spawn(async move {
      if let Err(e) = settings::write_in(turn, file, &text) {
        home.say("The order was not remembered", &e.to_string());
      }
    })
    .detach();
  }

  /// Icons and names are looked up on a thread of their own, which ends when
  /// nobody can ask it any more.
  fn learning(cx: &mut Context<Self>) -> (Give<Asked>, Task<()>) {
    let (asked, todo) = queue::<Asked>();
    let (tell, learned) = async_channel::unbounded();
    // Some icons take seconds: the others don't wait for them.
    for _ in 0..LOOKERS {
      let (todo, tell) = (todo.clone(), tell.clone());
      let thread = std::thread::Builder::new()
        .name("taskbar-icons".into())
        .spawn(move || {
          icons::prepare();
          while let Some((app, program, sides)) = todo.next() {
            let found = look_up(&app, &program, &sides);
            if tell.send_blocking((app, found)).is_err() {
              return;
            }
          }
        });
      if let Err(e) = thread {
        eprintln!("taskbar: no icons: {e}");
      }
    }
    let learning = cx.spawn(async move |this, cx| {
      while let Ok((app, (icons, name))) = learned.recv().await {
        let known = Known {
          icon: Pictures::of(icons),
          name: name.into(),
        };
        let told = this.update(cx, |s, cx| {
          if let Some(old) = s.known.insert(app, known) {
            for (_, picture) in old.icon.0 {
              cx.drop_image(picture, None);
            }
          }
          cx.notify();
        });
        if told.is_err() {
          return;
        }
      }
    });
    (asked, learning)
  }

  /// Asks for the look of apps that are new here.
  fn learn(&mut self) {
    let pins = self.pins.iter().map(|p| (&p.app, &p.program));
    let windows = self.seen.windows.iter().map(|w| (&w.app, &w.program));
    let new: Vec<(String, String)> = pins
      .chain(windows)
      .filter(|(app, _)| !self.known.contains_key(*app))
      .map(|(app, program)| (app.clone(), program.clone()))
      .collect();
    for (app, program) in new {
      if self.known.insert(app.clone(), Known::default()).is_none() {
        self.asked.push((app, program, self.sides.clone()));
      }
    }
  }

  pub fn heard(&mut self, event: Event, cx: &mut Context<Self>) {
    match event {
      Event::Seen(seen) => {
        self.order.note(&seen);
        self.seen = seen;
        self.ask_key();
        self.ask_tab();
        self.note_windows(cx);
        self.learn();
      }
      Event::Time => return self.tick(cx),
      Event::Screens => {
        self.paint(SETTLED, cx);
        let sides = sides(ICON);
        if sides != self.sides {
          self.sides = sides;
          let all = self.seen.windows.iter().map(|w| (&w.app, &w.program));
          let all = all.chain(self.pins.iter().map(|p| (&p.app, &p.program)));
          let all: HashMap<_, _> = all.collect();
          for (app, program) in all {
            let asked = (app.clone(), program.clone(), self.sides.clone());
            self.asked.push(asked);
          }
          // Start asks again for what it shows.
          self.asked_at = None;
          self.large.clear();
        }
        self.opening = Self::open(SETTLED, cx);
        return;
      }
      Event::Volume(volume) => self.volume = volume,
      Event::Mixer(mixer) => self.mix(mixer),
      Event::Links(links) => self.link(links),
      Event::Notes(notes) => self.hear_notes(notes),
      Event::Layouts(layouts) => self.layouts = layouts,
      Event::Lent(lent) => {
        self.lent = lent;
        self.ask_key();
      }
      Event::Media(media) => self.heard_media(media, cx),
      Event::Network(net) if net == self.net => return,
      Event::Network(net) => {
        self.net = net;
        if net.there && net.internet {
          self.weather_again(cx);
        }
      }
      // What was still under way when it was switched off.
      Event::Tray(_) | Event::Buttons(_) | Event::Told(_) if self.tray.is_none() => return,
      Event::Tray(now) => self.noticed(now, cx),
      Event::Buttons(now) => self.take_buttons(now, cx),
      Event::Told(now) => self.take_told(now, cx),
      Event::Digit(at, another) => return self.digit_pressed(at, another, cx),
      Event::Look => return self.paint(CHANGED, cx),
      Event::Start => return self.start_pressed(cx),
      Event::Switch(turn, time) => {
        self.tabs.time = time;
        return self.turn_switch(turn, cx);
      }
      Event::Aside => {
        self.wanted.1 = true;
        self.tend(cx);
        self.tend_key(cx);
        self.tend_tab(cx);
      }
      Event::GaveUp(_) => {}
    }
    cx.notify();
  }

  pub fn choose(&mut self, apart: bool, when: When, cx: &mut Context<Self>) {
    (self.apart, self.when) = (apart, when);
    self.reserve();
    cx.notify();
  }

  /// What becomes of the bar on one of the screens.
  #[must_use]
  pub fn when_on(&self, monitor: &Monitor) -> When {
    let kept = self.kept_free.contains(&named(monitor));
    if self.when == When::Tuck && kept {
      When::Keep
    } else {
      self.when
    }
  }

  pub fn keep_free(&mut self, monitor: &Monitor, on: bool, cx: &mut Context<Self>) {
    let name = named(monitor);
    self.kept_free.retain(|m| *m != name);
    if on {
      self.kept_free.push(name);
    }
    self.reserve();
    let (all, home) = (self.kept_free.join(";"), self.home.clone());
    cx.background_spawn(async move {
      if let Err(e) = crate::SETTINGS.put(crate::KEPT_FREE, &all) {
        home.say("Not remembered for next time", &e.to_string());
      }
    })
    .detach();
    cx.notify();
  }

  pub fn show_widgets(&mut self, on: bool, cx: &mut Context<Self>) {
    self.widgets = on;
    cx.notify();
  }

  fn heard_media(&mut self, now: Vec<Media>, cx: &mut Context<Self>) {
    let mut now = ordered(now, &mut self.sources);
    self.guess.take_if(|g| g.over(&mut now));
    let mut old = std::mem::take(&mut self.covers);
    for m in &now {
      let Some(cover) = &m.cover else { continue };
      let same = old.get(&m.source);
      let same = same.is_some_and(|(was, _)| Arc::ptr_eq(was, cover));
      let kept = same.then(|| old.remove(&m.source)).flatten();
      let made = || {
        let picture = look::painted(cover.side, cover.side, cover.bgra.clone())?;
        Some((cover.clone(), picture))
      };
      if let Some(cover) = kept.or_else(made) {
        self.covers.insert(m.source.clone(), cover);
      }
    }
    let gone: Vec<_> = old.into_values().map(|(_, picture)| picture).collect();
    if !gone.is_empty() {
      cx.spawn(async move |this, cx| {
        cx.background_executor().timer(FADED).await;
        this
          .update(cx, |_, cx| {
            for picture in gone {
              cx.drop_image(picture, None);
            }
          })
          .ok();
      })
      .detach();
    }
    self.media = now;
    self.note_stage(cx);
  }

  fn with_cover(&self, media: &Media) -> Playing {
    let cover = self.covers.get(&media.source);
    Playing {
      media: media.clone(),
      picture: cover
        .map(|(_, p)| p.clone())
        .filter(|_| media.cover.is_some()),
      app: (self.media.len() > 1)
        .then(|| self.app_called(&media.source))
        .flatten(),
    }
  }

  fn mix(&mut self, mut mixer: Mixer) {
    for voice in &mixer.voices {
      let app = self.app_of(&voice.id);
      if voice.id.contains('\\') && !self.known.contains_key(app) {
        let asked = (app.to_string(), voice.id.clone(), self.sides.clone());
        self.asked.push(asked);
      }
    }
    // They keep their places, whoever plays: Windows goes last.
    mixer.voices.sort_by_key(|v| (v.id == SYSTEM, v.id.clone()));
    self.mixer = mixer;
  }

  /// The app a program is known by: that of its window, if it has one.
  #[must_use]
  pub fn app_of<'a>(&'a self, program: &'a str) -> &'a str {
    let mut all = self.seen.windows.iter();
    let own = |w: &&Win| w.program.eq_ignore_ascii_case(program) && !w.app.contains("._crx_");
    all.find(own).map_or(program, |w| &w.app)
  }

  /// A bar shows the programs that play sound, or no longer does.
  fn link(&mut self, mut now: Links) {
    if let Some((wish, at)) = self.wish {
      let same = match wish {
        Wish::Radio(radio, on) => now.radio(radio).replace(on) == Some(on),
        Wish::Mode(mode) => now.mode.replace(mode) == Some(mode),
      };
      if same || at.elapsed() > LATE {
        self.wish = None;
      }
    }
    let joined = |d: &sys::Paired| {
      self
        .joining
        .is_some_and(|(id, on, _)| d.id == id && d.connected == on)
    };
    if now.devices.iter().any(joined) {
      self.joining = None;
    }
    self.links = now;
  }

  /// The panel about connections and power is open on a screen, or not.
  pub fn show_links(&mut self, screen: usize, on: bool) {
    if !on {
      self.linked.take_if(|(at, _)| *at == screen);
    } else if let Some((at, _)) = &mut self.linked {
      *at = screen;
    } else {
      let linked = Linked::start(self.links.clone(), self.events.clone());
      self.linked = linked.ok().map(|l| (screen, l));
    }
  }

  pub fn turn(&mut self, radio: Radio, cx: &mut Context<Self>) {
    let Some(on) = self.links.radio(radio) else {
      return;
    };
    *on = !*on;
    let on = *on;
    self.wish = Some((Wish::Radio(radio, on), Instant::now()));
    if let Some((_, linked)) = &self.linked {
      linked.turn(radio, on);
    }
    cx.notify();
  }

  pub fn run_at(&mut self, mode: Mode, cx: &mut Context<Self>) {
    self.links.mode = Some(mode);
    self.wish = Some((Wish::Mode(mode), Instant::now()));
    if let Some((_, linked)) = &self.linked {
      linked.run_at(mode);
    }
    cx.notify();
  }

  pub fn show_mixer(&mut self, screen: usize, on: bool) {
    if on {
      self.mixed = Some(screen);
    } else if self.mixed == Some(screen) {
      self.mixed = None;
    }
    if let Some(sound) = &self.sound {
      sound.watch(self.mixed.is_some());
    }
  }

  /// All there is, whether or not the widget shows it.
  #[must_use]
  pub fn sources(&self) -> Vec<Playing> {
    self.media.iter().map(|m| self.with_cover(m)).collect()
  }

  /// The widget shows the one so many further on.
  pub fn turn_media(&mut self, by: i32, cx: &mut Context<Self>) {
    self.stage.turn(by, &self.media);
    self.note_stage(cx);
    cx.notify();
  }

  pub fn ask_player(&mut self, source: &str, what: Ask, cx: &mut Context<Self>) {
    self.stage.hold(source);
    if what == Ask::Toggle {
      // Seen at once. The program says so itself when it has done it.
      let last = self.guess.take();
      self.guess = Guess::toggled(&mut self.media, source, last);
      self.guessing = cx.spawn(async move |this, cx| {
        cx.background_executor().timer(PATIENCE).await;
        this
          .update(cx, |s, cx| {
            if let Some(guess) = s.guess.take() {
              guess.take_back(&mut s.media);
              s.note_stage(cx);
              cx.notify();
            }
          })
          .ok();
      });
      self.note_stage(cx);
      cx.notify();
    }
    if let Some(player) = &self.player {
      player.ask(source, what);
    }
  }

  fn note_stage(&mut self, cx: &mut Context<Self>) {
    if !self.stage.note(&self.media) {
      return;
    }
    self.leaving = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PAUSED).await;
      this
        .update(cx, |s, cx| {
          s.stage.leave();
          // Something else may play.
          s.stage.note(&s.media);
          cx.notify();
        })
        .ok();
    });
  }

  /// The app a name belongs to that a program has for itself.
  fn app_called(&self, source: &str) -> Option<String> {
    let windows = self.seen.windows.iter().map(|w| (&w.app, &w.program));
    let pins = self.pins.iter().map(|p| (&p.app, &p.program));
    let mut all = windows.chain(pins);
    let (app, _) = all.find(|(app, program)| belongs(source, app, program))?;
    Some(app.clone())
  }

  /// What the widget shows.
  #[must_use]
  pub fn playing(&self) -> Option<Playing> {
    let media = self.stage.of(&self.media).filter(|_| self.widgets)?;
    Some(self.with_cover(media))
  }

  /// What this app plays, or has paused.
  #[must_use]
  pub fn playing_in(&self, entry: &Entry) -> Option<Playing> {
    let mut all = self.media.iter();
    let of = all.find(|m| belongs(&m.source, &entry.app, &entry.program))?;
    Some(self.with_cover(of))
  }

  /// Brings the app forward that is called so, or opens it: some play on, or
  /// have something to say, without a window.
  pub fn bring(&mut self, source: &str, cx: &mut Context<Self>) {
    let windows = &self.seen.windows;
    let mut windows = windows.iter();
    if let Some(w) = windows.find(|w| belongs(source, &w.app, &w.program)) {
      let id = w.id;
      return cx
        .background_spawn(async move { sys::forward(id) })
        .detach();
    }
    let app = self.app_called(source).unwrap_or_else(|| source.into());
    if !app.is_empty() {
      self.launch(&app, cx);
    }
  }

  fn hear_notes(&mut self, mut now: Notes) {
    if self.faked {
      return;
    }
    // What was just taken away may still be told of.
    if let Some((gone, at)) = &self.gone {
      if at.elapsed() > LATE || !now.all.iter().any(|n| gone.contains(&n.id)) {
        self.gone = None;
      } else {
        now.all.retain(|n| !gone.contains(&n.id));
      }
    }
    self.set_notes(now);
  }

  fn set_notes(&mut self, now: Notes) {
    for note in &now.all {
      if !note.app.is_empty() && !self.known.contains_key(&note.app) {
        self.known.insert(note.app.clone(), Known::default());
        let asked = (note.app.clone(), String::new(), self.sides.clone());
        self.asked.push(asked);
      }
    }
    self.notes = now;
  }

  /// How many came since they were last looked at.
  #[must_use]
  pub fn news(&self) -> usize {
    let new = self.notes.all.iter().filter(|n| n.at > self.noted);
    new.count()
  }

  /// The panel with the notifications is open on a screen, or not.
  pub fn show_notes(&mut self, screen: usize, on: bool) {
    let was = self.noting;
    if on {
      self.noting = Some(screen);
    } else if was == Some(screen) {
      self.noting = None;
      // Those that were there have been seen.
      let latest = self.notes.all.iter().map(|n| n.at).max();
      self.noted = latest.unwrap_or_default().max(self.noted);
    }
    if was.is_some() != self.noting.is_some()
      && let Some(listener) = &self.listener
    {
      listener.open(self.noting.is_some());
    }
  }

  /// Takes notifications away, here and in Windows.
  pub fn take_away(&mut self, ids: Vec<u32>, cx: &mut Context<Self>) {
    self.notes.all.retain(|n| !ids.contains(&n.id));
    let before = self.gone.take().map(|(all, _)| all).unwrap_or_default();
    let all = before.into_iter().chain(ids.iter().copied()).collect();
    self.gone = Some((all, Instant::now()));
    if let Some(listener) = self.listener.as_ref().filter(|_| !self.faked) {
      listener.remove(ids);
    }
    cx.notify();
  }

  pub fn show_windows(&mut self, on: bool, cx: &mut Context<Self>) {
    self.peek = on;
    cx.notify();
  }

  pub fn show_all(&mut self, on: bool, cx: &mut Context<Self>) {
    self.all = on;
    cx.notify();
  }

  #[must_use]
  pub fn entries(&self, screen: usize) -> Vec<Entry> {
    let screen = (!self.all).then_some(screen);
    entries(&self.seen, &self.pins, &self.order, screen)
  }

  pub fn pin(&mut self, app: &str, on: bool, cx: &mut Context<Self>) {
    self.pins.retain(|p| p.app != app);
    if on {
      let window = self.seen.windows.iter().find(|w| w.app == app);
      self.pins.push(Pin {
        app: app.into(),
        program: window.map(|w| w.program.clone()).unwrap_or_default(),
      });
    }
    self.keep_pins(cx);
    cx.notify();
  }

  /// Asks Windows which apps there are, unless it was just asked.
  pub fn list_apps(&mut self, cx: &mut Context<Self>) {
    if self.asked_at.is_some_and(|at| at.elapsed() < STALE) {
      return;
    }
    self.asked_at = Some(Instant::now());
    self.listing = cx.spawn(async move |this, cx| {
      let all = cx.background_spawn(async { sys::apps() }).await;
      this.update(cx, |s, cx| s.hear_apps(all, cx)).ok();
      // A disk that sleeps doesn't keep the apps waiting.
      let Ok(files) = this.read_with(cx, |s, _| s.files()) else {
        return;
      };
      let gone = cx.background_spawn(async { missing(files) }).await;
      let told = |s: &mut Self, cx: &mut Context<Self>| {
        s.note_missing(gone);
        cx.notify();
      };
      this.update(cx, told).ok();
    });
  }

  fn hear_apps(&mut self, mut all: Vec<App>, cx: &mut Context<Self>) {
    all.retain(|a| ours(&a.id).is_none());
    all.extend(OURS.iter().filter(|o| o.listed).map(|o| App {
      id: o.id.into(),
      name: o.name.into(),
      program: String::new(),
    }));
    if self.unchosen {
      // At first, what is on the bar.
      let own = |p: &Pin| all.iter().find(|a| a.id == p.app || a.window() == p.app);
      let own = self.pins.iter().filter_map(own).map(|a| a.id.clone());
      let own: Vec<_> = own.collect();
      self.board = Board::default();
      for id in &own {
        self.board.add(id);
      }
    }
    let chosen = self.board.apps().filter(|id| !self.large.contains(*id));
    let chosen: Vec<_> = chosen.cloned().collect();
    for id in chosen {
      self.look_at(&id, true);
    }
    self.listed = true;
    self.apps = Arc::new(all);
    self.tell_shelf();
    self.take_waiting(cx);
    cx.notify();
  }

  /// Has the icons of these looked up if they aren't known.
  pub fn look_for(&mut self, ids: &[String]) {
    // The last that is asked for comes first.
    for id in ids.iter().rev() {
      if !self.known.contains_key(id) {
        self.look_at(id, false);
      }
    }
  }

  /// Has an app's icon looked up by its id, also as large as in Start.
  fn look_at(&mut self, id: &str, large: bool) {
    let mut wanted = self.sides.clone();
    if large {
      self.large.insert(id.into());
      wanted.extend(sides(LARGE));
      wanted.sort_unstable();
      wanted.dedup();
    }
    self.known.entry(id.into()).or_default();
    self.asked.push((id.into(), String::new(), wanted));
  }

  #[must_use]
  pub fn knows_apps(&self) -> bool {
    self.listed
  }

  #[must_use]
  pub fn board(&self) -> &Board {
    &self.board
  }

  /// Has its icon as large as it is among the pins.
  pub fn show_large(&mut self, id: &str) {
    if !self.large.contains(id) {
      self.look_at(id, true);
    }
  }

  /// Puts an app in Start, or takes it out.
  pub fn keep_in_start(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
    self.unchosen = false;
    if on {
      self.board.add(id);
      self.look_at(id, true);
    } else {
      self.board.remove(id);
    }
    self.keep_board(cx);
    cx.notify();
  }

  /// The user arranges what is in Start. It is written once that is done.
  pub fn change_board(&mut self, how: impl FnOnce(&mut Board), cx: &mut Context<Self>) {
    self.unchosen = false;
    how(&mut self.board);
    cx.notify();
  }

  pub fn keep_board(&self, cx: &Context<Self>) {
    self.tell_shelf();
    self.keep(STARTERS, self.board.text(), cx);
  }

  /// Puts an app into a folder, or next to the one it is in.
  pub fn move_in_start(&mut self, app: &str, folder: Option<u64>, cx: &mut Context<Self>) {
    let around = self.board.around(app).map(Which::Folder);
    let tiles = self.board.tiles();
    let at = tiles.iter().position(|t| Some(t.which()) == around);
    let next = at.and_then(|at| tiles.get(at + 1)).map(Tile::which);
    self.change_board(
      |b| match folder {
        Some(id) => b.join(app, &Which::Folder(id)),
        None => b.put(&Which::App(app.into()), next.as_ref()),
      },
      cx,
    );
    self.keep_board(cx);
  }

  /// What is pinned in Start, but for apps that aren't there any more.
  #[must_use]
  pub fn tiles(&self) -> Vec<Tile> {
    let there = |id: &String| self.app(id).is_some();
    let each = self.board.tiles().iter().filter_map(|t| match t {
      Tile::App(id) => there(id).then(|| t.clone()),
      Tile::Folder(f) => self.folder(f.id).map(Tile::Folder),
    });
    each.collect()
  }

  #[must_use]
  pub fn folder(&self, id: u64) -> Option<Folder> {
    let mut folder = self.board.folder(id)?.clone();
    folder.apps.retain(|id| self.app(id).is_some());
    (!folder.apps.is_empty()).then_some(folder)
  }

  pub fn pin_app(&mut self, app: &str, program: &str, on: bool, cx: &mut Context<Self>) {
    self.pin(app, on, cx);
    if let Some(pin) = self.pins.iter_mut().find(|p| p.app == app)
      && pin.program.is_empty()
    {
      pin.program = program.into();
      self.learn();
      self.keep_pins(cx);
    }
  }

  /// The program of an app, if a window or a pin tells it.
  #[must_use]
  pub fn program_of(&self, app: &str) -> String {
    let windows = self.seen.windows.iter().map(|w| (&w.app, &w.program));
    let pins = self.pins.iter().map(|p| (&p.app, &p.program));
    let mut all = windows.chain(pins);
    all
      .find(|(a, _)| *a == app)
      .map(|(_, p)| p.clone())
      .unwrap_or_default()
  }

  /// Starts an app from Windows' list, as Windows would.
  pub fn start(&self, id: &str, cx: &Context<Self>) {
    if ours(id).is_some() {
      return self.launch(id, cx);
    }
    let (id, home) = (id.to_string(), self.home.clone());
    let file = self.apps.iter().all(|a| a.id != id);
    cx.background_spawn(async move {
      if crate::pages::is_page(&id) {
        return sys::open_page(&id);
      }
      if file && Path::new(&id).is_dir() {
        return home.show(At::folder(id));
      }
      let (app, program) = if file { ("", &*id) } else { (&*id, "") };
      if let Err(why) = sys::launch(app, program) {
        home.say("It did not start", &why);
      }
    })
    .detach();
  }

  pub fn end_session(&self, how: End, cx: &Context<Self>) {
    if self.dry {
      eprintln!("taskbar: would end the session: {how:?}");
      return;
    }
    let home = self.home.clone();
    cx.background_spawn(async move {
      if let Err(why) = sys::end_session(how) {
        home.say("Windows did not do it", &why);
      }
    })
    .detach();
  }

  /// Connects a Bluetooth device, or lets go of it.
  pub fn join(&mut self, id: u128, on: bool, cx: &mut Context<Self>) {
    self.joining = Some((id, on, Instant::now()));
    if let Some((_, linked)) = &self.linked {
      linked.connect(id, on);
    }
    cx.notify();
  }

  /// Whether a device is just being connected, or let go.
  #[must_use]
  pub fn joining(&self, id: u128) -> Option<bool> {
    let (which, on, at) = self.joining?;
    (which == id && at.elapsed() < JOINS).then_some(on)
  }

  /// Starts an app, or one more window of it.
  pub fn launch(&self, app: &str, cx: &Context<Self>) {
    if let Some(own) = ours(app) {
      return self.home.open(own.app, true);
    }
    let pinned = self.pins.iter().find(|p| p.app == app);
    let running = self.seen.windows.iter().find(|w| w.app == app);
    let program = running
      .map(|w| &w.program)
      .or(pinned.map(|p| &p.program))
      .cloned()
      .unwrap_or_default();
    let name = self.known.get(app).map(|k| k.name.clone());
    let (app, home) = (app.to_string(), self.home.clone());
    cx.background_spawn(async move {
      if let Err(why) = sys::launch(&app, &program) {
        let name = name.unwrap_or_default();
        home.say(&format!("{name} did not start"), &why);
      }
    })
    .detach();
  }

  /// Brings out Windows' own bar, for the icons in its tray.
  pub fn lend(&self) {
    if let Some(aside) = &self.aside {
      aside.lend();
    }
  }

  /// All that holds on to Windows is let go of. What is left is to put its
  /// taskbar back, which may take a moment.
  pub fn end(&mut self) -> Rest {
    self.bars.clear();
    self.opening = Task::ready(());
    self.sound = None;
    self.listener_of_key = None;
    self.tabs = AltTab::new(false);
    sys::watch_tray(None);
    Rest(
      self.tray.take(),
      self.aside.take(),
      self.network.take(),
      self.player.take(),
    )
  }

  /// The space of the bars, where it is to be kept free.
  fn reserve(&self) {
    let Some(aside) = &self.aside else { return };
    let all = self.bars.iter();
    let places = all.filter(|(m, ..)| self.when_on(m) != When::Tuck);
    let places = places.map(|(monitor, _, id)| {
      // Stretched, it lies on the edge.
      let margin = if self.when == When::Stretch {
        0.0
      } else {
        MARGIN
      };
      let (m, tall) = (monitor.rect, (HEIGHT + margin) * monitor.scale);
      let at = point(m.origin.x, m.bottom() - tall);
      (*id, Bounds::new(at, size(m.size.width, tall)))
    });
    aside.reserve(places.collect());
  }

  /// A bar for each screen there is, once `after` has passed.
  fn open(after: Duration, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(after).await;
      // New windows on top could take the screen from a game that has it. The
      // bars that are there stay until it is done, and mostly fit again then.
      let there = this.update(cx, |s, _| !s.bars.is_empty());
      if there.unwrap_or_default() {
        while cx.background_spawn(async { desktop::exclusive() }).await {
          cx.background_executor().timer(GAME).await;
        }
      }
      let monitors = desktop::monitors();
      let old = this.update(cx, |s, _| {
        let there: Vec<&Monitor> = s.bars.iter().map(|(m, ..)| m).collect();
        // The space left beside the taskbar changes with it.
        let same = there.len() == monitors.len()
          && there
            .iter()
            .zip(&monitors)
            .all(|(a, b)| a.rect == b.rect && (a.scale - b.scale).abs() < 0.001);
        // It may have been given up halfway.
        let done = same && s.opened;
        (!done).then(|| {
          s.opened = false;
          std::mem::take(&mut s.bars)
        })
      });
      let Ok(Some(old)) = old else { return };
      for (_, window, _) in old {
        window.update(cx, |_, w, _| w.remove_window()).ok();
      }
      for monitor in monitors {
        let (area, strip) = strip(&monitor);
        let on = monitor.clone();
        let made = this.update(cx, |_, cx| {
          let state = cx.entity();
          let options = options(&on, area, cx);
          cx.open_window(options, move |window, cx| {
            // Told right here: this may be given up while it waits, and
            // nobody would know of the window.
            let handle = window.window_handle().downcast::<View>();
            if let Some((handle, id)) = handle.zip(desktop::window_id(window)) {
              state.update(cx, |s, _| s.bars.push((on.clone(), handle, id)));
            }
            cx.new(|cx| View::new(state, on, strip.origin, window, cx))
          })
        });
        let Ok(made) = made else { return };
        let Ok(window) = made.await else { continue };
        let Ok(Some(id)) = window.update(cx, |v, w, _| {
          let id = desktop::window_id(w);
          v.part = id.map(PartOfScreen::new);
          id
        }) else {
          continue;
        };
        // Placed outside any update (`desktop::place_popup`).
        desktop::place_popup(id, strip);
        sys::keep_out_of_focus(id);
        let bars = this.update(cx, |s, _| {
          let others = s.bars.iter().map(|(.., id)| *id).filter(|i| *i != id);
          others.collect::<Vec<_>>()
        });
        sys::under_ours(id, &bars.unwrap_or_default());
        let kept = this.update(cx, |s, cx| {
          s.reserve();
          cx.notify();
        });
        if kept.is_err() {
          return;
        }
      }
      let _ = this.update(cx, |s, _| s.opened = true);
    })
  }

  /// As if there were so many notifications, some of them new.
  fn demo_notes(&mut self, many: u32, cx: &mut Context<Self>) {
    self.faked = true;
    let now = self.noted;
    let apps = [
      (
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "Calculator",
      ),
      ("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad"),
      ("", "Somebody's Program"),
    ];
    let note = |i: u32| {
      let (app, name) = apps[(i as usize * 2 / 3) % apps.len()];
      sys::Note {
        id: i,
        app: app.into(),
        name: name.into(),
        title: format!("Message number {}", i + 1),
        body: if i % 2 == 0 {
          "A few words about what happened, long enough to take a second line."
        } else {
          ""
        }
        .into(),
        at: now + 60 - i64::from(i) * 900,
        date: self.now.today,
        time: "9:41 AM".into(),
        short: "12/16/2026".into(),
      }
    };
    let all = (0..many).map(note).collect();
    self.set_notes(Notes {
      allowed: Some(true),
      all,
    });
    cx.notify();
  }

  /// As if this played: `playing`, `paused`, `other`, or `none`.
  fn demo_media(&mut self, what: &str, cx: &mut Context<Self>) {
    let first = self.pins.first().map(|p| p.app.clone());
    let source = first.or(self.seen.windows.first().map(|w| w.app.clone()));
    // `of firefox.exe`: in that program.
    let source = what.strip_prefix("of ").map(Into::into).or(source);
    let shade = |i: u32| {
      if what == "other" {
        [90, i as u8, 200, 255]
      } else {
        [200, 90, i as u8, 255]
      }
    };
    let cover = Cover {
      side: 72,
      bgra: (0..72 * 72).flat_map(|i| shade((i % 72) * 3)).collect(),
    };
    let media = Media {
      source: source.unwrap_or_default(),
      title: if what == "other" {
        "Second Song"
      } else {
        "A Song With a Rather Long Name"
      }
      .into(),
      artist: "Somebody".into(),
      playing: what != "paused",
      can: Can {
        previous: what != "other",
        toggle: true,
        next: what != "other",
      },
      cover: Some(Arc::new(cover)),
    };
    let mut all: Vec<Media> = (what != "none").then_some(media).into_iter().collect();
    // So many of them, by the names of apps that are there.
    if let (Ok(many), Some(first)) = (what.parse::<usize>(), all.first().cloned()) {
      let names = ["Notepad.exe", "Calculator.exe", "charmap.exe", "x", "y"];
      let titles = [
        "A Video About Something",
        "Third Song",
        "Talk",
        "Radio",
        "Film",
      ];
      all.extend((1..many).map(|i| Media {
        source: names[(i - 1) % names.len()].into(),
        title: titles[(i - 1) % titles.len()].into(),
        artist: "A Channel".into(),
        playing: i % 2 == 1,
        ..first.clone()
      }));
    }
    self.heard(Event::Media(all), cx);
  }

  /// What apps called so offer, but not what was opened with them.
  fn demo_jumps(&self, which: &str) {
    let mut known: Vec<_> = self
      .apps
      .iter()
      .map(|a| (a.window(), a.program.clone()))
      .collect();
    known.retain(|(app, program)| (app.clone() + program).to_lowercase().contains(which));
    for (app, program) in known {
      for group in sys::jumps(&app, &program) {
        let tasks = group.kind == crate::jump::Kind::Tasks;
        let names: Vec<_> = group.rows.iter().map(|(n, _)| n.as_str()).collect();
        let names = if tasks {
          names.join(", ")
        } else {
          String::new()
        };
        eprintln!("jumps: {app}: {} rows, tasks: {names}", group.rows.len());
      }
    }
  }

  fn demo_counts(&mut self, step: &str, cx: &mut Context<Self>) {
    match step {
      // Resting on an app shows its windows.
      "live" => return self.show_windows(true, cx),
      "take" => {
        let first = self.notes.all.first().map(|n| n.app.clone());
        let all = self.notes.all.iter();
        let all = all.filter(|n| Some(&n.app) == first.as_ref());
        let all = all.map(|n| n.id).collect();
        return self.take_away(all, cx);
      }
      "clear" => {
        let all = self.notes.all.iter().map(|n| n.id).collect();
        return self.take_away(all, cx);
      }
      // How many there really are, but not what they say.
      "count" => eprintln!("notes: {}, new {}", self.notes.all.len(), self.news()),
      // Which app each window was taken for (our own only: no titles).
      "apps" => {
        for w in self
          .seen
          .windows
          .iter()
          .filter(|w| ours(&w.app).is_some() || w.program.ends_with("wx-ctl.exe"))
        {
          eprintln!("window of {}", w.app);
        }
      }
      "push" => {
        let first = self.buttons.iter().next();
        if let Some((window, [(button, _), ..])) = first.map(|(w, b)| (w, b.as_slice())) {
          self.press_button(*window, button.id);
        }
        return;
      }
      "keys" => {
        for (window, all) in &self.buttons {
          let each = all.iter();
          let each = each.map(|(b, p)| format!("{} ({}, {})", b.tip, b.can(), p.is_some()));
          eprintln!(
            "keys of {window:x}: {}",
            each.collect::<Vec<_>>().join(", ")
          );
        }
        return;
      }
      _ => {}
    }
    let all = &self.links.devices;
    let of = |f: fn(&sys::Paired) -> bool| all.iter().filter(|d| f(d)).count();
    eprintln!(
      "apps {}, in start {}; paired {}, connected {}, can {}",
      self.apps.len(),
      self.board.apps().count(),
      all.len(),
      of(|d| d.connected),
      of(|d| d.can)
    );
  }

  /// `told 0 2 40 1`: as if the first app was at 40 % and had a badge.
  fn demo_told(&mut self, what: &str, cx: &mut Context<Self>) {
    let mut all = what.split(' ').map(|n| n.parse().unwrap_or(0));
    let mut next = || all.next().unwrap_or(0);
    let (app, stand, done, badge) = (next(), next(), next(), next());
    let mut known: Vec<&str> = self.seen.windows.iter().map(|w| &*w.app).collect();
    known.sort_unstable();
    known.dedup();
    let window = known.get(app).copied();
    let window = window.and_then(|app| self.seen.windows.iter().find(|w| w.app == app));
    let Some(window) = window.map(|w| w.id) else {
      return;
    };
    let mut tales = self.tales.clone();
    tales.stand(window, stand);
    if stand > 1 {
      tales.value(window, done * 0xFFFE / 100);
    }
    // A red disk with a light middle.
    let dots =
      (0..32_i32).flat_map(|y| (0..32_i32).map(move |x| (x - 16).pow(2) + (y - 16).pow(2)));
    let color = dots.map(|far| match far {
      0..=30 => [255, 255, 255, 255],
      31..=240 => [70, 60, 235, 255],
      _ => [0; 4],
    });
    let icon = Icon {
      side: 32,
      bgra: color.flatten().collect(),
    };
    tales.badge(window, (badge != 0).then_some(icon));
    self.take_told(tales, cx);
  }

  /// For `TASKBAR_DEMO`, on the main screen: `apart`, `together`, `tuck`, `keep`, `stretch`, `all`, `own`, `winkey`; `click 2`, `menu 2`, `menu start`: the
  /// third app; `front 2`: as if it was in front; `key down`; `over`: the pointer is there; `out`;
  /// `name app:…`: the pointer rests on something; `pop`: the tray's popup; `grab app 1`, `grab tray 0`,
  /// `media playing`, `media paused`, `media other`, `media none`: as if the first app did;
  /// `crowd 40`: so many more apps; `scroll 200`;
  /// `pull 40,-60`, `drop`; `peek 2`, `unpeek`: its windows; `press 0 right`: a tray icon.
  pub fn demo(&mut self, step: &str, cx: &mut Context<Self>) {
    match step {
      "apart" | "together" => self.choose(step == "apart", self.when, cx),
      "all" | "own" => self.show_all(step == "all", cx),
      // As the Windows key would.
      "winkey" => self.start_pressed(cx),
      _ if step.starts_with("digit ") => {
        self.digit_pressed(step[6..].parse().unwrap_or_default(), false, cx);
      }
      _ if step.starts_with("told ") => self.demo_told(&step[5..], cx),
      "tuck" => self.choose(self.apart, When::Tuck, cx),
      "keep" => self.choose(self.apart, When::Keep, cx),
      "stretch" => self.choose(self.apart, When::Stretch, cx),
      _ if step.starts_with("jumps ") => self.demo_jumps(&step[6..]),
      _ if step.starts_with("alt ") => self.demo_switch(&step[4..], cx),
      "count" | "apps" | "paired" | "live" | "take" | "clear" | "keys" | "push" => {
        self.demo_counts(step, cx);
      }
      // Takes those away that a test sent, by their title.
      _ if step.starts_with("dismiss ") => {
        let all = self.notes.all.iter().filter(|n| n.title == step[8..]);
        let all = all.map(|n| n.id).collect();
        self.take_away(all, cx);
      }
      _ if step.starts_with("notes ") => {
        self.demo_notes(step[6..].parse().unwrap_or_default(), cx);
      }
      _ if step.starts_with("weather ") => self.demo_weather(&step[8..], cx),
      _ if step.starts_with("media ") => self.demo_media(&step[6..], cx),
      // As if there were these two, and which one is in use.
      _ if step.starts_with("types ") => {
        let layout = |short: &str, name: &str| Layout {
          id: 0,
          short: short.into(),
          name: name.into(),
        };
        let all = vec![
          layout("ENG", "English (United States), US"),
          layout("РУС", "Russian (Russia), Russian"),
        ];
        let at = step[6..].parse().unwrap_or_default();
        self.heard(Event::Layouts(Layouts { all, at }), cx);
      }
      _ if step.starts_with("one ") => {
        self.together = Together::at(step[4..].parse().unwrap_or_default());
        cx.notify();
      }
      // As if it ran on a battery, so full.
      _ if step.starts_with("battery ") => {
        self.now.battery = Some(sys::Battery {
          percent: step[8..].parse().unwrap_or_default(),
          plugged: false,
          minutes: Some(130),
          saves: false,
        });
        cx.notify();
      }
      // How loud, in percent. Only the sign changes, not the sound.
      _ if step.starts_with("sound ") => {
        let level = step[6..].parse().unwrap_or(0.0) / 100.0;
        let muted = false;
        self.heard(Event::Volume(Some(Volume { level, muted })), cx);
      }
      // So many programs that play sound.
      _ if step.starts_with("mixer ") => {
        let many = step[6..].parse::<u8>().unwrap_or_default();
        let names = ["notepad", "mspaint", "charmap", "calc", "write"];
        let voice = |i: u8| Voice {
          id: names.get(usize::from(i)).map_or_else(
            || format!("process {i}"),
            |name| format!(r"C:\Windows\System32\{name}.exe"),
          ),
          volume: Volume {
            level: 1.0 - f32::from(i) * 0.15,
            muted: i == 2,
          },
        };
        let mixer = Mixer {
          device: Some("Speakers (Test Audio)".into()),
          voices: (0..many).map(voice).collect(),
        };
        self.heard(Event::Mixer(mixer), cx);
      }
      _ if step.starts_with("crowd ") => {
        let many = step[6..].parse::<usize>().unwrap_or_default();
        self.pins.extend((0..many).map(|i| Pin {
          app: format!("crowd{i}"),
          program: r"C:\Windows\System32\notepad.exe".into(),
        }));
        self.learn();
        cx.notify();
      }
      _ => {
        let main = |(m, ..): &&(Monitor, _, _)| m.rect.origin == point(0.0, 0.0);
        let Some((_, bar, _)) = self.bars.iter().find(main) else {
          return;
        };
        let (bar, step) = (*bar, step.to_string());
        cx.defer(move |cx| {
          bar
            .update(cx, |v, window, cx| v.demo(&step, window, cx))
            .ok();
        });
      }
    }
  }
}

/// Those on the bar. At first, our own.
fn kept_pins() -> Vec<Pin> {
  let pins = settings::path(PINS).and_then(|f| std::fs::read_to_string(f).ok());
  pins.map_or_else(
    || {
      let first = [&OURS[0], &OURS[1]].map(|o| Pin {
        app: o.id.into(),
        program: String::new(),
      });
      first.into()
    },
    |text| read_pins(&text),
  )
}

/// The sides something this large has, in pixels, on the screens there are.
fn sides(logical: f32) -> Vec<u32> {
  let all = desktop::monitors();
  let each = all.iter().map(|m| (logical * m.scale).round() as u32);
  let mut sides: Vec<u32> = each.collect();
  sides.sort_unstable();
  sides.dedup();
  if sides.is_empty() {
    sides.push(logical as u32);
  }
  sides
}

fn look_up(app: &str, program: &str, sides: &[u32]) -> (Vec<icons::Icon>, String) {
  if let Some(own) = ours(app) {
    let icons = sides
      .iter()
      .filter_map(|side| icons::ours_at(own.icon, *side));
    return (icons.collect(), own.name.into());
  }
  // What Windows' list has goes first: programs of apps from the Store say
  // nothing, and one program may be several apps, as a browser and its private
  // windows are. Of those that only notify, the program isn't known.
  if goes_by_id(app, program) {
    let found = sides.iter().filter_map(|side| icons::of_app(app, *side));
    let (icons, names): (Vec<_>, Vec<_>) = found.unzip();
    let icons: Vec<_> = icons.into_iter().flatten().collect();
    // Without one there, the program may still have an icon.
    if let Some(name) = names.into_iter().next()
      && (program.is_empty() || app.contains('!') || !icons.is_empty())
    {
      return (icons, name);
    }
  }
  if program.is_empty() && is_file(app) {
    let found = sides.iter().filter_map(|side| icons::of_file(app, *side));
    let icons = found.filter_map(|(icon, _)| icon).collect();
    return (icons, App::of_file(app).name);
  }
  let file = program.rsplit('\\').next().unwrap_or_default();
  let plain = file.rsplit_once('.').map_or(file, |(name, _)| name);
  (
    sides
      .iter()
      .filter_map(|side| icons::of_program_at(program, *side))
      .collect(),
    icons::description(program).unwrap_or_else(|| plain.into()),
  )
}

/// The lower end of a monitor: in its own logical pixels, and in physical
/// ones of the screen.
fn strip(monitor: &Monitor) -> (Bounds<gpui::Pixels>, Bounds<f32>) {
  let all = monitor.logical();
  let tall = TALL.min(f32::from(all.size.height));
  let top = all.bottom() - px(tall);
  let area = Bounds::new(point(all.origin.x, top), size(all.size.width, px(tall)));
  let m = monitor.rect;
  let tall = (tall * monitor.scale).round();
  let at: Point<f32> = point(m.origin.x, m.bottom() - tall);
  (area, Bounds::new(at, size(m.size.width, tall)))
}

pub(crate) fn options(
  monitor: &Monitor,
  area: Bounds<gpui::Pixels>,
  cx: &gpui::App,
) -> WindowOptions {
  WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(area)),
    titlebar: None,
    focus: false,
    show: false,
    kind: WindowKind::PopUp,
    is_movable: false,
    is_resizable: false,
    is_minimizable: false,
    display_id: cx.displays().get(monitor.index).map(|d| d.id()),
    window_background: WindowBackgroundAppearance::Transparent,
    app_id: Some("Winoxide.Taskbar".into()),
    // It never has the focus, and moves at the full rate.
    inactive_frame_interval: None,
    ..WindowOptions::default()
  }
}
