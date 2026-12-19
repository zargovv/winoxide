//! How the project is written out: the choices, kept between uses, and
//! asking where to.

use std::path::PathBuf;

use editor_core::wire::{Export, Format};
use gpui::{AppContext as _, Context};
use settings::Settings;

use crate::app::{Editor, Exporting};

static SETTINGS: Settings = Settings::new("editor.txt");

/// The heights offered, 0 being as the project's.
pub const HEIGHTS: [u32; 5] = [0, 2160, 1080, 720, 480];
/// The sizes a file may be kept under, in megabytes, 0 being any.
pub const LIMITS: [u64; 6] = [0, 8, 10, 25, 50, 100];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
  pub format: Format,
  pub height: u32,
  /// Megabytes at most, 0 for any.
  pub most: u64,
  pub normalize: bool,
  /// Each track of sound kept as its own, where the format can.
  pub apart: bool,
}

impl Default for Choice {
  fn default() -> Self {
    Self {
      format: Format::Mp4,
      height: 0,
      most: 0,
      normalize: false,
      apart: false,
    }
  }
}

impl Choice {
  /// As chosen the last time. Reads a file: not on the window's thread.
  fn read() -> Self {
    let format = SETTINGS
      .get("format")
      .and_then(|f| Format::ALL.into_iter().find(|a| a.name() == f))
      .unwrap_or_default();
    let number = |name| SETTINGS.get(name).and_then(|v| v.parse().ok());
    Self {
      format,
      height: number("height").map_or(0, |h: u64| u32::try_from(h).unwrap_or(0)),
      most: number("most").unwrap_or(0),
      normalize: SETTINGS.is_on("normalize"),
      apart: SETTINGS.is_on("apart"),
    }
  }

  fn write(self) {
    let _ = SETTINGS.put("format", self.format.name());
    let _ = SETTINGS.put("height", &self.height.to_string());
    let _ = SETTINGS.put("most", &self.most.to_string());
    let _ = SETTINGS.turn("normalize", || self.normalize);
    let _ = SETTINGS.turn("apart", || self.apart);
  }

  #[must_use]
  pub fn height_name(height: u32) -> String {
    match height {
      0 => "As the video".into(),
      2160 => "4K (2160p)".into(),
      h => format!("{h}p"),
    }
  }

  #[must_use]
  pub fn limit_name(most: u64) -> String {
    if most == 0 {
      "Any size".into()
    } else {
      format!("Under {most} MB")
    }
  }
}

impl Editor {
  /// Reads the choices of the last time, once they are there.
  pub fn remember(cx: &mut Context<Self>) {
    let read = cx.background_spawn(async { Choice::read() });
    cx.spawn(async move |this, cx| {
      let choice = read.await;
      let _ = this.update(cx, |this, cx| {
        this.choice = choice;
        cx.notify();
      });
    })
    .detach();
  }

  pub fn choose(&mut self, how: impl FnOnce(&mut Choice), cx: &mut Context<Self>) {
    how(&mut self.choice);
    let choice = self.choice;
    cx.background_spawn(async move { choice.write() }).detach();
    cx.notify();
  }

  /// Asks where to, then writes.
  pub fn export(&mut self, cx: &mut Context<Self>) {
    if self.is_busy() {
      return;
    }
    if self.project.length() == 0 {
      self.say("Add a video or a song first", cx);
      return;
    }
    let first = self
      .project
      .tracks
      .iter()
      .flat_map(|t| &t.clips)
      .min_by_key(|c| c.start)
      .and_then(|c| self.project.source(c.source));
    let (dir, stem) = first.map_or((PathBuf::new(), "Edited".to_string()), |s| {
      let stem = s.path.file_stem().map(|n| n.to_string_lossy().into_owned());
      let dir = s.path.parent().map(PathBuf::from).unwrap_or_default();
      (dir, format!("{} edited", stem.unwrap_or_default()))
    });
    let choice = self.choice;
    let name = format!("{stem}.{}", choice.format.extension());
    let wanted = plugin::pick::Wanted::Save { name };
    self.ask_explorer("Export", wanted, dir, cx, move |this, files, cx| {
      if let Some(to) = files.into_iter().next() {
        this.write(to, choice, cx);
      }
    });
  }

  pub fn write(&mut self, to: PathBuf, choice: Choice, cx: &mut Context<Self>) {
    self.exporting = Exporting::Busy(0.0);
    let project = self.project.clone();
    self.tell(editor_core::wire::Tell::Project(project));
    self.tell(editor_core::wire::Tell::Export(Export {
      to,
      format: choice.format,
      height: choice.height,
      bitrate: 0,
      most: choice.most << 20,
      normalize: choice.normalize,
      apart: choice.apart,
    }));
    cx.notify();
  }

  pub fn cancel_export(&mut self, cx: &mut Context<Self>) {
    if self.is_busy() {
      self.tell(editor_core::wire::Tell::Cancel);
    }
    cx.notify();
  }
}
