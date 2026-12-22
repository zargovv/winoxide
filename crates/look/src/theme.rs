//! Colors. Dark and light are designed apart; heat is one blue in both.

use gpui::{Hsla, WindowAppearance, rgb, rgba};
use lithe::{ScrollbarStyle, ShortcutStyle, SliderStyle, TextFieldStyle};

pub const FONT: &str = "Segoe UI";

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
  /// Something asks for the user: never what is selected or in front.
  pub calls: Hsla,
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
      calls: c(0xFFB02E),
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
      calls: c(0xD97706),
      shadow: ca(0x00000030),
      dark: false,
    }
  }

  #[must_use]
  pub fn is_dark(&self) -> bool {
    self.dark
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

  /// The window's and the page's color, over Mica where there is any. They
  /// never change: Windows itself fades Mica to a flat gray in a window that
  /// loses the focus, and the page has to stand out from that too.
  #[must_use]
  pub fn over_mica(&self) -> (Hsla, Hsla) {
    if !lithe::platform::has_mica() {
      return (self.base, self.page);
    }
    let page = if self.dark {
      c(0x2E3138).opacity(0.5)
    } else {
      self.page.opacity(0.68)
    };
    (self.base.opacity(0.0), page)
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
  pub fn slider(&self) -> SliderStyle {
    SliderStyle {
      track: self.text.opacity(0.14),
      fill: self.accent,
      knob: self.text,
      line: 4.0,
      rests: 8.0,
      held: 14.0,
      reach: 24.0,
    }
  }

  #[must_use]
  pub fn shortcut(&self) -> ShortcutStyle {
    ShortcutStyle {
      height: 28.0,
      radius: 7.0,
      font_size: 12.0,
      field: self.field,
      field_hover: self.hover.blend(self.field),
      field_recording: self.field,
      ring: self.accent,
      keycap: self.text.opacity(0.14),
      keycap_text: self.text,
      dim: self.dim,
      refuse: self.danger,
      warn: self.accent,
      hint: self.raised,
      hint_text: self.dim,
      hint_shadow: vec![crate::menu::shadow(self.shadow, 0.5)],
      hint_at_end: true,
    }
  }

  /// What is written on the accent.
  #[must_use]
  pub fn on_accent(&self) -> Hsla {
    if lithe::luminance(self.accent) > 0.2 {
      gpui::black().opacity(0.88)
    } else {
      gpui::white()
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
      // It would run across the only line there is.
      scrollbar: ScrollbarStyle {
        thickness: 0.0,
        thickness_hover: 0.0,
        thickness_active: 0.0,
        inset: 0.0,
        reveal_distance: 0.0,
        ..self.bars()
      },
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
