//! Colors. Dark and light are designed apart; heat is one blue in both.

use gpui::{Hsla, WindowAppearance, rgb, rgba};
use lithe::{ScrollbarStyle, TextFieldStyle};

pub const FONT: &str = "Segoe UI";
/// Mica comes and goes with the window's focus, gently.
pub const MICA: lithe::SpringCfg = lithe::SpringCfg::new(0.55, 1.0);

#[derive(Clone, Copy, Debug)]
pub struct Theme {
  /// The window: title bar and navigation.
  pub base: Hsla,
  /// The page.
  pub page: Hsla,
  /// Floating things.
  pub raised: Hsla,
  pub line: Hsla,
  /// Around floating things.
  pub edge: Hsla,
  pub text: Hsla,
  pub dim: Hsla,
  pub faint: Hsla,
  /// Under the pointer: buttons, places.
  pub hover: Hsla,
  /// Under the pointer: rows, which are wide and need to be told apart.
  pub row: Hsla,
  pub selected: Hsla,
  pub field: Hsla,
  pub accent: Hsla,
  pub heat: Hsla,
  /// How strong the hottest cell gets.
  pub heat_top: f32,
  pub danger: Hsla,
  pub on_danger: Hsla,
  pub good: Hsla,
  pub shadow: Hsla,
  dark: bool,
}

fn c(hex: u32) -> Hsla {
  rgb(hex).into()
}

fn ca(hex: u32) -> Hsla {
  rgba(hex).into()
}

impl Theme {
  #[must_use]
  pub fn of(appearance: WindowAppearance) -> Self {
    match appearance {
      WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
      WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
    }
  }

  fn dark() -> Self {
    Self {
      base: c(0x1A1C20),
      page: c(0x222429),
      raised: c(0x2C2F36),
      line: ca(0xFFFFFF14),
      edge: ca(0xFFFFFF1F),
      text: c(0xF1F2F4),
      dim: c(0xA6AAB3),
      faint: c(0x757A85),
      hover: ca(0xFFFFFF12),
      row: ca(0xFFFFFF1C),
      selected: ca(0x4CA3FF2E),
      field: ca(0xFFFFFF0F),
      accent: c(0x4CA3FF),
      heat: c(0x3E97F7),
      heat_top: 0.64,
      danger: c(0xE5484D),
      on_danger: c(0xFFFFFF),
      good: c(0x4CC38A),
      shadow: ca(0x00000073),
      dark: true,
    }
  }

  fn light() -> Self {
    Self {
      base: c(0xECEEF2),
      page: c(0xFBFCFD),
      raised: c(0xFFFFFF),
      line: ca(0x00000014),
      edge: ca(0x0000001C),
      text: c(0x1B1D21),
      dim: c(0x5A606B),
      faint: c(0x8A909B),
      hover: ca(0x0000000D),
      row: ca(0x00000016),
      selected: ca(0x0F6CBD24),
      field: ca(0x0000000D),
      accent: c(0x0F6CBD),
      heat: c(0x3B93EE),
      heat_top: 0.62,
      danger: c(0xC93A40),
      on_danger: c(0xFFFFFF),
      good: c(0x2A8C5C),
      shadow: ca(0x00000030),
      dark: false,
    }
  }

  /// A cell's tint for a load from 0 to 1. The root lifts small loads, which
  /// are most of them, off the floor.
  #[must_use]
  pub fn heat(&self, load: f32) -> Hsla {
    let load = load.clamp(0.0, 1.0);
    if load < 0.002 {
      return self.heat.opacity(0.0);
    }
    self
      .heat
      .opacity(0.06 + (self.heat_top - 0.06) * load.sqrt())
  }

  /// The window's and the page's color with this much of Mica showing. The
  /// page keeps most of its own, for what is read on it.
  #[must_use]
  pub fn over_mica(&self, shown: f32) -> (Hsla, Hsla) {
    let shown = shown.clamp(0.0, 1.0);
    let page = if self.dark { 0.62 } else { 0.68 };
    (
      self.base.opacity(1.0 - shown),
      self.page.opacity(lithe::lerp(1.0, page, shown)),
    )
  }

  #[must_use]
  pub fn bars(&self) -> ScrollbarStyle {
    if self.dark {
      return ScrollbarStyle::default();
    }
    ScrollbarStyle {
      thumb: gpui::black().opacity(0.28),
      thumb_hover: gpui::black().opacity(0.42),
      thumb_active: gpui::black().opacity(0.52),
      ..ScrollbarStyle::default()
    }
  }

  #[must_use]
  pub fn search(&self) -> TextFieldStyle {
    TextFieldStyle {
      text: self.text,
      placeholder: self.faint,
      selection: self.accent.opacity(0.35),
      caret: self.accent,
      font: gpui::font(FONT),
      font_size: 13.0,
      line_height: 18.0,
      min_lines: 1,
      max_lines: 1,
      padding_x: 0.0,
      padding_y: 5.0,
      scrollbar: self.bars(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn text_reads_on_every_surface() {
    for t in [Theme::dark(), Theme::light()] {
      for surface in [t.base, t.page, t.raised] {
        assert!(lithe::contrast(t.text, surface) >= 7.0);
        assert!(lithe::contrast(t.dim, surface) >= 4.5);
      }
      let hottest = lithe::mix(t.page, Hsla { a: 1.0, ..t.heat }, t.heat_top);
      assert!(
        lithe::contrast(t.text, hottest) >= 4.5,
        "{}",
        lithe::contrast(t.text, hottest)
      );
      assert!(lithe::contrast(t.on_danger, t.danger) >= 3.5);
    }
  }

  #[test]
  fn a_row_under_the_pointer_stands_out() {
    for t in [Theme::dark(), Theme::light()] {
      let lit = lithe::mix(t.page, Hsla { a: 1.0, ..t.row }, t.row.a);
      let ratio = lithe::contrast(lit, t.page);
      assert!(ratio >= 1.2, "{ratio}");
      assert!(lithe::contrast(t.text, lit) >= 7.0);
    }
  }

  #[test]
  fn heat_rises_with_load() {
    let t = Theme::dark();
    assert!(t.heat(0.0).a.abs() < f32::EPSILON);
    assert!(t.heat(0.1).a < t.heat(0.5).a);
    assert!((t.heat(5.0).a - t.heat_top).abs() < 1e-5);
  }
}
