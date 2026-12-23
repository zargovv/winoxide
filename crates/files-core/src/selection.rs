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
  /// The lead only marks the place where something was: the first step comes
  /// to it, not past it.
  rests: bool,
  /// Where the keyboard goes on once what is selected is gone.
  heir: Option<OsString>,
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
  /// All of these, the keyboard at the first.
  #[must_use]
  pub fn of(names: Vec<OsString>) -> Self {
    let first = names.first().cloned();
    Self {
      names: names.into_iter().collect(),
      anchor: first.clone(),
      lead: first,
      ..Self::default()
    }
  }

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
    (self.rests, self.heir) = (false, None);
  }

  /// What is selected is about to be deleted: the keyboard then goes on from
  /// what comes after it, or before it at the end.
  pub fn will_go(&mut self, order: &[&OsStr]) {
    let Some(last) = order.iter().rposition(|n| self.has(n)) else {
      return;
    };
    let after = order[last..].iter().find(|n| !self.has(n));
    let before = || order[..last].iter().rfind(|n| !self.has(n));
    self.heir = after.or_else(before).map(|n| (*n).to_owned());
  }

  /// Moves by lines; the index of the line it came to.
  pub fn step(&mut self, order: &[&OsStr], by: isize, reach: Reach) -> Option<usize> {
    let last = order.len().checked_sub(1)?;
    let now = self
      .lead
      .as_deref()
      .and_then(|l| order.iter().position(|o| *o == l));
    let next = match now {
      Some(i) if self.rests && by != isize::MIN && by != isize::MAX => i,
      Some(i) => i.saturating_add_signed(by).min(last),
      // From nowhere, up starts at the bottom, and so does going to the end.
      None if by == -1 || by == isize::MAX => last,
      None => 0,
    };
    self.pick(order, order[next], reach);
    Some(next)
  }

  /// What a box drawn over `lines` selects, beside what was selected `before`
  /// it: those as well, or with `flip` the other way around. `down` is which
  /// end of it the pointer is at.
  pub fn sweep(
    &mut self,
    order: &[&OsStr],
    before: &Self,
    lines: &[usize],
    flip: bool,
    down: bool,
  ) {
    self.names.clone_from(&before.names);
    let lines: Vec<&OsStr> = lines
      .iter()
      .filter_map(|i| order.get(*i).copied())
      .collect();
    for name in &lines {
      if !self.names.insert((*name).to_owned()) && flip {
        self.names.remove(*name);
      }
    }
    let ends = (lines.first(), lines.last());
    let (anchor, lead) = if down { ends } else { (ends.1, ends.0) };
    self.anchor = anchor.map(|n| (*n).to_owned());
    self.lead = lead.map(|n| (*n).to_owned());
    self.rests = false;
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
    if self.names.is_empty()
      && self.lead.is_none()
      && let Some(heir) = self.heir.take_if(|h| shown.contains(h.as_os_str()))
    {
      (self.anchor, self.lead) = (Some(heir.clone()), Some(heir));
      self.rests = true;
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
  fn the_keyboard_goes_on_where_something_was_deleted() {
    let (o, mut s) = (order(), Selection::default());
    s.pick(&o, o[1], Reach::Only);
    s.pick(&o, o[2], Reach::Range);
    s.will_go(&o);
    s.keep(&o);
    assert_eq!(picked(&s), "bc", "they are still there");
    let left = [o[0], o[3]];
    s.keep(&left);
    assert!(s.is_empty(), "deleting again does nothing");
    let (mut up, mut down) = (s.clone(), s.clone());
    assert_eq!(down.step(&left, 1, Reach::Only), Some(1));
    assert_eq!(up.step(&left, -1, Reach::Only), Some(1));
    assert_eq!(up.step(&left, -1, Reach::Only), Some(0));
    assert_eq!(s.step(&left, isize::MIN, Reach::Only), Some(0));

    let mut end = Selection::default();
    end.pick(&o, o[3], Reach::Only);
    end.will_go(&o);
    end.keep(&o[..3]);
    assert_eq!(end.lead(), Some(o[2]), "nothing comes after it");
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

  #[test]
  fn a_box_adds_to_what_was_there_or_flips_it() {
    let order = ["a", "b", "c", "d", "e"].map(OsStr::new);
    let mut before = Selection::default();
    before.pick(&order, OsStr::new("b"), Reach::Only);
    let has = |s: &Selection| order.map(|n| s.has(n));
    let mut s = before.clone();
    s.sweep(&order, &before, &[1, 2, 3], false, true);
    assert_eq!(has(&s), [false, true, true, true, false]);
    assert_eq!(s.lead(), Some(OsStr::new("d")));
    // Drawn back, it lets go of what it isn't over anymore.
    s.sweep(&order, &before, &[2], false, false);
    assert_eq!(has(&s), [false, true, true, false, false]);
    s.sweep(&order, &before, &[1, 2], true, true);
    assert_eq!(has(&s), [false, false, true, false, false]);
    s.sweep(&order, &Selection::default(), &[], false, true);
    assert!(s.is_empty() && s.lead().is_none());
  }
}
