//! The buttons an app has for its window on the taskbar, such as "Mute".
//!
//! What they are comes as Windows' own taskbar gets it. That form isn't
//! documented: what doesn't look like it makes no buttons.

use std::collections::HashMap;
use std::sync::Arc;

use icons::Icon;

use crate::media::Can;

/// An app has so many at most.
const MOST: usize = 7;
/// One of them in what is sent, and the words in it.
const SIZE: usize = 540;
const TIP: std::ops::Range<usize> = 16..536;

const HAS_IMAGE: u32 = 1;
const HAS_ICON: u32 = 2;
const HAS_TIP: u32 = 4;
const HAS_FLAGS: u32 = 8;

const DISABLED: u32 = 1;
const DISMISSES: u32 = 2;
const HIDDEN: u32 = 8;
const ONLY_SHOWN: u32 = 16;

/// What the buttons of players say, in the languages Windows is used in most:
/// the words for what was before, what comes next, and to play or to pause.
/// Those in scripts without spaces are looked for anywhere.
const SAYS: [&[&str]; 3] = [
  &[
    "previous",
    "назад",
    "предыдущ",
    "попередн",
    "zurück",
    "vorherig",
    "précédent",
    "anterior",
    "precedente",
    "vorige",
    "poprzedni",
    "önceki",
    "předchozí",
    "föregående",
    "前",
    "上一",
    "이전",
  ],
  &[
    "next",
    "вперед",
    "вперёд",
    "следующ",
    "далее",
    "наступн",
    "weiter",
    "nächst",
    "suivant",
    "siguiente",
    "próxim",
    "seguinte",
    "successiv",
    "volgende",
    "następn",
    "sonraki",
    "další",
    "nästa",
    "次",
    "下一",
    "다음",
  ],
  &[
    "play",
    "pause",
    "resume",
    "воспроизв",
    "пауза",
    "приостан",
    "слушать",
    "відтвор",
    "wiedergabe",
    "abspielen",
    "pausieren",
    "lecture",
    "lire",
    "reproduc",
    "pausa",
    "pausar",
    "riproduci",
    "afspelen",
    "pauzeren",
    "odtwórz",
    "odtwarz",
    "wstrzymaj",
    "oynat",
    "duraklat",
    "přehrát",
    "pozastavit",
    "spela",
    "pausa",
    "再生",
    "一時停止",
    "播放",
    "暂停",
    "暫停",
    "재생",
    "일시",
  ],
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppButton {
  pub id: u32,
  pub tip: String,
  pub icon: Option<Arc<Icon>>,
  /// Its icon is this one of its window's.
  image: Option<usize>,
  flags: u32,
}

impl AppButton {
  #[must_use]
  pub fn is_hidden(&self) -> bool {
    self.flags & HIDDEN != 0
  }

  #[must_use]
  pub fn is_disabled(&self) -> bool {
    self.flags & DISABLED != 0
  }

  /// A click on it does something.
  #[must_use]
  pub fn can(&self) -> bool {
    self.flags & (DISABLED | HIDDEN | ONLY_SHOWN) == 0
  }

  /// It does what the bar has a button for itself where it shows what the app
  /// plays. Only a short "Next track" says so for sure: whatever else it may
  /// be stays.
  #[must_use]
  pub fn is_in(&self, can: Can) -> bool {
    let tip = self.tip.to_lowercase();
    let words = || tip.split(|c: char| !c.is_alphanumeric());
    if words().filter(|w| !w.is_empty()).count() > 3 {
      return false;
    }
    let says = |all: &&[&str]| {
      all.iter().any(|w| {
        let bare = w.chars().any(|c| c >= '\u{3000}');
        bare && tip.contains(w) || words().any(|is| is.starts_with(w))
      })
    };
    let does = [can.previous, can.next, can.toggle];
    let mut each = SAYS.iter().zip(does);
    each.any(|(all, can)| can && says(all))
  }

  /// A click on it closes the panel.
  #[must_use]
  pub fn dismisses(&self) -> bool {
    self.flags & DISMISSES != 0
  }
}

/// One as it is sent. Only what `mask` says is meant.
#[derive(PartialEq, Eq)]
pub struct Sent {
  mask: u32,
  id: u32,
  image: u32,
  icon: u32,
  tip: String,
  flags: u32,
}

/// Without its words, which are the user's.
impl std::fmt::Debug for Sent {
  fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
    let Self {
      mask, id, flags, ..
    } = self;
    let (icon, tip) = (self.icon != 0, self.tip.len());
    write!(
      f,
      "button {id} (mask {mask:x}, flags {flags:x}, icon {icon}, {tip} letters)"
    )
  }
}

/// How many there are, then one after the other.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Vec<Sent>> {
  let word = |from: &[u8], at: usize| {
    let four = from.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(four))
  };
  let count = word(bytes, 0)? as usize;
  if count > MOST {
    return None;
  }
  let each = (0..count).map(|i| {
    let one = bytes.get(4 + i * SIZE..4 + (i + 1) * SIZE)?;
    let units = one.get(TIP)?.as_chunks::<2>().0;
    let units = units.iter().map(|u| u16::from_le_bytes(*u));
    let units: Vec<u16> = units.take_while(|u| *u != 0).collect();
    Some(Sent {
      mask: word(one, 0)?,
      id: word(one, 4)?,
      image: word(one, 8)?,
      icon: word(one, 12)?,
      tip: String::from_utf16_lossy(&units),
      flags: word(one, TIP.end)?,
    })
  });
  each.collect()
}

#[derive(Default)]
struct Window {
  buttons: Vec<AppButton>,
  images: Vec<Option<Arc<Icon>>>,
}

impl Window {
  fn dress(&mut self) {
    for button in &mut self.buttons {
      if let Some(at) = button.image {
        button.icon = self.images.get(at).cloned().flatten();
      }
    }
  }
}

/// All windows' buttons.
#[derive(Default)]
pub struct Shelf(HashMap<isize, Window>);

/// What each window has.
pub type Buttons = HashMap<isize, Vec<AppButton>>;

impl Shelf {
  /// A window got buttons, or (not `new`) those it has changed. `icon` makes a
  /// picture of a handle, which is only good for now.
  pub fn put(
    &mut self,
    window: isize,
    sent: Vec<Sent>,
    new: bool,
    icon: impl Fn(u32) -> Option<Icon>,
  ) {
    let w = self.0.entry(window).or_default();
    if new {
      w.buttons.clear();
    }
    for s in sent {
      let at = w.buttons.iter().position(|b| b.id == s.id);
      let at = at.unwrap_or_else(|| {
        w.buttons.push(AppButton {
          id: s.id,
          ..AppButton::default()
        });
        w.buttons.len() - 1
      });
      let Some(button) = w.buttons.get_mut(at) else {
        continue;
      };
      if s.mask & HAS_IMAGE != 0 {
        button.image = Some(s.image as usize);
      }
      if s.mask & HAS_ICON != 0 {
        let now = icon(s.icon);
        // The same picture stays the same: it isn't taken for a change.
        if button.icon.as_deref() != now.as_ref() {
          button.icon = now.map(Arc::new);
        }
        button.image = None;
      }
      if s.mask & HAS_TIP != 0 {
        button.tip = s.tip;
      }
      if s.mask & HAS_FLAGS != 0 {
        button.flags = s.flags;
      }
    }
    w.buttons.truncate(MOST);
    w.dress();
  }

  /// The pictures a window's buttons choose from.
  pub fn images(&mut self, window: isize, images: Vec<Option<Icon>>) {
    let w = self.0.entry(window).or_default();
    w.images = images.into_iter().map(|i| i.map(Arc::new)).collect();
    w.dress();
  }

  /// A window has sent something.
  #[must_use]
  pub fn has(&self, window: isize) -> bool {
    self.0.contains_key(&window)
  }

  /// Forgets the windows that are gone. Whether there were any.
  pub fn keep(&mut self, there: impl Fn(isize) -> bool) -> bool {
    let before = self.0.len();
    self.0.retain(|w, _| there(*w));
    self.0.len() != before
  }

  #[must_use]
  pub fn all(&self) -> Buttons {
    let some = self.0.iter().filter(|(_, w)| !w.buttons.is_empty());
    some.map(|(id, w)| (*id, w.buttons.clone())).collect()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn one(mask: u32, id: u32, image: u32, icon: u32, tip: &str, flags: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [mask, id, image, icon] {
      bytes.extend(word.to_le_bytes());
    }
    bytes.extend(tip.encode_utf16().flat_map(u16::to_le_bytes));
    bytes.resize(TIP.end, 0);
    bytes.extend(flags.to_le_bytes());
    bytes
  }

  fn sent(all: &[Vec<u8>]) -> Vec<u8> {
    let count = all.len() as u32;
    let mut bytes = count.to_le_bytes().to_vec();
    bytes.extend(all.concat());
    bytes
  }

  fn picture(of: u32) -> Option<Icon> {
    (of != 0).then(|| Icon {
      side: 1,
      bgra: of.to_le_bytes().to_vec(),
    })
  }

  #[test]
  fn a_change_is_only_what_it_says() {
    let mut shelf = Shelf::default();
    let both = sent(&[
      one(0xE, 10, 0, 7, "Mute", 0),
      one(0xE, 11, 0, 8, "Deafen", DISABLED),
    ]);
    shelf.put(1, read(&both).expect("two buttons"), true, picture);
    let change = sent(&[one(HAS_TIP, 10, 0, 9, "Unmute", DISABLED)]);
    shelf.put(1, read(&change).expect("one button"), false, picture);
    let all = shelf.all();
    let [mute, deafen] = all[&1].as_slice() else {
      unreachable!("there are two")
    };
    assert_eq!((mute.tip.as_str(), mute.can()), ("Unmute", true));
    assert_eq!(mute.icon.as_deref(), picture(7).as_ref());
    assert_eq!((deafen.tip.as_str(), deafen.can()), ("Deafen", false));
    assert!(shelf.keep(|_| false) && shelf.all().is_empty());
  }

  #[test]
  fn a_list_of_pictures_may_come_before_or_after() {
    let mut shelf = Shelf::default();
    let by = sent(&[one(HAS_IMAGE, 1, 1, 0, "", 0)]);
    shelf.put(1, read(&by).expect("one button"), true, picture);
    assert!(shelf.all()[&1][0].icon.is_none());
    shelf.images(1, vec![picture(3), picture(4)]);
    assert_eq!(shelf.all()[&1][0].icon.as_deref(), picture(4).as_ref());
    shelf.put(1, read(&by).expect("one button"), true, picture);
    assert_eq!(shelf.all()[&1][0].icon.as_deref(), picture(4).as_ref());
  }

  #[test]
  fn a_players_buttons_are_known_by_what_they_say() {
    let all = Can {
      previous: true,
      toggle: true,
      next: true,
    };
    let is = |tip: &str, can| {
      let button = AppButton {
        tip: tip.into(),
        ..AppButton::default()
      };
      button.is_in(can)
    };
    for tip in [
      "Previous",
      "Play",
      "Pause",
      "Next track",
      "Следующий трек",
      "再生",
      "下一首",
    ] {
      assert!(is(tip, all), "{tip}");
    }
    for tip in [
      "Mute",
      "Deafen",
      "Leave",
      "Like",
      "",
      "Display",
      "Replay",
      "Выключить микрофон",
    ] {
      assert!(!is(tip, all), "{tip}");
    }
    let less = Can { next: false, ..all };
    assert!(!is("Next", less), "the bar has none for it");
  }

  #[test]
  fn what_looks_different_is_nothing() {
    assert_eq!(read(&[]), None);
    assert_eq!(read(&8u32.to_le_bytes()), None);
    let mut short = sent(&[one(0xE, 1, 0, 0, "x", 0)]);
    short.pop();
    assert_eq!(read(&short), None);
    assert_eq!(read(&0u32.to_le_bytes()), Some(Vec::new()));
  }
}
