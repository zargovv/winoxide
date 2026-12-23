//! What the bar asks of the system. Nothing in here runs on the bar's own
//! thread but what is said to.

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
pub use win::*;

#[cfg(not(target_os = "windows"))]
#[expect(
  clippy::unnecessary_wraps,
  clippy::unused_self,
  reason = "the same as on Windows"
)]
mod other;
#[cfg(not(target_os = "windows"))]
pub use other::*;

use crate::buttons::Buttons;
use crate::media::Media;
use crate::model::Seen;
use crate::notice::Notice;
use crate::switch::Turn;
use crate::told::Tales;

/// What the system has to say.
#[derive(Debug)]
pub enum Event {
  Seen(Seen),
  /// The clock was set, or the battery is charged or used.
  Time,
  /// Monitors came, went or changed.
  Screens,
  Volume(Option<Volume>),
  Mixer(Mixer),
  Network(Net),
  Links(Links),
  Notes(Notes),
  Layouts(Layouts),
  /// What programs play, or have paused.
  Media(Vec<Media>),
  /// The icons other programs show.
  Tray(Vec<Notice>),
  /// The buttons apps have for their windows.
  Buttons(Buttons),
  /// What apps show on their icons.
  Told(Tales),
  /// The Windows key was pressed by itself.
  Start,
  /// It was pressed with a number, from 0 on, and whether with Shift.
  Digit(usize, bool),
  /// The keys of Alt+Tab.
  Switch(Turn, u32),
  /// The wallpaper or the colors may have changed.
  Look,
  /// Windows' own bar is aside, so the rest can start.
  Aside,
  /// Windows' own bar is out for as long as it is used, or away again.
  Lent(bool),
  /// Windows' own bar is back, and why. In words for the user.
  GaveUp(String),
}

/// What an app told the user, as Windows keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
  pub id: u32,
  /// The app's id, and what it is called. Either may not be known.
  pub app: String,
  pub name: String,
  pub title: String,
  pub body: String,
  /// Seconds since 1970, and the same as the user writes it.
  pub at: i64,
  pub date: Date,
  pub time: String,
  pub short: String,
}

/// All of them, the latest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
  /// Whether Windows lets us read them, once that is known.
  pub allowed: Option<bool>,
  pub all: Vec<Note>,
}

/// A way to type: a language and how its keys lie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
  /// Windows' own number for it.
  pub id: isize,
  /// "ENG".
  pub short: String,
  /// "English (United States), US".
  pub name: String,
}

/// Those the user switches between, and which one is typed with now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layouts {
  pub all: Vec<Layout>,
  pub at: usize,
}

impl Layouts {
  /// The one in use, where there is another to switch to.
  #[must_use]
  pub fn now(&self) -> Option<&Layout> {
    self.all.get(self.at).filter(|_| self.all.len() > 1)
  }
}

/// How a language is called on the bar, from its own name for itself, as
/// Windows does it: ENG, DEU, РУС.
#[must_use]
pub fn short(name: &str) -> String {
  let letters = name.chars().filter(|c| c.is_alphabetic());
  letters.take(3).flat_map(char::to_uppercase).collect()
}

/// The name in Windows' registry of what stands behind a layout's number.
/// `by_id` finds those that only have an id of their own.
#[must_use]
pub fn registered(layout: isize, by_id: impl Fn(u16) -> Option<String>) -> Option<String> {
  let keys = (layout as u32 >> 16) as u16;
  match keys >> 12 {
    0xF => by_id(keys & 0xFFF),
    // An input method: all of it is the name.
    0xE => Some(format!("{:08X}", layout as u32)),
    _ => Some(format!("{keys:08X}")),
  }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
  /// From 0 to 1.
  pub level: f32,
  pub muted: bool,
}

/// How loud a program is, of the whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
  /// Its file, or [`SYSTEM`], or something nobody can read if Windows doesn't
  /// tell which it is.
  pub id: String,
  pub volume: Volume,
}

/// Windows itself: its signals.
pub const SYSTEM: &str = "system";

/// What plays the sound, and the programs it plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mixer {
  pub device: Option<String>,
  pub voices: Vec<Voice>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Net {
  /// There is one at all.
  pub there: bool,
  pub wifi: bool,
  pub internet: bool,
}

/// What the clock shows, in the user's own format.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
  pub time: String,
  pub date: String,
  /// The day in words.
  pub day: String,
  pub today: Date,
  pub battery: Option<Battery>,
}

/// A year, a month and a day, both from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Date {
  pub year: i32,
  pub month: u32,
  pub day: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
  pub percent: u8,
  pub plugged: bool,
  /// How long it will last, if Windows can tell.
  pub minutes: Option<u32>,
  /// Windows is saving energy.
  pub saves: bool,
}

/// What can be switched on and off to connect with others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
  Wifi,
  Bluetooth,
}

/// Windows' power mode: what the PC does with its energy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
  Efficient,
  Balanced,
  Performance,
}

impl Mode {
  pub const ALL: [Self; 3] = [Self::Efficient, Self::Balanced, Self::Performance];
}

/// What the PC is connected with. A radio is None where there is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
  pub network: Option<String>,
  pub wifi: Option<bool>,
  pub bluetooth: Option<bool>,
  /// What is paired over Bluetooth, the connected first.
  pub devices: Vec<Paired>,
  pub mode: Option<Mode>,
}

/// A Bluetooth device the user has paired.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
  /// The whole of it, whatever it consists of.
  pub id: u128,
  pub name: String,
  pub connected: bool,
  /// Windows connects it when asked: it plays sound.
  pub can: bool,
}

/// The ways to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
  Lock,
  SignOut,
  Sleep,
  Hibernate,
  Restart,
  ShutDown,
}

impl Links {
  pub fn radio(&mut self, radio: Radio) -> &mut Option<bool> {
    match radio {
      Radio::Wifi => &mut self.wifi,
      Radio::Bluetooth => &mut self.bluetooth,
    }
  }
}

/// What Windows has a shortcut for, and no other official way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
  Start,
  QuickSettings,
  Notifications,
  Cast,
  Project,
  Captions,
}

/// The setting of Windows' taskbar as it was found, and by which process it
/// was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
  pub state: u32,
  pub by: u32,
}

impl Kept {
  pub fn text(self) -> String {
    format!("state={}\nby={}\n", self.state, self.by)
  }

  pub fn of(text: &str) -> Option<Self> {
    let value = |name: &str| {
      let mut all = text.lines().filter_map(|l| l.trim().split_once('='));
      all.find(|(n, _)| *n == name)?.1.parse().ok()
    };
    Some(Self {
      state: value("state")?,
      by: value("by")?,
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_language_is_called_as_windows_does() {
    let of = ["English", "Deutsch", "русский", "日本語", "français"].map(short);
    assert_eq!(of, ["ENG", "DEU", "РУС", "日本語", "FRA"]);
  }

  #[test]
  fn a_layout_is_found_by_its_number() {
    let by_id = |id| (id == 2).then(|| "00010409".to_string());
    let named = |id: u32| registered(id as i32 as isize, by_id);
    assert_eq!(named(0x0409_0409).as_deref(), Some("00000409"));
    assert_eq!(named(0xF002_0409).as_deref(), Some("00010409"), "Dvorak");
    assert_eq!(named(0xE001_0411).as_deref(), Some("E0010411"));
    assert_eq!(named(0xF003_0409), None);
  }

  #[test]
  fn one_layout_alone_is_not_worth_a_word() {
    let one = Layout {
      id: 1,
      short: "ENG".into(),
      name: "English".into(),
    };
    let mut layouts = Layouts {
      all: vec![one.clone()],
      at: 0,
    };
    assert_eq!(layouts.now(), None);
    layouts.all.push(one.clone());
    assert_eq!(layouts.now(), Some(&one));
  }

  #[test]
  fn the_setting_found_is_read_back() {
    let kept = Kept { state: 2, by: 77 };
    assert_eq!(Kept::of(&kept.text()), Some(kept));
    assert_eq!(Kept::of("state=2\n"), None, "half a file is none");
    assert_eq!(Kept::of(""), None);
  }
}
