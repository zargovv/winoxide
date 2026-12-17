//! Where the cursor may go, in physical pixels.

#![cfg_attr(
  not(target_os = "windows"),
  allow(dead_code, reason = "only Windows has a cursor to keep")
)]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pen {
  pub left: i32,
  pub top: i32,
  pub right: i32,
  pub bottom: i32,
}

impl Pen {
  fn holds(&self, other: &Self) -> bool {
    self.left <= other.left
      && self.top <= other.top
      && self.right >= other.right
      && self.bottom >= other.bottom
  }

  /// Whether the cursor is to be put into this pen again, now that it is in
  /// `now`. Windows lets it out whenever another window comes to the front:
  /// then it has all the screens. Any other pen is another program's, such as
  /// a game's, and that one's to keep.
  pub fn is_left(&self, now: &Self) -> bool {
    now != self && now.holds(self)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const fn pen(left: i32, top: i32, right: i32, bottom: i32) -> Pen {
    Pen {
      left,
      top,
      right,
      bottom,
    }
  }

  #[test]
  fn it_is_kept_again_only_when_windows_let_it_out() {
    let screen = pen(0, 0, 1920, 1080);
    assert!(!screen.is_left(&screen), "it is kept");
    assert!(screen.is_left(&pen(-1920, 0, 3840, 1080)), "all screens");
    let game = pen(100, 100, 900, 700);
    assert!(!screen.is_left(&game), "a game has it");
    let elsewhere = pen(1920, 0, 3840, 1080);
    assert!(!screen.is_left(&elsewhere), "and on another screen");
  }
}
