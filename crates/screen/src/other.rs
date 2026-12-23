//! Not Windows: windows are ordinary ones, and there is no screen to freeze.

use shutter_core::{Pt, Rect};

#[must_use]
pub fn cursor_pos() -> Pt {
  Pt::new(500.0, 400.0)
}

#[must_use]
pub fn window_id(_: &gpui::Window) -> Option<isize> {
  Some(0)
}

pub fn place_overlay(_: isize, _: Rect) {}

pub fn float(_: isize, _: Rect, _: bool) {}

pub fn shift(_: isize, _: Pt) {}

pub fn keep_out(_: isize, _: bool) {}

pub fn focus(window: &gpui::Window) {
  window.activate_window();
}

pub fn hide(_: &gpui::Window) {}

pub fn let_through(_: &[isize]) {}

pub fn put_cursor(_: Pt) {}
