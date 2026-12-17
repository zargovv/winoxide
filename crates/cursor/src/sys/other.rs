//! Not Windows: nothing is kept.

use std::sync::Arc;

use lithe::Shortcut;
use plugin::Home;

pub struct Keeper;

impl Drop for Keeper {
  fn drop(&mut self) {}
}

impl Keeper {
  #[expect(clippy::unnecessary_wraps, reason = "the same as on Windows")]
  pub fn start(_home: Arc<dyn Home>, _shortcut: &Shortcut) -> std::io::Result<Self> {
    Ok(Self)
  }
  #[expect(clippy::unused_self, reason = "the same as on Windows")]
  pub fn keep(&self, _on: bool) {}
  #[expect(clippy::unused_self, reason = "the same as on Windows")]
  pub fn assign(&self, _shortcut: &Shortcut) {}
}

pub fn is_kept() -> bool {
  false
}

pub fn is_free(_shortcut: &Shortcut) -> bool {
  true
}

pub fn let_go() {}
