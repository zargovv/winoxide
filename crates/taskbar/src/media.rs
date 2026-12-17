//! What plays, as the programs tell Windows about it: which of it the bar
//! shows, and to which app it belongs.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

/// A cover, square.
#[derive(Debug, PartialEq, Eq)]
pub struct Cover {
  pub side: u32,
  /// Blue, green, red, alpha.
  pub bgra: Vec<u8>,
}

/// What one program plays, or has paused.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
  /// What its program calls itself for Windows.
  pub source: String,
  pub title: String,
  pub artist: String,
  pub playing: bool,
  /// What can be asked of it.
  pub can: Can,
  pub cover: Option<Arc<Cover>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Can {
  pub previous: bool,
  pub toggle: bool,
  pub next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
  Previous,
  Toggle,
  Next,
}

impl Media {
  /// Changes with the track, not with how it plays.
  #[must_use]
  pub fn track(&self) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&self.source, &self.title, &self.artist).hash(&mut hasher);
    hasher.finish()
  }

  /// In one line.
  #[must_use]
  pub fn line(&self) -> String {
    if self.artist.is_empty() {
      return self.title.clone();
    }
    format!("{}  ·  {}", self.title, self.artist)
  }
}

fn stem(name: &str) -> String {
  let file = name.rsplit(['\\', '/']).next().unwrap_or_default();
  let file = file.to_lowercase();
  file.strip_suffix(".exe").unwrap_or(&file).into()
}

/// Whether what `source` plays is that app's. Programs call themselves by the
/// id their windows have, or by their file.
#[must_use]
pub fn belongs(source: &str, app: &str, program: &str) -> bool {
  if source.is_empty() {
    return false;
  }
  if source.eq_ignore_ascii_case(app) {
    return true;
  }
  // Apps from the Store have a full id. A page installed as an app runs in
  // the browser's program, and isn't the browser.
  if source.contains('!') {
    return false;
  }
  let name = stem(source);
  name == stem(app) || !app.contains("._crx_") && name == stem(program)
}

/// Which of it the widget shows: what plays, and for a while what did.
#[derive(Default)]
pub struct Stage {
  source: Option<String>,
  paused: bool,
}

impl Stage {
  /// Takes over what there is now. True if what is shown was just paused: it
  /// goes after a while.
  pub fn note(&mut self, all: &[Media]) -> bool {
    let shown = all.iter().find(|m| Some(&m.source) == self.source.as_ref());
    if shown.is_some_and(|m| m.playing) {
      self.paused = false;
      return false;
    }
    if let Some(other) = all.iter().find(|m| m.playing) {
      self.source = Some(other.source.clone());
      self.paused = false;
      return false;
    }
    if shown.is_none() {
      self.source = None;
      return false;
    }
    !std::mem::replace(&mut self.paused, true)
  }

  /// It was paused long enough.
  pub fn leave(&mut self) {
    if self.paused {
      *self = Self::default();
    }
  }

  #[must_use]
  pub fn of<'a>(&self, all: &'a [Media]) -> Option<&'a Media> {
    let source = self.source.as_ref()?;
    all.iter().find(|m| m.source == *source)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn media(source: &str, playing: bool) -> Media {
    Media {
      source: source.into(),
      title: "Title".into(),
      playing,
      ..Media::default()
    }
  }

  #[test]
  fn what_plays_is_found_by_the_apps_id_or_its_file() {
    let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
    assert!(belongs("Chrome", "Chrome", chrome));
    assert!(belongs(
      "Spotify.exe",
      r"C:\x\Spotify.exe",
      r"C:\x\Spotify.exe"
    ));
    assert!(belongs("MSEdge", r"C:\x\msedge.exe", r"C:\x\msedge.exe"));
    assert!(belongs("vlc.exe", "VideoLAN.Player", r"C:\x\VLC.exe"));
    assert!(!belongs("Chrome", "Chrome._crx_abc", chrome));
    assert!(belongs("Chrome._crx_abc", "Chrome._crx_abc", chrome));
    assert!(!belongs("Music_1!App", "Video_1!App", r"C:\x\app.exe"));
    assert!(!belongs("", "", ""));
  }

  #[test]
  fn the_widget_stays_with_what_it_shows_while_that_plays() {
    let mut stage = Stage::default();
    assert!(!stage.note(&[media("a", false)]));
    assert!(
      stage.of(&[media("a", false)]).is_none(),
      "nobody asked for it"
    );
    let both = [media("a", true), media("b", true)];
    stage.note(&both[1..]);
    stage.note(&both);
    assert_eq!(stage.of(&both).map(|m| &*m.source), Some("b"));
  }

  #[test]
  fn a_pause_is_told_once_and_then_it_goes() {
    let mut stage = Stage::default();
    stage.note(&[media("a", true)]);
    let paused = [media("a", false)];
    assert!(stage.note(&paused));
    assert!(!stage.note(&paused), "the time doesn't start anew");
    assert!(stage.of(&paused).is_some());
    stage.leave();
    assert!(stage.of(&paused).is_none());
    stage.note(&[media("a", true)]);
    stage.leave();
    assert!(stage.of(&[media("a", true)]).is_some(), "it plays again");
    stage.note(&[]);
    assert!(stage.of(&[media("a", true)]).is_none());
  }
}
