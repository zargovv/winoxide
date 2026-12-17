//! The Windows key pressed by itself, as it opens Start.

/// Follows the keys for it.
#[derive(Debug, Default)]
pub struct Lone {
  /// The Windows key that is down.
  down: Option<u16>,
  /// Something else was pressed with it.
  used: bool,
}

/// The two there are.
const KEYS: [u16; 2] = [0x5B, 0x5C];

impl Lone {
  /// A key went down, or `up`. True for the Windows key that comes up with
  /// nothing pressed meanwhile. `held` says whether another key or a button of
  /// the mouse is down, or was since the last time.
  pub fn key(&mut self, key: u16, up: bool, held: impl FnOnce() -> bool) -> bool {
    if !KEYS.contains(&key) {
      self.used = true;
      return false;
    }
    if !up {
      if self.down.is_none() {
        self.down = Some(key);
        self.used = held();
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
    alone && !held()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const WIN: u16 = 0x5B;
  const RIGHT: u16 = 0x5C;
  const E: u16 = 0x45;

  /// What each of these says: a key, whether it goes up, and whether something
  /// is held.
  fn all(keys: &[(u16, bool, bool)]) -> Vec<bool> {
    let mut lone = Lone::default();
    let each = keys.iter();
    each
      .map(|(k, up, held)| lone.key(*k, *up, || *held))
      .collect()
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
