//! The icons other programs show in the tray: what they send, read without
//! asking the system anything.

use std::sync::Arc;

/// An icon as the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
  /// Which it is, for as long as it is there.
  pub id: u64,
  /// What it is remembered by between starts.
  pub key: String,
  pub tip: String,
  pub icon: Option<Arc<icons::Icon>>,
}

/// What is done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
  Left,
  Double,
  Right,
  Middle,
  /// The pointer came over it: some refresh their words then.
  Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
  Add,
  Modify,
  Delete,
  SetVersion,
  Other,
}

const MESSAGE: u32 = 1;
const ICON: u32 = 2;
const TIP: u32 = 4;
const STATE: u32 = 8;
const GUID: u32 = 32;
const HIDDEN: u32 = 1;

/// What a program sends when it calls `Shell_NotifyIcon`. Handles are 32 bits
/// wide in it, for all programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wire {
  pub verb: Verb,
  pub window: u32,
  pub uid: u32,
  pub callback: Option<u32>,
  pub icon: Option<u32>,
  pub tip: Option<String>,
  pub hidden: Option<bool>,
  pub version: u32,
  pub guid: Option<[u8; 16]>,
}

impl Wire {
  #[must_use]
  pub fn read(bytes: &[u8]) -> Option<Self> {
    const SIGNATURE: u32 = 0x3475_3423;
    let word = |at: usize| {
      let four = bytes.get(at..at + 4)?;
      Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    if word(0)? != SIGNATURE {
      return None;
    }
    // The program's own structure starts after these two.
    let field = |at: usize| word(8 + at);
    let flags = field(12)?;
    let has = |flag: u32| flags & flag != 0;
    let tip = || {
      let units = bytes.get(32..288)?.as_chunks::<2>().0.iter();
      let units = units.map(|u| u16::from_le_bytes(*u));
      let units: Vec<u16> = units.take_while(|u| *u != 0).collect();
      Some(String::from_utf16_lossy(&units))
    };
    let state = has(STATE)
      .then(|| Some((field(280)?, field(284)?)))
      .flatten();
    let guid = || bytes.get(944..960)?.try_into().ok();
    Some(Self {
      verb: match word(4)? {
        0 => Verb::Add,
        1 => Verb::Modify,
        2 => Verb::Delete,
        4 => Verb::SetVersion,
        _ => Verb::Other,
      },
      window: field(4)?,
      uid: field(8)?,
      callback: has(MESSAGE).then(|| field(16)).flatten(),
      icon: has(ICON).then(|| field(20)).flatten(),
      tip: has(TIP).then(tip).flatten(),
      hidden: state
        .filter(|(_, mask)| mask & HIDDEN != 0)
        .map(|(state, _)| state & HIDDEN != 0),
      version: field(800).unwrap_or(0),
      guid: has(GUID).then(guid).flatten(),
    })
  }

  fn is(&self, e: &Entry) -> bool {
    match (self.guid, e.guid) {
      (Some(a), Some(b)) => a == b,
      _ => self.window == e.window && self.uid == e.uid,
    }
  }
}

/// An icon as its program left it.
#[derive(Clone, Debug)]
pub struct Entry {
  pub id: u64,
  pub key: String,
  pub window: u32,
  pub uid: u32,
  pub guid: Option<[u8; 16]>,
  pub callback: u32,
  pub version: u32,
  pub tip: String,
  pub hidden: bool,
  pub icon: Option<Arc<icons::Icon>>,
}

/// All of them.
#[derive(Default)]
pub struct Table {
  pub all: Vec<Entry>,
  next: u64,
}

impl Table {
  /// Takes over what was sent. False if it makes no sense, which is what the
  /// program is told: it adds its icon again then. `picture` and `program`
  /// are asked for only where they are needed.
  pub fn heard(
    &mut self,
    wire: &Wire,
    picture: impl Fn(u32) -> Option<icons::Icon>,
    program: impl Fn(u32) -> String,
  ) -> bool {
    let at = self.all.iter().position(|e| wire.is(e));
    match (wire.verb, at) {
      (Verb::Add, None) => {
        self.next += 1;
        let key = match wire.guid {
          Some(guid) => format!("{:032x}", u128::from_be_bytes(guid)),
          None => format!("{}|{}", program(wire.window).to_lowercase(), wire.uid),
        };
        self.all.push(Entry {
          id: self.next,
          key,
          window: wire.window,
          uid: wire.uid,
          guid: wire.guid,
          callback: 0,
          version: 0,
          tip: String::new(),
          hidden: false,
          icon: None,
        });
        if let Some(e) = self.all.last_mut() {
          e.take(wire, picture);
        }
        true
      }
      (Verb::Modify, Some(at)) => {
        self.all[at].take(wire, picture);
        true
      }
      (Verb::SetVersion, Some(at)) => {
        self.all[at].version = wire.version;
        true
      }
      (Verb::Delete, Some(at)) => {
        self.all.remove(at);
        true
      }
      (Verb::Other, _) => true,
      _ => false,
    }
  }

  #[must_use]
  pub fn shown(&self) -> Vec<Notice> {
    let shown = self.all.iter().filter(|e| !e.hidden);
    let shown = shown.map(|e| Notice {
      id: e.id,
      key: e.key.clone(),
      tip: e.tip.clone(),
      icon: e.icon.clone(),
    });
    shown.collect()
  }
}

impl Entry {
  fn take(&mut self, wire: &Wire, picture: impl Fn(u32) -> Option<icons::Icon>) {
    self.callback = wire.callback.unwrap_or(self.callback);
    self.hidden = wire.hidden.unwrap_or(self.hidden);
    if let Some(tip) = &wire.tip {
      self.tip.clone_from(tip);
    }
    if let Some(icon) = wire.icon {
      let new = picture(icon);
      if self.icon.as_deref() != new.as_ref() {
        self.icon = new.map(Arc::new);
      }
    }
  }

  /// What its window is sent for a press, in order.
  #[must_use]
  pub fn messages(&self, press: Press, (x, y): (i32, i32)) -> Vec<(usize, isize)> {
    const CONTEXT: u32 = 0x007B;
    const MOVE: u32 = 0x0200;
    const SELECT: u32 = 0x0400;
    let newer = self.version >= 3;
    let mut said: Vec<u32> = match press {
      Press::Over => vec![MOVE],
      Press::Left => vec![0x0201, 0x0202],
      Press::Double => vec![0x0203, 0x0202],
      Press::Right => vec![0x0204, 0x0205],
      Press::Middle => vec![0x0207, 0x0208],
    };
    match press {
      Press::Left if newer => said.push(SELECT),
      Press::Right if newer => said.push(CONTEXT),
      _ => {}
    }
    let pack = |low: u32, high: u32| (low & 0xFFFF) | (high & 0xFFFF) << 16;
    let each = |said: u32| {
      if self.version >= 4 {
        let at = pack(x as u32, y as u32);
        (at as usize, pack(said, self.uid) as i32 as isize)
      } else {
        (self.uid as usize, said as isize)
      }
    };
    said.into_iter().map(each).collect()
  }
}

/// Where the user put the icons: on the bar, or in the popup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
  pub bar: Vec<String>,
  pub popup: Vec<String>,
}

impl Places {
  /// Those not seen before go to the end of the popup.
  pub fn note(&mut self, icons: &[Notice]) {
    for icon in icons {
      if !self.bar.contains(&icon.key) && !self.popup.contains(&icon.key) {
        self.popup.push(icon.key.clone());
      }
    }
  }

  /// The icons there are, on the bar and in the popup.
  #[must_use]
  pub fn sorted(&self, icons: &[Notice]) -> (Vec<Notice>, Vec<Notice>) {
    let of = |keys: &[String]| {
      let found = keys
        .iter()
        .flat_map(|k| icons.iter().filter(move |i| i.key == *k));
      found.cloned().collect()
    };
    (of(&self.bar), of(&self.popup))
  }

  /// Puts one before another, or last.
  pub fn put(&mut self, key: &str, on_bar: bool, before: Option<&str>) {
    self.bar.retain(|k| k != key);
    self.popup.retain(|k| k != key);
    let list = if on_bar {
      &mut self.bar
    } else {
      &mut self.popup
    };
    let at = before.and_then(|b| list.iter().position(|k| k == b));
    list.insert(at.unwrap_or(list.len()), key.into());
  }

  #[must_use]
  pub fn text(&self) -> String {
    let lines = |mark: &str, keys: &[String]| {
      let lines = keys.iter().map(|k| format!("{mark}\t{k}\n"));
      lines.collect::<String>()
    };
    lines("bar", &self.bar) + &lines("popup", &self.popup)
  }

  #[must_use]
  pub fn of(text: &str) -> Self {
    let mut places = Self::default();
    for (mark, key) in text.lines().filter_map(|l| l.split_once('\t')) {
      if !key.is_empty() {
        places.put(key, mark == "bar", None);
      }
    }
    places
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn sent(verb: u32, uid: u32, flags: u32, tip: &str) -> Vec<u8> {
    let mut bytes = vec![0u8; 964];
    let mut put = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(0, 0x3475_3423);
    put(4, verb);
    for (at, v) in [
      (0, 956),
      (4, 77),
      (8, uid),
      (12, flags),
      (16, 0x8001),
      (20, 5),
      (800, 4),
    ] {
      put(8 + at, v);
    }
    for (i, u) in tip.encode_utf16().enumerate() {
      bytes[32 + i * 2..34 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    bytes
  }

  fn table(all: &[(u32, u32, u32, &str)]) -> (Table, Vec<bool>) {
    let mut table = Table::default();
    let mut said = Vec::new();
    for (verb, uid, flags, tip) in all {
      let wire = Wire::read(&sent(*verb, *uid, *flags, tip)).expect("it is whole");
      said.push(table.heard(&wire, |_| None, |_| "C:\\A.exe".into()));
    }
    (table, said)
  }

  #[test]
  fn only_what_is_marked_as_sent_is_taken() {
    let all = MESSAGE | ICON | TIP;
    let wire = Wire::read(&sent(0, 1, all, "Mail")).expect("it is whole");
    assert_eq!((wire.window, wire.uid, wire.icon), (77, 1, Some(5)));
    assert_eq!(wire.tip.as_deref(), Some("Mail"));
    let wire = Wire::read(&sent(1, 1, ICON, "Mail")).expect("it is whole");
    assert_eq!((wire.tip, wire.callback), (None, None));
    assert_eq!(Wire::read(&[0; 964]), None, "somebody else's");
    assert_eq!(Wire::read(&sent(0, 1, all, "")[..20]), None, "cut off");
  }

  #[test]
  fn icons_come_change_and_go() {
    let all = MESSAGE | TIP;
    let (t, said) = table(&[
      (1, 1, all, "early"),
      (0, 1, all, "a"),
      (0, 2, all, "b"),
      (1, 1, TIP, "c"),
      (0, 1, all, "again"),
      (2, 2, 0, ""),
    ]);
    assert_eq!(said, [false, true, true, true, false, true]);
    let tips: Vec<String> = t.shown().into_iter().map(|n| n.tip).collect();
    assert_eq!(tips, ["c"]);
    assert_eq!(t.all[0].key, "c:\\a.exe|1");
    assert_eq!(t.all[0].callback, 0x8001);
  }

  #[test]
  fn a_press_is_said_the_way_the_program_wants_it() {
    let (mut t, _) = table(&[(0, 9, MESSAGE, "")]);
    let e = &mut t.all[0];
    assert_eq!(e.messages(Press::Left, (3, 4)), [(9, 0x201), (9, 0x202)]);
    e.version = 4;
    let right = e.messages(Press::Right, (3, 4));
    let at = 3 | 4 << 16;
    let want = [0x204, 0x205, 0x7B].map(|m| (at, m | 9 << 16));
    assert_eq!(right, want);
  }

  #[test]
  fn an_icon_stays_where_it_was_put() {
    let notice = |key: &str| Notice {
      id: 0,
      key: key.into(),
      tip: String::new(),
      icon: None,
    };
    let icons = ["a", "b", "c"].map(notice);
    let mut places = Places::default();
    places.note(&icons);
    places.put("c", true, None);
    places.put("b", false, Some("a"));
    let keys = |of: &[Notice]| of.iter().map(|n| n.key.clone()).collect::<Vec<_>>();
    let (bar, popup) = places.sorted(&icons);
    assert_eq!(
      (keys(&bar), keys(&popup)),
      (vec!["c".into()], vec!["b".into(), "a".into()])
    );
    // Gone for a while, it comes back to its place.
    assert_eq!(keys(&places.sorted(&icons[..2]).0), Vec::<String>::new());
    assert_eq!(Places::of(&places.text()), places);
    places.put("c", true, Some("c"));
    assert_eq!(places.bar, ["c"]);
  }
}
