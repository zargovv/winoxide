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

use crate::media::Media;
use crate::model::Seen;
use crate::notice::Notice;

/// What the system has to say.
#[derive(Debug)]
pub enum Event {
  Seen(Seen),
  /// The clock was set, or the battery is charged or used.
  Time,
  /// Monitors came, went or changed.
  Screens,
  Volume(Option<Volume>),
  Network(Net),
  /// What programs play, or have paused.
  Media(Vec<Media>),
  /// The icons other programs show.
  Tray(Vec<Notice>),
  /// The wallpaper or the colors may have changed.
  Look,
  /// Windows' own bar is aside, so the rest can start.
  Aside,
  /// Windows' own bar is out for as long as it is used, or away again.
  Lent(bool),
  /// Windows' own bar is back, and why. In words for the user.
  GaveUp(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
  /// From 0 to 1.
  pub level: f32,
  pub muted: bool,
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
  /// In percent, and whether it is plugged in. None without a battery.
  pub battery: Option<(u8, bool)>,
}

/// What Windows has a shortcut for, and no other official way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
  Start,
  QuickSettings,
  Notifications,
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
  fn the_setting_found_is_read_back() {
    let kept = Kept { state: 2, by: 77 };
    assert_eq!(Kept::of(&kept.text()), Some(kept));
    assert_eq!(Kept::of("state=2\n"), None, "half a file is none");
    assert_eq!(Kept::of(""), None);
  }
}
