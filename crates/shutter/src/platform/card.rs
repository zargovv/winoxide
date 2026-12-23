//! A desktop-like test card instead of the real screen: the stub's screen,
//! and on Windows the screen of a development run (`SHUTTER_DEMO=card…`),
//! so that checking the overlay never captures what is really on screen.

use shutter_core::pixels::OwnedPlane;
use shutter_core::targets::{Scene, Win};
use shutter_core::{Pt, Rect};

use super::Monitor;

/// Whether this run shows the test card (a development run asked for it).
#[must_use]
pub fn on() -> bool {
  cfg!(not(target_os = "windows"))
    || std::env::var("SHUTTER_DEMO").is_ok_and(|v| v.contains("card"))
}

/// One monitor of at most 1600 × 1000 px at the top-left of `real`.
#[must_use]
pub fn monitor(real: Option<&Monitor>) -> Monitor {
  let (x, y, scale) = real.map_or((0.0, 0.0, 1.0), |m| (m.rect.x, m.rect.y, m.scale));
  let w = real.map_or(1600.0, |m| m.rect.w.min(1600.0 * m.scale));
  let h = real.map_or(1000.0, |m| m.rect.h.min(1000.0 * m.scale));
  Monitor {
    index: real.map_or(0, |m| m.index),
    rect: Rect::new(x, y, w, h),
    work: Rect::new(x, y, w, h - 40.0 * scale),
    scale,
    primary: true,
  }
}

/// `SHUTTER_CARD` names a picture that lies on it.
fn picture() -> Option<image::RgbaImage> {
  let path = std::env::var_os("SHUTTER_CARD")?;
  Some(image::open(path).ok()?.to_rgba8())
}

/// The card's two "windows", relative to the monitor's size.
fn windows(m: &Monitor) -> [Rect; 2] {
  let r = m.rect;
  [
    Rect::new(r.x + r.w * 0.12, r.y + r.h * 0.15, r.w * 0.44, r.h * 0.5),
    Rect::new(r.x + r.w * 0.5, r.y + r.h * 0.42, r.w * 0.4, r.h * 0.42),
  ]
}

/// A gradient with two "windows" (a title bar, a toolbar, some text lines).
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn capture(monitors: &[Monitor]) -> Vec<OwnedPlane> {
  monitors
    .iter()
    .map(|m| {
      let (w, h) = (m.rect.w as u32, m.rect.h as u32);
      let wins = windows(m);
      let mut bgra = Vec::with_capacity((w * h * 4) as usize);
      for y in 0..h {
        for x in 0..w {
          let p = Pt::new(m.rect.x + x as f32, m.rect.y + y as f32);
          let hit = wins.iter().rposition(|r| r.contains(p));
          let (r, g, b) = match hit {
            Some(i) => {
              let wr = wins[i];
              let (lx, ly) = (p.x - wr.x, p.y - wr.y);
              let bar = 34.0 * m.scale;
              if ly < bar {
                if i == 0 { (36, 36, 40) } else { (58, 64, 84) }
              } else if ly < bar * 2.0
                && lx > 12.0 * m.scale
                && ((lx / (40.0 * m.scale)) as u32).is_multiple_of(2)
              {
                (225, 222, 216)
              } else if ly > bar * 2.6
                && (((ly - bar * 2.6) / (14.0 * m.scale)) as u32).is_multiple_of(2)
                && lx > 20.0 * m.scale
                && lx < wr.w * 0.8
              {
                (200, 196, 190)
              } else {
                (246, 244, 240)
              }
            }
            None => (
              (x * 60 / w.max(1) + 30) as u8,
              (y * 80 / h.max(1) + 60) as u8,
              120,
            ),
          };
          bgra.extend_from_slice(&[b, g, r, 255]);
        }
      }
      if let Some(picture) = picture() {
        let (left, top) = (w / 6, h / 6);
        for (x, y, p) in picture.enumerate_pixels() {
          let at = ((y + top) * w + x + left) as usize * 4;
          let [r, g, b, _] = p.0;
          if x + left < w
            && let Some(to) = bgra.get_mut(at..at + 4)
          {
            to.copy_from_slice(&[b, g, r, 255]);
          }
        }
      }
      OwnedPlane {
        rect: m.rect,
        width: w,
        height: h,
        bgra,
      }
    })
    .collect()
}

/// What can be taken on the card.
#[must_use]
pub fn scene(monitors: &[Monitor]) -> Scene {
  let mut out = Vec::new();
  for m in monitors {
    for (i, r) in windows(m).into_iter().enumerate().rev() {
      let bar = 34.0 * m.scale;
      out.push(Win {
        id: (m.index * 10 + i + 1) as u64,
        rect: r,
        title: if i == 0 {
          "Notes".into()
        } else {
          "Preview".into()
        },
        elements: vec![
          Rect::new(r.x, r.y, r.w, bar),
          Rect::new(r.x + 12.0 * m.scale, r.y + bar, r.w - 24.0 * m.scale, bar),
          Rect::new(
            r.x + 20.0 * m.scale,
            r.y + bar * 2.6,
            r.w * 0.8 - 20.0 * m.scale,
            r.h - bar * 3.0,
          ),
        ],
      });
    }
  }
  Scene {
    screens: monitors.iter().map(|m| m.rect).collect(),
    windows: out,
  }
}
