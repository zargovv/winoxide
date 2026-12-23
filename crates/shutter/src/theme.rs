//! Shutter's identity in colors, type and shadows (docs/shutter.md).

use gpui::{BoxShadow, Hsla, Rgba, point, px, rgb, rgba};

/// A palette: the darkroom over the screen, or the panels'.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
  pub surface: Hsla,
  pub raised: Hsla,
  pub hover: Hsla,
  pub hairline: Hsla,
  pub text: Hsla,
  pub text_dim: Hsla,
  pub accent: Hsla,
  pub on_accent: Hsla,
}

fn c(v: u32) -> Hsla {
  rgb(v).into()
}

fn ca(v: u32) -> Hsla {
  rgba(v).into()
}

#[must_use]
pub fn darkroom() -> Theme {
  Theme {
    surface: ca(0x1A1918DC),
    raised: c(0x262422),
    hover: ca(0xFFFFFF14),
    hairline: ca(0xFFFFFF1A),
    text: c(0xF3F0EC),
    text_dim: c(0xA39E97),
    accent: c(0xFFB547),
    on_accent: c(0x1A1206),
  }
}

/// The darkroom while something is recorded, or framed for it: its light is
/// red.
#[must_use]
pub fn filming() -> Theme {
  Theme {
    accent: c(0xFF6054),
    on_accent: c(0x240705),
    ..darkroom()
  }
}

/// The panels: Winoxide's surfaces and text, with Shutter's own accent.
#[must_use]
pub fn panel(look: &look::Theme) -> Theme {
  let dark = lithe::luminance(look.text) > 0.5;
  Theme {
    surface: look.raised,
    raised: look.raised,
    hover: look.hover,
    hairline: look.edge,
    text: look.text,
    text_dim: look.dim,
    accent: c(if dark { 0xFFB547 } else { 0xC2780A }),
    on_accent: c(if dark { 0x1A1206 } else { 0xFFFFFF }),
  }
}

/// The veil over everything outside the frame.
pub const VEIL: f32 = 0.45;

pub const UI_FONT: &str = "Inter";
pub const MONO_FONT: &str = "Geist Mono";

/// Contact + ambient shadow of floating surfaces, scaled by `k` (0..1).
#[must_use]
pub fn float_shadow(k: f32) -> Vec<BoxShadow> {
  vec![
    BoxShadow {
      color: Hsla {
        a: 0.30 * k,
        ..gpui::black()
      },
      offset: point(px(0.), px(1.)),
      blur_radius: px(2.),
      spread_radius: px(0.),
      inset: false,
    },
    BoxShadow {
      color: Hsla {
        a: 0.35 * k,
        ..gpui::black()
      },
      offset: point(px(0.), px(10. * k)),
      blur_radius: px(28.),
      spread_radius: px(-4.),
      inset: false,
    },
  ]
}

/// A doc colour as gpui's.
#[must_use]
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
pub fn ink(c: shutter_core::doc::Color) -> Hsla {
  let [r, g, b, a] = c.0;
  Rgba {
    r: f32::from(r) / 255.0,
    g: f32::from(g) / 255.0,
    b: f32::from(b) / 255.0,
    a: f32::from(a) / 255.0,
  }
  .into()
}
