//! The Windows key pressed by itself, as it opens Start, and with a number, as
//! it opens an app.

/// Follows the keys for it.
#[derive(Debug, Default)]
pub struct Lone {
  /// The Windows key that is down.
  down: Option<u16>,
  /// Something else was pressed with it.
  used: bool,
}

/// What else the hands are at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Others {
  /// Another key or a button of the mouse is down now.
  pub down: bool,
  /// A button was pressed since this was last asked.
  pub pressed: bool,
}

/// The two there are.
const KEYS: [u16; 2] = [0x5B, 0x5C];

impl Lone {
  /// A key went down, or `up`. True for the Windows key that comes up with
  /// nothing pressed meanwhile. What was pressed before it went down doesn't
  /// count, but `others` is asked then too: that forgets it. `held` says
  /// whether a key was down until now: nobody tells of one that came up while
  /// the screen was locked.
  pub fn key(
    &mut self,
    key: u16,
    up: bool,
    held: impl FnOnce(u16) -> bool,
    others: impl FnOnce() -> Others,
  ) -> bool {
    if !KEYS.contains(&key) {
      self.used = true;
      return false;
    }
    if !up {
      self.down.take_if(|down| !held(*down));
      if self.down.is_none() {
        self.down = Some(key);
        self.used = others().down;
      } else if self.down != Some(key) {
        self.used = true;
      }
      return false;
    }
    // The other one may still be down.
    if self.down.is_some_and(|d| d != key) {
      return false;
    }
    let alone = self.down.take().is_some() && !self.used;
    let others = others();
    alone && !others.down && !others.pressed
  }
}

/// What a key is for the apps on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digit {
  /// Not for them.
  No,
  /// The app at this place, from 0 on, and whether with Shift.
  Press(usize, bool),
  /// It belongs to such a press: nobody else is to hear of it.
  Ours,
}

/// The numbers pressed with the Windows key.
#[derive(Debug, Default)]
pub struct Digits {
  /// The one that is down, and when it was last heard, in ms.
  taken: Option<(u16, u32)>,
}

impl Digits {
  /// One that is held comes again this soon. Later, it came up while nobody
  /// could tell, such as with the screen locked.
  const AGAIN: u32 = 1100;

  /// A key went down, or `up`, at a `time`. `with` says whether the Windows
  /// key is down, with nothing but Shift, and whether that is.
  pub fn key(
    &mut self,
    key: u16,
    up: bool,
    time: u32,
    with: impl FnOnce() -> Option<bool>,
  ) -> Digit {
    // From 1 to 9, and 0 for the tenth.
    let (0x30..=0x39, at) = (key, (usize::from(key) + 9 - 0x30) % 10) else {
      return Digit::No;
    };
    let known = self.taken.filter(|(k, _)| *k == key);
    if up {
      self.taken.take_if(|(k, _)| *k == key);
      return known.map_or(Digit::No, |_| Digit::Ours);
    }
    if known.is_some_and(|(_, last)| time.wrapping_sub(last) < Self::AGAIN) {
      self.taken = Some((key, time));
      return Digit::Ours;
    }
    self.taken = None;
    with().map_or(Digit::No, |shift| {
      self.taken = Some((key, time));
      Digit::Press(at, shift)
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_number_is_ours_from_its_press_until_it_comes_up() {
    let mut all = Digits::default();
    let (one, zero) = (0x31, 0x30);
    assert_eq!(all.key(one, false, 0, || None), Digit::No, "typed");
    assert_eq!(all.key(one, true, 50, || None), Digit::No);
    assert_eq!(
      all.key(one, false, 99, || Some(false)),
      Digit::Press(0, false)
    );
    // Held, also longer than the Windows key.
    assert_eq!(all.key(one, false, 600, || None), Digit::Ours);
    assert_eq!(all.key(one, true, 700, || None), Digit::Ours);
    assert_eq!(all.key(one, false, 750, || None), Digit::No, "typed again");
    assert_eq!(
      all.key(zero, false, 800, || Some(true)),
      Digit::Press(9, true)
    );
    // It came up unheard: later it is typed.
    assert_eq!(all.key(zero, false, 9000, || None), Digit::No);
    assert_eq!(all.key(zero, true, 9050, || None), Digit::No);
    assert_eq!(all.key(0x41, false, 9100, || Some(false)), Digit::No);
  }

  const WIN: u16 = 0x5B;
  const RIGHT: u16 = 0x5C;
  const E: u16 = 0x45;

  /// What each of these says: a key, whether it goes up, and whether something
  /// is held.
  fn all(keys: &[(u16, bool, bool)]) -> Vec<bool> {
    let mut lone = Lone::default();
    let each = keys.iter();
    let others = |down| Others {
      down,
      pressed: down,
    };
    each
      .map(|(k, up, held)| lone.key(*k, *up, |_| true, || others(*held)))
      .collect()
  }

  #[test]
  fn one_that_came_up_unheard_is_not_down_for_ever() {
    let mut lone = Lone::default();
    // With L, the screen is locked: the rest is heard by nobody.
    assert!(!lone.key(WIN, false, |_| false, Others::default));
    assert!(!lone.key(0x4C, false, |_| false, Others::default));
    assert!(!lone.key(WIN, false, |_| false, Others::default));
    assert!(lone.key(WIN, true, |_| true, Others::default));
  }

  #[test]
  fn a_click_before_it_is_none_with_it() {
    let clicked = Others {
      down: false,
      pressed: true,
    };
    let mut lone = Lone::default();
    assert!(!lone.key(WIN, false, |_| false, || clicked));
    assert!(lone.key(WIN, true, |_| true, Others::default));
    // While it is held, one counts.
    assert!(!lone.key(WIN, false, |_| false, Others::default));
    assert!(!lone.key(WIN, true, |_| true, || clicked));
  }

  #[test]
  fn only_by_itself() {
    let (down, up) = (false, true);
    assert_eq!(all(&[(WIN, down, false), (WIN, up, false)]), [false, true]);
    // Held, it comes down again and again.
    let long = all(&[(WIN, down, false), (WIN, down, false), (WIN, up, false)]);
    assert_eq!(long, [false, false, true]);
    let with = all(&[
      (WIN, down, false),
      (E, down, false),
      (E, up, false),
      (WIN, up, false),
    ]);
    assert_eq!(with, [false; 4]);
    // The other way around, and with the mouse.
    let late = all(&[
      (WIN, down, false),
      (E, down, false),
      (WIN, up, false),
      (E, up, false),
    ]);
    assert_eq!(late, [false; 4]);
    assert_eq!(all(&[(WIN, down, true), (WIN, up, false)]), [false; 2]);
    assert_eq!(all(&[(WIN, down, false), (WIN, up, true)]), [false; 2]);
  }

  #[test]
  fn both_are_no_press_of_one() {
    let keys = [
      (WIN, false, false),
      (RIGHT, false, false),
      (RIGHT, true, false),
      (WIN, true, false),
    ];
    assert_eq!(all(&keys), [false; 4]);
    // What was missed doesn't last.
    assert_eq!(
      all(&[(WIN, true, false), (WIN, false, false), (WIN, true, false)]),
      [false, false, true]
    );
  }
}
