//! A color, and the numbers others describe it with.

/// As the screen shows it: sRGB, 8 bits each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
  pub r: u8,
  pub g: u8,
  pub b: u8,
}

impl Color {
  pub const fn hex(hex: u32) -> Self {
    Self {
      r: (hex >> 16) as u8,
      g: (hex >> 8) as u8,
      b: hex as u8,
    }
  }

  pub fn of_bgra(p: [u8; 4]) -> Self {
    Self {
      r: p[2],
      g: p[1],
      b: p[0],
    }
  }

  pub fn paint(self) -> gpui::Hsla {
    let [r, g, b] = self.parts();
    gpui::Rgba { r, g, b, a: 1.0 }.into()
  }

  /// Red, green and blue from 0 to 1.
  pub fn parts(self) -> [f32; 3] {
    [self.r, self.g, self.b].map(|v| f32::from(v) / 255.0)
  }

  /// The hue in degrees, the strongest part and the weakest.
  fn hue(self) -> (f32, f32, f32) {
    let [r, g, b] = self.parts();
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    let span = top - low;
    let hue = if span <= 0.0 {
      0.0
    } else if self.r >= self.g && self.r >= self.b {
      (g - b) / span
    } else if self.g >= self.b {
      (b - r) / span + 2.0
    } else {
      (r - g) / span + 4.0
    };
    ((hue * 60.0).rem_euclid(360.0), top, low)
  }

  /// Hue in degrees, saturation and lightness from 0 to 1.
  pub fn hsl(self) -> [f32; 3] {
    let (hue, top, low) = self.hue();
    let light = f32::midpoint(top, low);
    let room = 1.0 - (2.0 * light - 1.0).abs();
    let full = if top > low { (top - low) / room } else { 0.0 };
    [hue, full, light]
  }

  /// Hue in degrees, saturation and value from 0 to 1.
  pub fn hsv(self) -> [f32; 3] {
    let (hue, top, low) = self.hue();
    let full = if top > 0.0 { (top - low) / top } else { 0.0 };
    [hue, full, top]
  }

  /// Cyan, magenta, yellow and black from 0 to 1, without any ink's profile.
  pub fn cmyk(self) -> [f32; 4] {
    let parts = self.parts();
    let top = parts.into_iter().fold(0.0, f32::max);
    if top <= 0.0 {
      return [0.0, 0.0, 0.0, 1.0];
    }
    let [cyan, magenta, yellow] = parts.map(|v| (top - v) / top);
    [cyan, magenta, yellow, 1.0 - top]
  }

  /// Oklab: how light, how red or green, how yellow or blue. Equal steps look
  /// equal (Björn Ottosson, 2020).
  pub fn oklab(self) -> [f32; 3] {
    let line = self.parts().map(|v| {
      if v <= 0.04045 {
        v / 12.92
      } else {
        ((v + 0.055) / 1.055).powf(2.4)
      }
    });
    let sum = |by: [f32; 3], of: [f32; 3]| by.iter().zip(of).map(|(k, v)| k * v).sum::<f32>();
    let cones = [
      sum([0.412_221_46, 0.536_332_55, 0.051_445_995], line).cbrt(),
      sum([0.211_903_5, 0.680_699_5, 0.107_396_96], line).cbrt(),
      sum([0.088_302_46, 0.281_718_85, 0.629_978_7], line).cbrt(),
    ];
    [
      sum([0.210_454_26, 0.793_617_8, -0.004_072_047], cones),
      sum([1.977_998_5, -2.428_592_2, 0.450_593_7], cones),
      sum([0.025_904_037, 0.782_771_77, -0.808_675_77], cones),
    ]
  }

  /// Oklab around: lightness, chroma, and hue in degrees.
  pub fn oklch(self) -> [f32; 3] {
    let [light, green, blue] = self.oklab();
    let chroma = green.hypot(blue);
    let hue = if chroma < 0.000_5 {
      0.0
    } else {
      blue.atan2(green).to_degrees().rem_euclid(360.0)
    };
    [light, chroma, hue]
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn near<const N: usize>(got: [f32; N], want: [f32; N], by: f32) {
    let close = got.iter().zip(want).all(|(g, w)| (g - w).abs() <= by);
    assert!(close, "{got:?}, not {want:?}");
  }

  #[test]
  fn numbers_are_those_others_give() {
    let blue = Color::hex(0x4CA3FF);
    near(blue.hsl(), [210.8, 1.0, 0.649], 0.1);
    near(blue.hsv(), [210.8, 0.702, 1.0], 0.1);
    near(blue.cmyk(), [0.702, 0.361, 0.0, 0.0], 0.001);
    near(Color::hex(0xFF0000).oklch(), [0.628, 0.2577, 29.23], 0.01);
    near(Color::hex(0xFFFFFF).oklab(), [1.0, 0.0, 0.0], 0.001);
  }

  #[test]
  fn grays_have_no_hue_and_black_is_only_black() {
    for gray in [0x00_0000, 0x80_8080, 0xFF_FFFF].map(Color::hex) {
      near([gray.hsl()[0], gray.hsl()[1]], [0.0, 0.0], 0.0);
      assert!(gray.oklch()[2].abs() < f32::EPSILON);
    }
    near(Color::hex(0).cmyk(), [0.0, 0.0, 0.0, 1.0], 0.0);
  }
}
