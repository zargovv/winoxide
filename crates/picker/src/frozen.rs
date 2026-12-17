//! The screens as they were when a color was wanted.

use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;
use screen::Monitor;
use shutter_core::pixels::{OwnedPlane, Plane};
use shutter_core::{Pt, Rect};

use crate::color::Color;

/// One screen, and what was on it.
pub struct Sheet {
  pub monitor: Monitor,
  pub image: Arc<RenderImage>,
}

pub struct Frozen {
  pub sheets: Vec<Sheet>,
  pub pointer: Pt,
  /// When it was asked for, to measure.
  pub since: Instant,
}

impl Frozen {
  /// Takes it now, without Winoxide's menus.
  #[cfg(target_os = "windows")]
  pub fn take() -> Self {
    if crate::script().is_some() {
      return Self::card();
    }
    let since = Instant::now();
    let monitors = screen::monitors();
    let planes = {
      let _unseen = screen::unseen();
      screen::capture(&monitors)
    };
    Self::of(&monitors, planes, screen::cursor_pos(), since)
  }

  #[cfg(not(target_os = "windows"))]
  pub fn take() -> Self {
    Self::card()
  }

  fn of(monitors: &[Monitor], planes: Vec<OwnedPlane>, pointer: Pt, since: Instant) -> Self {
    // One that couldn't be taken has no sheet: it stays as it is.
    let sheets = planes.into_iter().filter_map(|plane| {
      let monitor = monitors.iter().find(|m| m.rect == plane.rect)?.clone();
      let image = look::painted(plane.width, plane.height, plane.bgra)?;
      Some(Sheet { monitor, image })
    });
    Self {
      sheets: sheets.collect(),
      pointer,
      since,
    }
  }

  /// Screens of our own making, for a scripted run: what is really on them is
  /// nobody's business.
  pub fn card() -> Self {
    #[cfg(target_os = "windows")]
    let monitors = screen::monitors();
    #[cfg(not(target_os = "windows"))]
    let monitors = vec![Monitor {
      index: 0,
      rect: Rect::new(0.0, 0.0, 1600.0, 1000.0),
      work: Rect::new(0.0, 0.0, 1600.0, 1000.0),
      scale: 1.0,
      primary: true,
    }];
    let planes = monitors.iter().map(|m| paint(m.rect)).collect();
    Self::of(&monitors, planes, Pt::new(500.0, 400.0), Instant::now())
  }

  /// The pixel at a place, as BGRA.
  pub fn pixel(&self, x: i32, y: i32) -> Option<[u8; 4]> {
    self.sheets.iter().find_map(|s| s.plane()?.get(x, y))
  }

  pub fn color(&self, at: Pt) -> Option<Color> {
    let pixel = self.pixel(at.x.floor() as i32, at.y.floor() as i32);
    pixel.map(Color::of_bgra)
  }
}

impl Sheet {
  fn plane(&self) -> Option<Plane<'_>> {
    let size = self.image.size(0);
    Some(Plane {
      rect: self.monitor.rect,
      width: size.width.0 as u32,
      height: size.height.0 as u32,
      bgra: self.image.as_bytes(0)?,
    })
  }
}

/// Tiles of color with round dots on them, so that there are edges to look at.
fn paint(rect: Rect) -> OwnedPlane {
  const TILE: u32 = 120;
  const INKS: [u32; 12] = [
    0x4C_A3_FF, 0xF4_F5_F7, 0xE5_48_4D, 0x1B_1D_21, 0x4C_C3_8A, 0xFF_B0_2E, 0x7C_3A_ED, 0x8B_83_78,
    0x00_5F_6A, 0xFF_CB_A4, 0x0A_23_47, 0xFF_FF_FF,
  ];
  let (wide, tall) = (rect.w as u32, rect.h as u32);
  let mut bgra = Vec::with_capacity((wide * tall * 4) as usize);
  for y in 0..tall {
    for x in 0..wide {
      let tile = x / TILE + y / TILE * 5;
      let (dx, dy) = (x % TILE, y % TILE);
      let (dx, dy) = (dx.abs_diff(TILE / 2), dy.abs_diff(TILE / 2));
      let dot = u32::from(dx * dx + dy * dy < 32 * 32);
      let [_, r, g, b] = INKS[((tile + dot * 3) % 12) as usize].to_be_bytes();
      bgra.extend([b, g, r, 255]);
    }
  }
  OwnedPlane {
    rect,
    width: wide,
    height: tall,
    bgra,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_color_is_read_where_the_pointer_is() {
    let frozen = Frozen::card();
    assert_eq!(
      frozen.color(Pt::new(3.9, 2.0)),
      Some(Color::hex(0x4C_A3_FF))
    );
    assert_eq!(
      frozen.color(Pt::new(60.0, 60.0)),
      Some(Color::hex(0x1B_1D_21))
    );
    assert_eq!(frozen.color(Pt::new(-1.0, 2.0)), None);
  }
}
