//! What a plugin lets the user do from outside its own windows. It is data:
//! Winoxide draws it, wherever it fits.

use lithe::Shortcut;

/// Something to do, to turn on, or to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
  pub id: &'static str,
  pub label: &'static str,
  pub what: What,
  /// The keys that do the same, as they are shown.
  pub hint: String,
  pub enabled: bool,
  /// Starts a new group.
  pub apart: bool,
  /// It is about what the plugin does right now, not a setting: there is
  /// nothing to set while it is off.
  pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
  /// Done once; the name of its glyph.
  Act(&'static str),
  Switch(bool),
  /// One of a few, and which it is.
  Choice(Vec<&'static str>, usize),
}

/// What the user did with a [`Control`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
  Done,
  On(bool),
  At(usize),
}

impl Control {
  fn new(id: &'static str, label: &'static str, what: What) -> Self {
    Self {
      id,
      label,
      hint: String::new(),
      enabled: true,
      apart: false,
      live: matches!(what, What::Act(_)),
      what,
    }
  }

  #[must_use]
  pub fn act(id: &'static str, glyph: &'static str, label: &'static str) -> Self {
    Self::new(id, label, What::Act(glyph))
  }

  #[must_use]
  pub fn switch(id: &'static str, label: &'static str, on: bool) -> Self {
    Self::new(id, label, What::Switch(on))
  }

  #[must_use]
  pub fn choice(id: &'static str, label: &'static str, of: &[&'static str], at: usize) -> Self {
    Self::new(id, label, What::Choice(of.to_vec(), at))
  }

  #[must_use]
  pub fn hint(self, hint: String) -> Self {
    Self { hint, ..self }
  }

  #[must_use]
  pub fn enabled(self, enabled: bool) -> Self {
    Self { enabled, ..self }
  }

  #[must_use]
  pub fn live(self) -> Self {
    Self { live: true, ..self }
  }

  #[must_use]
  pub fn apart(self) -> Self {
    Self {
      apart: true,
      ..self
    }
  }

  /// Shows it as it is with a new value, which the plugin hasn't heard of.
  pub fn take(&mut self, value: Value) {
    match (&mut self.what, value) {
      (What::Switch(on), Value::On(now)) => *on = now,
      (What::Choice(of, at), Value::At(now)) if now < of.len() => *at = now,
      _ => {}
    }
  }
}

/// A shortcut a plugin works with from anywhere.
#[derive(Clone, Debug)]
pub struct Keys {
  pub id: &'static str,
  /// What it does.
  pub label: String,
  pub now: Shortcut,
  /// What it is until the user chooses another.
  pub usual: Shortcut,
  /// Whether Windows would let the plugin have one. Returns at once.
  pub is_free: fn(&Shortcut) -> bool,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_control_only_takes_what_fits_it() {
    let mut keep = Control::choice("keep", "Keep", &["Forever", "A week"], 0);
    keep.take(Value::At(1));
    keep.take(Value::At(2));
    keep.take(Value::On(true));
    assert_eq!(keep.what, What::Choice(vec!["Forever", "A week"], 1));
    let mut on = Control::switch("a", "A", false);
    on.take(Value::On(true));
    assert_eq!(on.what, What::Switch(true));
  }
}
