//! What Shutter remembers between runs (`settings.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::doc::{Style, Tool};
use crate::geom::Rect;

/// Where captures are kept.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Folder {
  /// `Pictures\Shutter`.
  #[default]
  Pictures,
  /// The system's temporary folder (`%TEMP%\Shutter`); cleared by age.
  Temporary,
  Custom(PathBuf),
}

/// How long captures are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
  #[default]
  Forever,
  Days(u32),
}

/// The language Shutter speaks: the system's, or one chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
  #[default]
  System,
  English,
  Russian,
}

/// The keys that take a picture from anywhere, in gpui's keymap syntax
/// (`ctrl-printscreen`); empty: none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
  /// Open the overlay to frame something.
  pub frame: String,
  /// Take the screen under the pointer at once.
  pub screen: String,
  /// Take the last frame again at once.
  pub again: String,
  /// Record something, and stop.
  pub record: String,
}

impl Default for Shortcuts {
  fn default() -> Self {
    Self {
      frame: "printscreen".into(),
      screen: "ctrl-printscreen".into(),
      again: "shift-printscreen".into(),
      record: "ctrl-shift-printscreen".into(),
    }
  }
}

impl Shortcuts {
  #[must_use]
  pub fn all(&self) -> [&str; 4] {
    [&self.frame, &self.screen, &self.again, &self.record]
  }

  pub fn all_mut(&mut self) -> [&mut String; 4] {
    [
      &mut self.frame,
      &mut self.screen,
      &mut self.again,
      &mut self.record,
    ]
  }

  /// None at all.
  #[must_use]
  pub fn none() -> Self {
    Self {
      frame: String::new(),
      screen: String::new(),
      again: String::new(),
      record: String::new(),
    }
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
  #[default]
  Png,
  Jpeg,
}

impl Format {
  #[must_use]
  pub fn ext(self) -> &'static str {
    match self {
      Format::Png => "png",
      Format::Jpeg => "jpg",
    }
  }

  /// What a file's name asks for, if it is one we write.
  #[must_use]
  pub fn of(path: &Path) -> Option<Self> {
    let end = path.extension()?.to_str()?.to_ascii_lowercase();
    match end.as_str() {
      "png" => Some(Format::Png),
      "jpg" | "jpeg" => Some(Format::Jpeg),
      _ => None,
    }
  }
}

/// What releasing the mouse on a frame does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum After {
  /// Copy and save at once, keep the frame up to draw on (the default).
  #[default]
  Edit,
  /// Copy, save and close: the quickest shot.
  Close,
}

/// How the screen is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Film {
  /// Pictures a second.
  pub fps: u32,
  /// With the pointer.
  pub pointer: bool,
  /// With what the computer plays, and what the microphone hears: as it was
  /// left the last time.
  pub sound: bool,
  pub microphone: bool,
}

impl Default for Film {
  fn default() -> Self {
    Self {
      fps: 30,
      pointer: true,
      sound: true,
      microphone: false,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
  clippy::struct_excessive_bools,
  reason = "independent switches in the settings panel"
)]
pub struct Settings {
  pub folder: Folder,
  pub keep: Keep,
  pub format: Format,
  pub after: After,
  /// Put the cursor into new captures as an object.
  pub cursor_in_shots: bool,
  /// Show the pixel loupe next to the pointer.
  pub loupe: bool,
  /// Snap edges while drawing and moving without holding Ctrl (Ctrl then
  /// turns it off). Off: snapping is what Ctrl does.
  pub snap_always: bool,
  /// Take Print Screen from Windows (and its Snipping Tool). Kept to read
  /// older files: off there means no shortcuts (see [`Settings::load`]).
  pub hotkey: bool,
  pub shortcuts: Shortcuts,
  /// Each tool's current style.
  pub styles: BTreeMap<Tool, Style>,
  /// Saved styles per tool, in the order they were saved.
  pub presets: BTreeMap<Tool, Vec<Style>>,
  pub film: Film,
  /// The last frame taken, for "capture the same area again".
  pub last_frame: Option<Rect>,
  /// The first-run hint was shown.
  pub welcomed: bool,
  pub language: Language,
}

impl Default for Settings {
  fn default() -> Self {
    Self {
      folder: Folder::default(),
      keep: Keep::default(),
      format: Format::default(),
      after: After::default(),
      cursor_in_shots: false,
      loupe: true,
      snap_always: false,
      hotkey: true,
      shortcuts: Shortcuts::default(),
      styles: BTreeMap::new(),
      presets: BTreeMap::new(),
      film: Film::default(),
      last_frame: None,
      welcomed: false,
      language: Language::System,
    }
  }
}

/// Presets kept per tool at most.
pub const MAX_PRESETS: usize = 6;

impl Settings {
  /// The current style of a tool.
  #[must_use]
  pub fn style(&self, tool: Tool) -> Style {
    self
      .styles
      .get(&tool)
      .cloned()
      .unwrap_or_else(|| tool.default_style())
  }

  pub fn set_style(&mut self, tool: Tool, style: Style) {
    self.styles.insert(tool, style);
  }

  #[must_use]
  pub fn presets(&self, tool: Tool) -> &[Style] {
    self.presets.get(&tool).map_or(&[], Vec::as_slice)
  }

  /// Save a style as a preset (an identical one moves to the end); the
  /// oldest goes when there are too many.
  pub fn save_preset(&mut self, tool: Tool, style: Style) {
    let list = self.presets.entry(tool).or_default();
    list.retain(|s| *s != style);
    list.push(style);
    if list.len() > MAX_PRESETS {
      list.remove(0);
    }
  }

  pub fn remove_preset(&mut self, tool: Tool, index: usize) {
    if let Some(list) = self.presets.get_mut(&tool)
      && index < list.len()
    {
      list.remove(index);
    }
  }

  /// Read from `path`; a missing or unreadable file gives the defaults.
  #[must_use]
  pub fn load(path: &Path) -> Settings {
    std::fs::read(path)
      .ok()
      .and_then(|b| Self::from_json(&b))
      .unwrap_or_default()
  }

  /// Parse a settings file. The old "Use the Print Screen key" switch, off,
  /// becomes no shortcuts.
  #[must_use]
  pub fn from_json(bytes: &[u8]) -> Option<Settings> {
    let mut s: Settings = serde_json::from_slice(bytes).ok()?;
    if !s.hotkey {
      s.hotkey = true;
      s.shortcuts = Shortcuts::none();
    }
    Some(s)
  }

  /// Write to `path` (through a temporary file, so a crash never leaves half a file).
  ///
  /// # Errors
  /// When the folder can't be created or the file can't be written.
  pub fn save(&self, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
      std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, path)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn settings_round_trip_with_tool_keys() {
    let mut s = Settings::default();
    let mut st = Tool::Arrow.default_style();
    st.width = 9.0;
    s.set_style(Tool::Arrow, st.clone());
    for i in 0..8 {
      s.save_preset(
        Tool::Text,
        Style {
          font_size: 10.0 + i as f32,
          ..Style::default()
        },
      );
    }
    s.save_preset(
      Tool::Text,
      Style {
        font_size: 12.0,
        ..Style::default()
      },
    );
    s.folder = Folder::Custom("C:/shots".into());
    let json = serde_json::to_string(&s).expect("serialises");
    let back: Settings = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, s);
    assert_eq!(back.style(Tool::Arrow).width, 9.0);
    assert_eq!(back.style(Tool::Rect), Tool::Rect.default_style());
    let sizes: Vec<f32> = back
      .presets(Tool::Text)
      .iter()
      .map(|p| p.font_size)
      .collect();
    assert_eq!(sizes, vec![13.0, 14.0, 15.0, 16.0, 17.0, 12.0]);
  }

  #[test]
  fn print_screen_switched_off_becomes_no_shortcuts() {
    let s = Settings::from_json(br#"{"hotkey": false}"#).expect("parses");
    assert_eq!(s.shortcuts, Shortcuts::none());
    assert!(s.hotkey);
    let s = Settings::from_json(br#"{"loupe": true}"#).expect("parses");
    assert_eq!(s.shortcuts, Shortcuts::default());
  }

  #[test]
  fn unknown_and_missing_fields_fall_back() {
    let s: Settings = serde_json::from_str(r#"{"loupe": false, "future": 1}"#).expect("lenient");
    assert!(!s.loupe);
    assert!(!s.snap_always);
  }
}
