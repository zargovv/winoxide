//! What Winoxide's apps share on screen.

mod button;
mod menu;
mod theme;

use std::sync::Arc;

use gpui::RenderImage;

pub use button::{Face, Tone, button};
pub use menu::{Menu, MenuItem, menu};
pub use theme::{FONT, Theme};

/// An icon as gpui draws it.
#[must_use]
pub fn picture(icon: icons::Icon) -> Option<Arc<RenderImage>> {
  // gpui takes BGRA in an RGBA buffer.
  let buffer = image::RgbaImage::from_raw(icon.side, icon.side, icon.bgra)?;
  Some(Arc::new(RenderImage::new(smallvec::smallvec![
    image::Frame::new(buffer)
  ])))
}
