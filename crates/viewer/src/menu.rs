//! What can be done with the file that is shown, by the menu and by keys.

use files_core::job::Job;
use gpui::{ClipboardItem, Context, Pixels, Point, Window};
use look::{Contents, Mark, MenuHost, MenuItem, Menus};
use viewer_core::{Kind, Tell};

use crate::app::{State, Viewer};
use crate::readout::What;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
  /// The picture itself, or a video's that is seen now.
  Copy,
  Save,
  Rotate,
  Play,
  Repeat,
  Screen,
  Recycle,
  Closer,
  CopyFile,
  CopyPath,
  OpenWith,
  Reveal,
  /// On the editor's timeline.
  Edit,
  /// A track of sound heard, or not any more.
  Voice(u8),
}

/// A video's tracks of sound, and which are heard: a bit each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Voices {
  /// The file they are of.
  pub n: u32,
  pub names: Vec<String>,
  pub on: u32,
}

impl Voices {
  /// What a track is called: its number, and its name if it has one.
  #[must_use]
  pub fn name(&self, i: usize) -> String {
    match self.names.get(i).filter(|n| !n.is_empty()) {
      Some(name) => format!("Track {} • {name}", i + 1),
      None => format!("Track {}", i + 1),
    }
  }

  /// Those heard, from the first.
  #[must_use]
  pub fn heard(&self) -> Vec<usize> {
    (0..self.names.len().min(32))
      .filter(|i| self.on & (1 << i) != 0)
      .collect()
  }

  /// What is heard, in words.
  #[must_use]
  pub fn said(&self) -> String {
    match self.heard().as_slice() {
      [one] => {
        let count = self.names.len();
        match self.names.get(*one).filter(|n| !n.is_empty()) {
          Some(name) => format!("Track {} of {count} • {name}", one + 1),
          None => format!("Track {} of {count}", one + 1),
        }
      }
      all => {
        let numbers: Vec<String> = all.iter().map(|i| (i + 1).to_string()).collect();
        format!("Tracks {} together", numbers.join(" + "))
      }
    }
  }

  /// One more heard, or one less; never none.
  pub fn toggle(&mut self, i: usize) {
    let bit = 1u32 << i.min(31);
    if self.on & bit == 0 {
      self.on |= bit;
    } else if self.on != bit {
      self.on &= !bit;
    }
  }

  /// The next track alone.
  pub fn next(&mut self) {
    let count = self.names.len().clamp(1, 32);
    let first = self.heard().first().copied().unwrap_or(0);
    let alone = self.heard().len() == 1;
    let next = if alone { (first + 1) % count } else { first };
    self.on = 1 << next;
  }
}

impl Viewer {
  /// Opens the menu of the file, if there is one.
  pub fn ask(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    if self.path.is_some() {
      let contents = self.offers();
      self.menus.open(at, contents, 0);
      cx.notify();
    }
  }

  fn offers(&self) -> Contents<Do> {
    let there = self.state == State::Shown;
    let kind = self.shown().map(|s| s.facts.kind);
    let video = self.is_video();
    let own = if video {
      let (glyph, label) = if self.clock.playing {
        ("pause", "Pause")
      } else {
        ("play", "Play")
      };
      MenuItem::new(glyph, label, Do::Play).enabled(there)
    } else {
      let turns = there && kind == Some(Kind::Photo);
      MenuItem::new("rotate", "Rotate", Do::Rotate).enabled(turns)
    };
    let (glyph, label) = if self.screen.is_on() {
      ("window-again", "Window")
    } else {
      ("full", "Full screen")
    };
    let strip = vec![
      MenuItem::new("copy", "Copy", Do::Copy).enabled(there),
      own,
      MenuItem::new(glyph, label, Do::Screen),
      MenuItem::new("trash", "Delete", Do::Recycle),
    ];
    let mut rows = Vec::new();
    if video || kind == Some(Kind::Moving) {
      let save = MenuItem::new("pictures", "Save this frame", Do::Save);
      rows.push(save.hint("Ctrl+S").enabled(there));
    }
    let closer = if self.zoom.is_fit() {
      ("closer", "Look closer")
    } else {
      ("farther", "See all of it")
    };
    let closer = MenuItem::new(closer.0, closer.1, Do::Closer).hint("0");
    rows.push(closer.enabled(there));
    if video {
      rows.push(MenuItem {
        mark: Mark::Tick(self.repeat),
        ..MenuItem::new("", "Repeat", Do::Repeat).hint("L")
      });
      rows.push(MenuItem::new("cut", "Edit", Do::Edit));
      if let Some(voices) = self.voices_here() {
        rows.push(voices_row(voices));
      }
    }
    rows.extend([
      MenuItem::new("file", "Copy file", Do::CopyFile).apart(),
      MenuItem::new("link", "Copy as path", Do::CopyPath).hint("Ctrl+Shift+C"),
      MenuItem::new("open", "Open with…", Do::OpenWith)
        .hint("O")
        .apart(),
      MenuItem::new("folder", "Show in Explorer", Do::Reveal).hint("E"),
    ]);
    Contents { strip, rows }
  }

  pub fn act(&mut self, act: Do, cx: &mut Context<Self>) {
    match act {
      Do::Copy if self.state == State::Shown => self.player.tell(Tell::Copy(self.n)),
      Do::Save if self.can_save() => self.player.tell(Tell::Save(self.n)),
      Do::Copy | Do::Save => {}
      Do::Rotate => self.rotate(cx),
      Do::Play => {
        self.toggle_play(cx);
        self.read_out(What::Play, cx);
      }
      Do::Repeat => {
        self.toggle_repeat(cx);
        self.read_out(What::Repeat, cx);
      }
      Do::Screen => self.toggle_full(cx),
      Do::Recycle => self.recycle(cx),
      Do::Closer => {
        self.zoom_toggle(cx);
        self.read_out(What::Zoom, cx);
      }
      Do::CopyFile => {
        if let Some(path) = self.path.clone() {
          let paths = vec![path];
          self.job(Job::Keep { paths, cut: false }, Some("File copied"), cx);
        }
      }
      Do::CopyPath => {
        if let Some(path) = &self.path {
          let text = path.to_string_lossy().into_owned();
          cx.write_to_clipboard(ClipboardItem::new_string(text));
          self.tell("Path copied".into(), cx);
        }
      }
      Do::OpenWith => self.open_with(cx),
      Do::Reveal => self.reveal(),
      Do::Edit => {
        if let Some(path) = self.path.clone() {
          self.home.edit(&[path]);
        }
      }
      Do::Voice(i) => {
        self.voices.toggle(usize::from(i));
        self.hear_voices(cx);
      }
    }
  }

  /// The tracks of sound of the video shown, if it has several.
  fn voices_here(&self) -> Option<&Voices> {
    Some(&self.voices).filter(|v| v.n == self.n && v.names.len() > 1)
  }

  /// The next track of sound, alone.
  pub fn next_voice(&mut self, cx: &mut Context<Self>) {
    if self.voices_here().is_some() {
      self.voices.next();
      self.hear_voices(cx);
    }
  }

  fn hear_voices(&mut self, cx: &mut Context<Self>) {
    self.player.tell(Tell::Voices(self.voices.on));
    self.tell(self.voices.said().into(), cx);
  }

  /// A photo that stands still is a file already.
  fn can_save(&self) -> bool {
    let kind = self.shown().map(|s| s.facts.kind);
    self.state == State::Shown && kind.is_some_and(|k| k != Kind::Photo)
  }
}

/// The tracks of sound, each with a tick, under one row.
fn voices_row(voices: &Voices) -> MenuItem<Do> {
  let tracks = (0..voices.names.len().min(32))
    .map(|i| MenuItem {
      mark: Mark::Tick(voices.on & (1 << i) != 0),
      ..MenuItem::new("", voices.name(i), Do::Voice(i as u8))
    })
    .collect();
  let label = match voices.heard().as_slice() {
    [one] => format!("Sound: track {}", one + 1),
    all => format!("Sound: {} tracks", all.len()),
  };
  MenuItem {
    mark: Mark::Glyph("music"),
    ..MenuItem::leading(label, tracks)
  }
  .hint("A")
}

impl MenuHost for Viewer {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    self.act(act, cx);
    // Tracks are chosen several at a time: the menu stays, showing them.
    if matches!(act, Do::Voice(_)) {
      let now = self.offers();
      if let Some(contents) = self.menus.contents() {
        *contents = now;
      }
      return true;
    }
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn there_is_always_a_track_heard() {
    let mut v = Voices {
      n: 1,
      names: vec!["English".into(), String::new(), "Commentary".into()],
      on: 1,
    };
    v.toggle(0);
    assert_eq!(v.on, 1, "the last one stays");
    v.toggle(2);
    assert_eq!(
      (v.heard(), v.said()),
      (vec![0, 2], "Tracks 1 + 3 together".to_string())
    );
    v.next();
    assert_eq!(v.on, 1, "the first of those, alone");
    v.next();
    assert_eq!(v.said(), "Track 2 of 3");
    v.next();
    v.next();
    assert_eq!(v.said(), "Track 1 of 3 • English");
  }
}
