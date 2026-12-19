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
    }
  }

  /// A photo that stands still is a file already.
  fn can_save(&self) -> bool {
    let kind = self.shown().map(|s| s.facts.kind);
    self.state == State::Shown && kind.is_some_and(|k| k != Kind::Photo)
  }
}

impl MenuHost for Viewer {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    self.act(act, cx);
    false
  }
}
