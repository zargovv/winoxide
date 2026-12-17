//! The ways to write a color down, and which the user wants.

use settings::Settings;

use crate::color::Color;
use crate::names;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
  Hex,
  Rgb,
  Hsl,
  Hsv,
  Cmyk,
  Oklch,
  Name,
}

impl Format {
  pub const ALL: [Self; 7] = [
    Self::Hex,
    Self::Rgb,
    Self::Hsl,
    Self::Hsv,
    Self::Cmyk,
    Self::Oklch,
    Self::Name,
  ];

  pub fn label(self) -> &'static str {
    match self {
      Self::Hex => "HEX",
      Self::Rgb => "RGB",
      Self::Hsl => "HSL",
      Self::Hsv => "HSV",
      Self::Cmyk => "CMYK",
      Self::Oklch => "OKLCH",
      Self::Name => "Name",
    }
  }

  /// In what is remembered.
  fn id(self) -> &'static str {
    match self {
      Self::Hex => "hex",
      Self::Rgb => "rgb",
      Self::Hsl => "hsl",
      Self::Hsv => "hsv",
      Self::Cmyk => "cmyk",
      Self::Oklch => "oklch",
      Self::Name => "name",
    }
  }

  /// How many ways there are to write it.
  pub fn styles(self) -> usize {
    match self {
      Self::Hex => 4,
      Self::Rgb | Self::Hsl => 3,
      Self::Hsv | Self::Cmyk | Self::Oklch | Self::Name => 2,
    }
  }

  /// A color written down. The first style is the usual one.
  pub fn write(self, color: Color, style: usize) -> String {
    let Color { r, g, b } = color;
    let hundred = |v: f32| (v * 100.0).round();
    match self {
      Self::Hex => match style {
        1 => format!("#{r:02x}{g:02x}{b:02x}"),
        2 => format!("{r:02X}{g:02X}{b:02X}"),
        3 => format!("0x{r:02X}{g:02X}{b:02X}"),
        _ => format!("#{r:02X}{g:02X}{b:02X}"),
      },
      Self::Rgb => match style {
        1 => format!("{r}, {g}, {b}"),
        2 => {
          let [r, g, b] = color.parts();
          format!("{r:.3}, {g:.3}, {b:.3}")
        }
        _ => format!("rgb({r}, {g}, {b})"),
      },
      Self::Hsl => {
        let [hue, full, light] = color.hsl();
        let (hue, full, light) = (turn(hue), hundred(full), hundred(light));
        match style {
          1 => format!("{hue}, {full}%, {light}%"),
          2 => format!("hsl({hue}deg {full}% {light}%)"),
          _ => format!("hsl({hue}, {full}%, {light}%)"),
        }
      }
      Self::Hsv => {
        let [hue, full, value] = color.hsv();
        let (hue, full, value) = (turn(hue), hundred(full), hundred(value));
        match style {
          1 => format!("{hue}, {full}%, {value}%"),
          _ => format!("hsv({hue}, {full}%, {value}%)"),
        }
      }
      Self::Cmyk => {
        let [cyan, magenta, yellow, black] = color.cmyk().map(hundred);
        match style {
          1 => format!("{cyan}, {magenta}, {yellow}, {black}"),
          _ => format!("cmyk({cyan}%, {magenta}%, {yellow}%, {black}%)"),
        }
      }
      Self::Oklch => {
        let [light, chroma, hue] = color.oklch();
        let light = light * 100.0;
        match style {
          1 => format!("{light:.1}%, {chroma:.3}, {hue:.1}"),
          _ => format!("oklch({light:.1}% {chroma:.3} {hue:.1})"),
        }
      }
      Self::Name => {
        let name = names::name(color);
        match style {
          1 => name.to_lowercase().replace(' ', "-"),
          _ => name.into(),
        }
      }
    }
  }
}

/// Whole degrees: 359.7 is 0.
fn turn(hue: f32) -> f32 {
  hue.round().rem_euclid(360.0)
}

static SETTINGS: Settings = Settings::new("picker.txt");
const SHOWN: &str = "shown";
const COPIED: &str = "copied";
const KNOWN: &str = "formats-seen";

/// What the user wants to see, and to have copied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
  shown: [bool; Format::ALL.len()],
  styles: [usize; Format::ALL.len()],
  /// What a click copies.
  pub copied: Format,
  /// The list of formats was opened before: nobody has to be told of it.
  pub known: bool,
}

impl Default for Choices {
  fn default() -> Self {
    let shown = Format::ALL.map(|f| matches!(f, Format::Hex | Format::Rgb | Format::Name));
    Self {
      shown,
      styles: [0; Format::ALL.len()],
      copied: Format::Hex,
      known: false,
    }
  }
}

impl Choices {
  pub fn shows(&self, format: Format) -> bool {
    self.shown[format as usize]
  }

  pub fn show(&mut self, format: Format, on: bool) {
    self.shown[format as usize] = on;
  }

  pub fn next_style(&mut self, format: Format) {
    let style = &mut self.styles[format as usize];
    *style = (*style + 1) % format.styles();
  }

  pub fn write(&self, format: Format, color: Color) -> String {
    format.write(color, self.styles[format as usize])
  }

  /// What is written beside the color, from the top.
  pub fn lines(&self) -> impl Iterator<Item = Format> {
    let all = Format::ALL.into_iter();
    all.filter(|f| *f != Format::Name && self.shows(*f))
  }

  fn read(get: impl Fn(&str) -> Option<String>) -> Self {
    let usual = Self::default();
    let named = |id: &str| Format::ALL.into_iter().find(|f| f.id() == id);
    let shown = get(SHOWN).map_or(usual.shown, |list| {
      Format::ALL.map(|f| list.split(',').any(|id| id.trim() == f.id()))
    });
    let style = |f: Format| get(f.id()).and_then(|n| n.parse().ok());
    Self {
      shown,
      styles: Format::ALL.map(|f| style(f).filter(|n| *n < f.styles()).unwrap_or(0)),
      copied: get(COPIED)
        .and_then(|id| named(&id))
        .unwrap_or(usual.copied),
      known: get(KNOWN).is_some_and(|v| v == "on"),
    }
  }

  fn lasting(&self) -> Vec<(&'static str, String)> {
    let shown = Format::ALL.into_iter().filter(|f| self.shows(*f));
    let shown: Vec<_> = shown.map(Format::id).collect();
    let mut all = vec![
      (SHOWN, shown.join(",")),
      (COPIED, self.copied.id().into()),
      (KNOWN, if self.known { "on" } else { "off" }.into()),
    ];
    all.extend(Format::ALL.map(|f| (f.id(), self.styles[f as usize].to_string())));
    all
  }

  /// As they were left. Waits for the disk.
  pub fn load() -> Self {
    Self::read(|name| SETTINGS.get(name))
  }

  /// Remembers them. Waits for the disk.
  ///
  /// # Errors
  /// If they can't be written.
  pub fn save(&self) -> std::io::Result<()> {
    self
      .lasting()
      .into_iter()
      .try_for_each(|(name, value)| SETTINGS.put(name, &value))
  }
}

/// The shortcut, or None if it was never changed. Waits for the disk.
pub fn shortcut() -> Option<String> {
  SETTINGS.get("shortcut")
}

/// # Errors
/// If it can't be written.
pub fn keep_shortcut(keys: &str) -> std::io::Result<()> {
  SETTINGS.put("shortcut", keys)
}

#[cfg(test)]
mod tests {
  use super::*;

  const BLUE: Color = Color::hex(0x4C_A3_FF);

  #[test]
  fn each_is_written_as_it_is_pasted() {
    let usual = Format::ALL.map(|f| f.write(BLUE, 0));
    assert_eq!(usual[0], "#4CA3FF");
    assert_eq!(usual[1], "rgb(76, 163, 255)");
    assert_eq!(usual[2], "hsl(211, 100%, 65%)");
    assert_eq!(usual[3], "hsv(211, 70%, 100%)");
    assert_eq!(usual[4], "cmyk(70%, 36%, 0%, 0%)");
    assert!(usual[5].starts_with("oklch(70."), "{}", usual[5]);
    assert_eq!(Format::Hex.write(BLUE, 1), "#4ca3ff");
    assert_eq!(Format::Hex.write(Color::hex(0x00_0A_00), 3), "0x000A00");
    assert_eq!(Format::Rgb.write(BLUE, 2), "0.298, 0.639, 1.000");
  }

  #[test]
  fn every_style_is_its_own() {
    for format in Format::ALL {
      let mut all: Vec<_> = (0..format.styles())
        .map(|s| format.write(Color::hex(0x98_FB_98), s))
        .collect();
      all.dedup();
      assert_eq!(all.len(), format.styles(), "{all:?}");
    }
  }

  #[test]
  fn a_hue_is_never_360() {
    assert!(turn(359.8).abs() < f32::EPSILON);
  }

  #[test]
  fn what_was_chosen_comes_back() {
    let mut choices = Choices::default();
    choices.show(Format::Rgb, false);
    choices.show(Format::Oklch, true);
    choices.next_style(Format::Hex);
    choices.copied = Format::Hsl;
    choices.known = true;
    let kept = choices.lasting();
    let get = |name: &str| {
      kept
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v.clone())
    };
    assert_eq!(Choices::read(get), choices);
    assert_eq!(Choices::read(|_| None), Choices::default());
    let odd = Choices::read(|n| (n == "hex").then(|| "99".into()));
    assert_eq!(odd, Choices::default(), "a style there isn't");
    let lines: Vec<_> = choices.lines().collect();
    assert_eq!(
      lines,
      [Format::Hex, Format::Oklch],
      "the name has its own place"
    );
  }

  #[test]
  fn styles_go_around() {
    let mut choices = Choices::default();
    for _ in 0..Format::Hex.styles() {
      choices.next_style(Format::Hex);
    }
    assert_eq!(choices, Choices::default());
  }
}
