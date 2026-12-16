//! What is selected, by name: a refresh or another order keeps it.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
  names: HashSet<OsString>,
  /// Where a range starts.
  anchor: Option<OsString>,
  /// What the keyboard moves from.
  lead: Option<OsString>,
}

/// How a press or a key changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
  /// Only this.
  Only,
  /// This as well, or not anymore.
  Toggle,
  /// Everything from the anchor to this.
  Range,
}

impl Selection {
  #[must_use]
  pub fn has(&self, name: &OsStr) -> bool {
    self.names.contains(name)
  }

  #[must_use]
  pub fn len(&self) -> usize {
    self.names.len()
  }

  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.names.is_empty()
  }

  #[must_use]
  pub fn lead(&self) -> Option<&OsStr> {
    self.lead.as_deref()
  }

  pub fn clear(&mut self) {
    *self = Self::default();
  }

  /// `order` is what is shown, from the top.
  pub fn pick(&mut self, order: &[&OsStr], name: &OsStr, reach: Reach) {
    match reach {
      Reach::Only => {
        self.names.clear();
        self.names.insert(name.into());
        self.anchor = Some(name.into());
      }
      Reach::Toggle => {
        if !self.names.remove(name) {
          self.names.insert(name.into());
        }
        self.anchor = Some(name.into());
      }
      Reach::Range => {
        let at = |n: &OsStr| order.iter().position(|o| *o == n);
        let to = at(name);
        let from = self.anchor.as_deref().and_then(at).or(to);
        if let (Some(a), Some(b)) = (from, to) {
          self.names = order[a.min(b)..=a.max(b)]
            .iter()
            .map(|n| (*n).to_owned())
            .collect();
          self.anchor = Some(order[a].into());
        }
      }
    }
    self.lead = Some(name.into());
  }

  /// Moves by lines; the index of the line it came to.
  pub fn step(&mut self, order: &[&OsStr], by: isize, reach: Reach) -> Option<usize> {
    let last = order.len().checked_sub(1)?;
    let now = self
      .lead
      .as_deref()
      .and_then(|l| order.iter().position(|o| *o == l));
    let next = match now {
      Some(i) => i.saturating_add_signed(by).min(last),
      // From nowhere, up starts at the bottom, and so does going to the end.
      None if by == -1 || by == isize::MAX => last,
      None => 0,
    };
    self.pick(order, order[next], reach);
    Some(next)
  }

  pub fn all(&mut self, order: &[&OsStr]) {
    self.names = order.iter().map(|n| (*n).to_owned()).collect();
  }

  /// Forgets what isn't shown anymore: no action may reach what can't be seen.
  pub fn keep(&mut self, order: &[&OsStr]) {
    let shown: HashSet<&OsStr> = order.iter().copied().collect();
    self.names.retain(|n| shown.contains(n.as_os_str()));
    for mark in [&mut self.anchor, &mut self.lead] {
      if mark.as_deref().is_some_and(|m| !shown.contains(m)) {
        *mark = None;
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn order() -> Vec<&'static OsStr> {
    ["a", "b", "c", "d"].map(OsStr::new).to_vec()
  }

  fn picked(s: &Selection) -> String {
    order()
      .iter()
      .filter(|n| s.has(n))
      .map(|n| n.to_string_lossy())
      .collect()
  }

  #[test]
  fn ranges_pivot_on_the_anchor() {
    let (o, mut s) = (order(), Selection::default());
    s.pick(&o, o[2], Reach::Only);
    s.pick(&o, o[3], Reach::Range);
    assert_eq!(picked(&s), "cd");
    s.pick(&o, o[0], Reach::Range);
    assert_eq!(picked(&s), "abc");
    s.pick(&o, o[1], Reach::Toggle);
    assert_eq!(picked(&s), "ac");
  }

  #[test]
  fn keys_stop_at_the_ends() {
    let (o, mut s) = (order(), Selection::default());
    assert_eq!(s.step(&o, 1, Reach::Only), Some(0));
    assert_eq!(s.step(&o, 99, Reach::Only), Some(3));
    assert_eq!(s.step(&o, -1, Reach::Range), Some(2));
    assert_eq!(picked(&s), "cd");
    assert_eq!(s.step(&[], 1, Reach::Only), None);
  }

  #[test]
  fn what_is_gone_is_not_selected() {
    let (o, mut s) = (order(), Selection::default());
    s.all(&o);
    s.pick(&o, o[0], Reach::Range);
    s.all(&o);
    s.keep(&o[1..]);
    assert_eq!(picked(&s), "bcd");
    assert_eq!(s.lead(), None);
  }
}
