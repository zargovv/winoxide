//! What apps tell on their icons: how far they are with something, and a
//! small picture, such as the number of messages.
//!
//! It comes as Windows' own taskbar gets it, which isn't documented. More
//! often than there is something new to see, so what looks the same is no
//! news.

use std::collections::HashMap;
use std::sync::Arc;

use icons::Icon;

/// How it stands with what an app is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
  /// Nobody knows how far it is.
  Busy,
  Going,
  Paused,
  Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
  pub stand: Stand,
  /// Out of 100.
  pub done: u8,
}

/// What one window has told.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
  pub progress: Option<Progress>,
  pub badge: Option<Arc<Icon>>,
}

/// By window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tales(HashMap<isize, Told>);

/// The whole of it, as it is sent.
const ALL: usize = 0xFFFE;

impl Tales {
  /// A window told how it stands. Each of these says whether there is
  /// something new to see.
  pub fn stand(&mut self, window: isize, sent: usize) -> bool {
    let stand = match sent {
      1 => Stand::Busy,
      2 => Stand::Going,
      4 => Stand::Failed,
      8 => Stand::Paused,
      _ => return self.change(window, |t| t.progress = None),
    };
    self.change(window, |t| {
      let done = t.progress.map_or(0, |p| p.done);
      t.progress = Some(Progress { stand, done });
    })
  }

  /// How far it is. That alone says that it goes on.
  pub fn value(&mut self, window: isize, sent: usize) -> bool {
    let done = (sent.min(ALL) * 100 / ALL) as u8;
    self.change(window, |t| {
      let stand = t.progress.map(|p| p.stand);
      let stand = stand.filter(|s| *s != Stand::Busy);
      t.progress = Some(Progress {
        stand: stand.unwrap_or(Stand::Going),
        done,
      });
    })
  }

  pub fn badge(&mut self, window: isize, now: Option<Icon>) -> bool {
    self.change(window, |t| {
      if t.badge.as_deref() != now.as_ref() {
        t.badge = now.map(Arc::new);
      }
    })
  }

  fn change(&mut self, window: isize, by: impl FnOnce(&mut Told)) -> bool {
    let old = self.0.remove(&window).unwrap_or_default();
    let mut new = old.clone();
    by(&mut new);
    let same = new == old;
    if new != Told::default() {
      self.0.insert(window, new);
    }
    !same
  }

  /// Forgets the windows that are gone. Whether there were any.
  pub fn keep(&mut self, there: impl Fn(isize) -> bool) -> bool {
    let before = self.0.len();
    self.0.retain(|w, _| there(*w));
    self.0.len() != before
  }

  pub fn badges(&self) -> impl Iterator<Item = &Arc<Icon>> {
    self.0.values().filter_map(|t| t.badge.as_ref())
  }

  /// All an app's windows tell, as one. What needs the user goes before what
  /// goes on, and of several that go on it is the middle.
  #[must_use]
  pub fn of(&self, windows: &[isize]) -> Told {
    let told = || windows.iter().filter_map(|w| self.0.get(w));
    let all = || told().filter_map(|t| t.progress);
    let progress = all().map(|p| p.stand).max().map(|stand| {
      let same = all().filter(|p| p.stand == stand);
      let (sum, count) = same.fold((0, 0), |(s, c), p| (s + u32::from(p.done), c + 1));
      Progress {
        stand,
        done: (sum / count) as u8,
      }
    });
    Told {
      progress,
      badge: told().find_map(|t| t.badge.clone()),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn at(stand: Stand, done: u8) -> Progress {
    Progress { stand, done }
  }

  #[test]
  fn only_what_can_be_seen_is_news() {
    let mut all = Tales::default();
    let of = |all: &Tales| all.of(&[1]).progress;
    assert!(all.stand(1, 1) && !all.stand(1, 1));
    assert_eq!(of(&all), Some(at(Stand::Busy, 0)));
    assert!(all.value(1, 0x4000), "a value says that it goes on");
    assert_eq!(of(&all), Some(at(Stand::Going, 25)));
    assert!(!all.value(1, 0x4010), "the same to the eye");
    assert!(all.stand(1, 8) && all.value(1, ALL));
    assert_eq!(of(&all), Some(at(Stand::Paused, 100)), "it stays paused");
    assert!(all.stand(1, 0) && !all.stand(1, 0));
    assert_eq!(all, Tales::default());
  }

  #[test]
  fn an_app_shows_what_its_windows_tell() {
    let mut all = Tales::default();
    let badge = Icon {
      side: 1,
      bgra: vec![1, 2, 3, 4],
    };
    let _ = (all.value(1, ALL / 2), all.value(2, ALL));
    assert!(all.badge(2, Some(badge.clone())) && !all.badge(2, Some(badge.clone())));
    let both = all.of(&[1, 2, 3]);
    assert_eq!(both.progress, Some(at(Stand::Going, 75)));
    assert_eq!(both.badge.as_deref(), Some(&badge));
    assert!(all.stand(1, 4));
    let both = all.of(&[1, 2]);
    assert_eq!(both.progress, Some(at(Stand::Failed, 50)), "that one alone");
    assert!(all.keep(|w| w == 1) && !all.keep(|_| true));
    assert_eq!(all.of(&[2]), Told::default());
  }
}
