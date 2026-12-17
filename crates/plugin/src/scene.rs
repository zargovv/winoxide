//! Windows of ours that belong to the screen as much as other programs' do,
//! such as the taskbar and its menus: whoever takes a picture of the screen
//! wants them in it. What takes the picture itself isn't of them.

use std::sync::{PoisonError, RwLock};

static PART: RwLock<Vec<isize>> = RwLock::new(Vec::new());

/// Says that a window is, by its native handle, for as long as this is kept.
#[must_use]
pub struct PartOfScreen(isize);

impl PartOfScreen {
  pub fn new(window: isize) -> Self {
    let mut all = PART.write().unwrap_or_else(PoisonError::into_inner);
    all.push(window);
    Self(window)
  }

  #[must_use]
  pub fn has(window: isize) -> bool {
    let all = PART.read().unwrap_or_else(PoisonError::into_inner);
    all.contains(&window)
  }
}

impl Drop for PartOfScreen {
  fn drop(&mut self) {
    let mut all = PART.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(at) = all.iter().position(|w| *w == self.0) {
      all.swap_remove(at);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_window_is_part_of_the_screen_until_it_is_gone() {
    let (one, other) = (PartOfScreen::new(-7), PartOfScreen::new(-8));
    assert!(PartOfScreen::has(-7) && PartOfScreen::has(-8));
    drop(one);
    assert!(!PartOfScreen::has(-7) && PartOfScreen::has(-8));
    drop(other);
  }
}
