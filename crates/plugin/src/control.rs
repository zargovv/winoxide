//! What a plugin lets the user do from outside its own windows. It is data:
//! Winoxide draws it, wherever it fits.

/// Something to do, to turn on, or to choose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Control {
  pub id: &'static str,
  pub label: &'static str,
  pub what: What,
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
  #[must_use]
  pub fn act(id: &'static str, glyph: &'static str, label: &'static str) -> Self {
    let what = What::Act(glyph);
    Self { id, label, what }
  }

  #[must_use]
  pub fn switch(id: &'static str, label: &'static str, on: bool) -> Self {
    let what = What::Switch(on);
    Self { id, label, what }
  }

  #[must_use]
  pub fn choice(id: &'static str, label: &'static str, of: &[&'static str], at: usize) -> Self {
    let what = What::Choice(of.to_vec(), at);
    Self { id, label, what }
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
