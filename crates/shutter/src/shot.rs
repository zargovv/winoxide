//! The frozen screen as images gpui can draw, readable as pixels too (one
//! copy of the bytes: the image's own).

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use shutter_core::Rect;
use shutter_core::pixels::{OwnedPlane, Pixels, Plane};

pub struct ShotPlane {
  pub rect: Rect,
  pub image: Arc<RenderImage>,
}

/// One image per monitor (BGRA, as gpui wants it).
pub struct Shot {
  pub planes: Vec<ShotPlane>,
}

impl Shot {
  #[must_use]
  pub fn new(planes: Vec<OwnedPlane>) -> Shot {
    Shot {
      planes: planes
        .into_iter()
        .filter_map(|p| {
          let buf = RgbaImage::from_raw(p.width, p.height, p.bgra)?;
          Some(ShotPlane {
            rect: p.rect,
            image: Arc::new(RenderImage::new(vec![Frame::new(buf)])),
          })
        })
        .collect(),
    }
  }
}

impl Pixels for Shot {
  fn planes(&self) -> Vec<Plane<'_>> {
    self
      .planes
      .iter()
      .filter_map(|p| {
        let size = p.image.size(0);
        Some(Plane {
          rect: p.rect,
          width: size.width.0 as u32,
          height: size.height.0 as u32,
          bgra: p.image.as_bytes(0)?,
        })
      })
      .collect()
  }
}

/// Straight RGBA → a gpui image (BGRA).
#[must_use]
pub fn render_image(rgba: &RgbaImage) -> Arc<RenderImage> {
  let mut bgra = rgba.clone();
  for p in bgra.pixels_mut() {
    p.0.swap(0, 2);
  }
  Arc::new(RenderImage::new(vec![Frame::new(bgra)]))
}
