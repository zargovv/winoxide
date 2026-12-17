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

/// The user asked a program to play or to pause. That is shown at once, and
/// taken back if the program doesn't do it.
#[derive(Debug)]
pub struct Guess {
  source: String,
  playing: bool,
  /// What it said last.
  really: bool,
}

impl Guess {
  /// None if it isn't there.
  pub fn toggled(all: &mut [Media], source: &str, last: Option<Self>) -> Option<Self> {
    let it = all.iter_mut().find(|m| m.source == source)?;
    let really = last
      .filter(|g| g.source == source)
      .map_or(it.playing, |g| g.really);
    it.playing = !it.playing;
    Some(Self {
      source: source.into(),
      playing: it.playing,
      really,
    })
  }

  /// Puts it in what is told meanwhile. True once the program says the same,
  /// or is gone.
  pub fn over(&mut self, now: &mut [Media]) -> bool {
    let Some(it) = now.iter_mut().find(|m| m.source == self.source) else {
      return true;
    };
    self.really = it.playing;
    it.playing = self.playing;
    self.really == self.playing
  }

  /// It took too long: as it really is.
  pub fn take_back(self, all: &mut [Media]) {
    if let Some(it) = all.iter_mut().find(|m| m.source == self.source) {
      it.playing = self.really;
    }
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

/// Each where it was before, the new ones last. Of two that can't be told
/// apart, the one that plays.
#[must_use]
pub fn ordered(mut all: Vec<Media>, order: &mut Vec<String>) -> Vec<Media> {
  order.retain(|s| all.iter().any(|m| m.source == *s));
  for m in &all {
    if !order.contains(&m.source) {
      order.push(m.source.clone());
    }
  }
  all.sort_by_key(|m| (order.iter().position(|s| *s == m.source), !m.playing));
  all.dedup_by(|b, a| a.source == b.source);
  all
}

/// Which of it the widget shows: what plays, and for a while what did.
#[derive(Default)]
pub struct Stage {
  source: Option<String>,
  paused: bool,
  /// The user chose it: it stays though something else plays.
  held: bool,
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
    let held = self.held && shown.is_some();
    if let Some(other) = all.iter().find(|m| m.playing && !held) {
      *self = Self {
        source: Some(other.source.clone()),
        ..Self::default()
      };
      return false;
    }
    if shown.is_none() {
      *self = Self::default();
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

  /// The user did something with it: it stays for now, paused or not.
  pub fn hold(&mut self, source: &str) {
    self.held = self.held || self.source.as_deref() == Some(source);
  }

  /// Shows the one so many further on, around the end.
  pub fn turn(&mut self, by: i32, all: &[Media]) {
    let at = all
      .iter()
      .position(|m| Some(&m.source) == self.source.as_ref());
    let Some(at) = at.filter(|_| all.len() > 1) else {
      return;
    };
    let to = (at as i32 + by).rem_euclid(all.len() as i32) as usize;
    *self = Self {
      source: Some(all[to].source.clone()),
      paused: false,
      held: true,
    };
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
  fn what_the_user_turned_to_stays() {
    let mut stage = Stage::default();
    let now = [media("a", true), media("b", false), media("c", true)];
    stage.note(&now);
    let is = |stage: &Stage| stage.of(&now).map(|m| m.source.clone());
    stage.turn(1, &now);
    assert!(stage.note(&now), "paused, so it goes after a while");
    assert_eq!(is(&stage).as_deref(), Some("b"));
    stage.leave();
    stage.note(&now);
    assert_eq!(is(&stage).as_deref(), Some("a"));
    stage.turn(-1, &now);
    assert_eq!(is(&stage).as_deref(), Some("c"), "around the end");
    // Paused from the bar, it can go on from there.
    let paused = [media("a", true), media("c", false)];
    stage.hold("c");
    stage.note(&paused);
    assert_eq!(stage.of(&paused).map(|m| &*m.source), Some("c"));
  }

  #[test]
  fn a_press_is_seen_at_once_and_taken_back_if_nothing_comes_of_it() {
    let mut all = [media("a", true), media("b", true)];
    let mut guess = Guess::toggled(&mut all, "a", None).expect("it is there");
    assert!(!all[0].playing && all[1].playing);
    // Something else is told before it has paused.
    let mut now = [media("a", true), media("b", false)];
    assert!(!guess.over(&mut now));
    assert!(!now[0].playing, "it doesn't go back and forth");
    assert!(guess.over(&mut [media("a", false)]), "done");
    let mut guess = Guess::toggled(&mut all, "b", None).expect("it is there");
    guess.over(&mut [media("b", true)]);
    guess.take_back(&mut all);
    assert!(all[1].playing);
    let twice = Guess::toggled(&mut all, "b", None);
    let twice = Guess::toggled(&mut all, "b", twice).expect("it is there");
    assert!(all[1].playing && twice.really);
    assert!(Guess::toggled(&mut all, "c", None).is_none());
  }

  #[test]
  fn places_are_kept() {
    let mut order = Vec::new();
    let keys = |all: &[Media]| all.iter().map(|m| m.source.clone()).collect::<Vec<_>>();
    let first = ordered(vec![media("a", true), media("b", true)], &mut order);
    assert_eq!(keys(&first), ["a", "b"]);
    let twice = vec![
      media("c", true),
      media("b", false),
      media("b", true),
      media("a", true),
    ];
    let next = ordered(twice, &mut order);
    assert_eq!(keys(&next), ["a", "b", "c"]);
    assert!(next[1].playing, "of two with one name, the one that plays");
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
