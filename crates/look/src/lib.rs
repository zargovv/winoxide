//! What Winoxide's apps share on screen.

mod ask;
mod button;
mod menu;
mod rows;
mod theme;

use std::sync::Arc;

use gpui::RenderImage;

pub use ask::{AskHost, Asked, Question, Reply, question};
pub use button::{Face, Tone, button};
pub use menu::{Contents, Mark, MenuHost, MenuItem, Menus, Pressed, choose, menus, shadow};
pub use rows::{Wave, marker, row_fill, uncover};
pub use theme::{FONT, Theme};

/// An icon as gpui draws it.
#[must_use]
pub fn picture(icon: icons::Icon) -> Option<Arc<RenderImage>> {
  painted(icon.side, icon.side, icon.bgra)
}

/// A picture of any size, in blue, green, red, alpha.
#[must_use]
pub fn painted(wide: u32, tall: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
  // gpui takes BGRA in an RGBA buffer.
  let buffer = image::RgbaImage::from_raw(wide, tall, bgra)?;
  Some(Arc::new(RenderImage::new(smallvec::smallvec![
    image::Frame::new(buffer)
  ])))
}
