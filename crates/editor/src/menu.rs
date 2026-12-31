//! What can be done by the menus and by keys: to clips, and to the export.

use editor_core::wire::{Format, Quality};
use editor_core::{Clip, Place, SECOND, Us};
use gpui::{Context, KeyDownEvent, Pixels, Point, Window};
use look::{AskHost as _, Contents, Mark, MenuHost, MenuItem, Menus, Pressed, Reply};

use crate::app::Editor;
use crate::export::{Choice, HEIGHTS, LIMITS};

/// The volumes a clip can be set to, in decibels.
const GAINS: [f32; 7] = [12.0, 6.0, 3.0, 0.0, -3.0, -6.0, -12.0];
/// The fades a clip can have, in tenths of a second.
const FADES: [i64; 5] = [0, 5, 10, 20, 40];
/// A frame, for the arrow keys.
const FRAME: Us = SECOND / 30;
/// The shapes a project's frame can be given.
const SHAPES: [(&str, Option<(u32, u32)>); 5] = [
  ("As the first video", None),
  ("Wide, 16:9", Some((16, 9))),
  ("Tall, 9:16", Some((9, 16))),
  ("Square, 1:1", Some((1, 1))),
  ("Classic, 4:3", Some((4, 3))),
];

/// Where in the frame a picture can be put at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
  Fill,
  Whole,
  Corner,
  Usual,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
  Split,
  Delete,
  Ripple,
  Normalize,
  Gain(f32),
  FadeIn(Us),
  FadeOut(Us),
  Unlink,
  Put(Put),
  Words,
  Shape(Option<(u32, u32)>),
  Format(Format),
  Height(u32),
  Quality(Quality),
  Most(u64),
  Loudness,
  Apart(bool),
  Export,
  Reveal,
  Open,
  Save,
  SaveAs,
  New,
  ShowProject,
}

/// A row that leads to more.
fn leads(glyph: &'static str, label: String, more: Vec<MenuItem<Do>>) -> MenuItem<Do> {
  MenuItem {
    mark: Mark::Glyph(glyph),
    ..MenuItem::leading(label, more)
  }
}

fn gain_name(g: f32) -> String {
  if g == 0.0 {
    "As it is".into()
  } else {
    format!("{g:+} dB")
  }
}

fn fade_name(tenths: i64) -> String {
  if tenths == 0 {
    "None".into()
  } else {
    format!("{:.1} s", tenths as f32 / 10.0)
  }
}

impl Editor {
  /// The menu of the chosen clips, at the hand.
  pub fn clip_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let ids = self.targets();
    let first: Option<Clip> = ids
      .first()
      .and_then(|id| self.project.clip(*id))
      .map(|(_, c)| c.clone());
    let some = first.is_some();
    let strip = vec![
      MenuItem::new("cut", "Split", Do::Split).enabled(self.project.length() > 0),
      MenuItem::new("trash", "Delete", Do::Delete).enabled(some),
      MenuItem::new("level", "Usual loudness", Do::Normalize).enabled(some),
    ];
    let sounds = self.project.sounds(&ids);
    let gain = sounds
      .first()
      .and_then(|id| self.project.clip(*id))
      .map_or(0.0, |(_, c)| c.gain);
    let volume = GAINS
      .iter()
      .map(|g| MenuItem {
        mark: Mark::Tick((gain - g).abs() < 0.05),
        ..MenuItem::new("", gain_name(*g), Do::Gain(*g))
      })
      .collect();
    let fades = |of: Option<Us>, make: fn(Us) -> Do| -> Vec<MenuItem<Do>> {
      FADES
        .iter()
        .map(|t| {
          let us = t * SECOND / 10;
          MenuItem {
            mark: Mark::Tick(of == Some(us)),
            ..MenuItem::new("", fade_name(*t), make(us))
          }
        })
        .collect()
    };
    let linked = first.as_ref().is_some_and(|c| c.link.is_some());
    let is_title = first.as_ref().is_some_and(|c| c.title.is_some());
    let place = if is_title {
      MenuItem::new("text", "Change the words", Do::Words)
        .hint("Enter")
        .apart()
    } else {
      let ways = [
        ("Fill the frame", Put::Fill),
        ("Show all of it", Put::Whole),
        ("Small, in the corner", Put::Corner),
        ("As it was", Put::Usual),
      ];
      let ways = ways.map(|(name, to)| MenuItem::new("", name, Do::Put(to)));
      leads("large", "Place in the frame".into(), ways.into())
        .enabled(!self.pictures(&ids).is_empty())
        .apart()
    };
    let rows = vec![
      MenuItem::new("trash", "Delete and close the gap", Do::Ripple)
        .hint("Shift+Del")
        .enabled(some),
      leads(
        "speaker",
        format!("Volume: {}", gain_name((gain * 10.0).round() / 10.0)),
        volume,
      )
      .enabled(!sounds.is_empty())
      .apart(),
      place,
      leads(
        "fade",
        "Fade in".into(),
        fades(first.as_ref().map(|c| c.fade_in), Do::FadeIn),
      )
      .enabled(some),
      leads(
        "fade",
        "Fade out".into(),
        fades(first.as_ref().map(|c| c.fade_out), Do::FadeOut),
      )
      .enabled(some),
      MenuItem::new("unlink", "Unlink picture and sound", Do::Unlink)
        .enabled(linked)
        .apart(),
    ];
    self.menus.open(at, Contents { strip, rows }, 0);
    cx.notify();
  }

  /// What can be done with the project as a whole, under its name.
  pub fn project_menu(&mut self, cx: &mut Context<Self>) {
    let now = self.project.shape;
    let named = SHAPES.iter().find(|(_, s)| *s == now);
    let label = named.map_or("its own", |(n, _)| *n);
    let shapes = SHAPES
      .iter()
      .map(|(name, shape)| MenuItem {
        mark: Mark::Tick(*shape == now),
        ..MenuItem::new("", *name, Do::Shape(*shape))
      })
      .collect();
    let mut rows = vec![
      MenuItem::new("open", "Open…", Do::Open).hint("Ctrl+O"),
      MenuItem::new("save", "Save", Do::Save).hint("Ctrl+S"),
      MenuItem::new("save", "Save as…", Do::SaveAs).hint("Ctrl+Shift+S"),
      MenuItem::new("plus", "New project", Do::New)
        .hint("Ctrl+N")
        .apart(),
      leads("large", format!("Shape: {}", label.to_lowercase()), shapes).apart(),
    ];
    if self.kept.file.is_some() {
      rows.push(MenuItem::new("folder", "Show in Explorer", Do::ShowProject));
    }
    let contents = Contents {
      strip: Vec::new(),
      rows,
    };
    let name = self.name_cell.get();
    self.menus.open_beside(name, lithe::Line::Start, contents);
    cx.notify();
  }

  /// The export's choices, then Export itself.
  pub fn export_menu(&mut self, cx: &mut Context<Self>) {
    let contents = self.export_contents();
    let button = self.export_cell.get();
    self
      .menus
      .open_beside(button, lithe::Line::Center, contents);
    cx.notify();
  }

  fn export_contents(&self) -> Contents<Do> {
    let c = self.choice;
    let tick = |on: bool, label: String, act: Do| MenuItem {
      mark: Mark::Tick(on),
      ..MenuItem::new("", label, act)
    };
    let formats = Format::ALL
      .into_iter()
      .map(|f| tick(c.format == f, f.name().into(), Do::Format(f)))
      .collect();
    let heights = HEIGHTS
      .into_iter()
      .map(|h| tick(c.height == h, Choice::height_name(h), Do::Height(h)))
      .collect();
    let limits = LIMITS
      .into_iter()
      .map(|m| tick(c.most == m, Choice::limit_name(m), Do::Most(m)))
      .collect();
    let mut rows = vec![leads(
      "file",
      format!("Format: {}", c.format.name()),
      formats,
    )];
    if c.format.has_video() {
      rows.push(leads(
        "videos",
        format!("Size: {}", Choice::height_name(c.height)),
        heights,
      ));
      rows.push(self.quality_row());
      rows.push(leads("disk", Choice::limit_name(c.most), limits));
    }
    if editor_core::plan::holds_tracks(c.format) && self.sound_tracks() > 1 {
      let ways = vec![
        tick(!c.apart, "Mixed into one".into(), Do::Apart(false)),
        tick(c.apart, "Each as its own track".into(), Do::Apart(true)),
      ];
      let now = if c.apart { "each its own" } else { "mixed" };
      rows.push(leads("music", format!("Sound tracks: {now}"), ways));
    }
    rows.push(tick(
      c.normalize,
      "Usual loudness for all of it".into(),
      Do::Loudness,
    ));
    if let crate::app::Exporting::Done(path) = &self.exporting {
      let name = crate::app::file_name(path);
      rows.push(MenuItem::new("folder", format!("Show {name}"), Do::Reveal).apart());
    }
    let strip = vec![MenuItem::new("export", "Export…", Do::Export)];
    Contents { strip, rows }
  }

  /// How good the picture gets, with how large that makes the file. Under a
  /// limit it is as good as fits.
  fn quality_row(&self) -> MenuItem<Do> {
    let c = self.choice;
    if c.most > 0 {
      let label = "Quality: as good as fits".into();
      return leads("star", label, Vec::new()).enabled(false);
    }
    let ways = Quality::ALL.map(|q| MenuItem {
      mark: Mark::Tick(c.quality == q),
      ..MenuItem::new("", q.name(), Do::Quality(q)).hint(self.size_in(q))
    });
    let label = format!("Quality: {}", c.quality.name());
    leads("star", label, ways.into())
  }

  /// Does it; true keeps the menu open, as for choices of the export.
  pub fn act(&mut self, act: Do, cx: &mut Context<Self>) -> bool {
    let ids = self.targets();
    match act {
      Do::Split => self.split(cx),
      Do::Delete => self.remove(false, cx),
      Do::Ripple => self.remove(true, cx),
      Do::Normalize => self.normalize(cx),
      Do::Gain(g) => self.change(|p| p.set_gain(&ids, g), cx),
      Do::FadeIn(t) => self.change(|p| p.change(&ids, |c| c.fade_in = t.min(c.len / 2)), cx),
      Do::FadeOut(t) => self.change(|p| p.change(&ids, |c| c.fade_out = t.min(c.len / 2)), cx),
      Do::Unlink => self.change(|p| p.unlink(&ids), cx),
      Do::Put(to) => self.put_at(to, cx),
      Do::Words => {
        self.selected = ids;
        self.name_now = true;
        cx.notify();
      }
      Do::Shape(shape) => self.change(|p| p.shape = shape, cx),
      Do::Format(f) => {
        self.choose(|c| c.format = f, cx);
        return self.reopen_export(cx);
      }
      Do::Height(h) => {
        self.choose(|c| c.height = h, cx);
        return self.reopen_export(cx);
      }
      Do::Quality(q) => {
        self.choose(|c| c.quality = q, cx);
        return self.reopen_export(cx);
      }
      Do::Most(m) => {
        self.choose(|c| c.most = m, cx);
        return self.reopen_export(cx);
      }
      Do::Loudness => {
        self.choose(|c| c.normalize = !c.normalize, cx);
        return self.reopen_export(cx);
      }
      Do::Apart(on) => {
        self.choose(|c| c.apart = on, cx);
        return self.reopen_export(cx);
      }
      Do::Export => self.export(cx),
      Do::Reveal => self.reveal(),
      Do::Open => self.pick(cx),
      Do::Save => self.save(false, cx),
      Do::SaveAs => self.save(true, cx),
      Do::New => self.home.open("editor", true),
      Do::ShowProject => {
        if let Some(at) = self.kept.file.as_deref().and_then(plugin::At::file) {
          self.home.show(at);
        }
      }
    }
    false
  }

  fn put_at(&mut self, to: Put, cx: &mut Context<Self>) {
    match to {
      Put::Fill => self.put(|p, whole, frame| p.filling(true, whole, frame), cx),
      Put::Whole => self.put(|p, whole, frame| p.filling(false, whole, frame), cx),
      Put::Corner => self.put(Place::in_corner, cx),
      Put::Usual => self.put(|_, _, _| Place::default(), cx),
    }
  }

  /// The export menu stays, showing the choice made.
  fn reopen_export(&mut self, cx: &mut Context<Self>) -> bool {
    let now = self.export_contents();
    if let Some(contents) = self.menus.contents() {
      *contents = now;
    }
    cx.notify();
    true
  }

  /// Shows the last file written in Explorer.
  fn reveal(&self) {
    if let crate::app::Exporting::Done(path) = &self.exporting
      && let Some(at) = plugin::At::file(path)
    {
      self.home.show(at);
    }
  }

  pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let keys = &e.keystroke;
    let held = keys.modifiers;
    match self.asked.key(&keys.key, e.is_held) {
      Reply::Ignored => {}
      Reply::Taken => {
        cx.stop_propagation();
        return cx.notify();
      }
      Reply::Yes(answer) => {
        cx.stop_propagation();
        self.agreed(answer, window, cx);
        return cx.notify();
      }
    }
    if held.alt || held.platform {
      return;
    }
    if self.is_naming(window, cx) {
      // What is typed is the title's, but for what is about the project.
      let ours = held.control && matches!(keys.key.as_str(), "s" | "o" | "n" | "e");
      if keys.key == "escape" {
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        return cx.notify();
      }
      if !ours {
        return;
      }
    }
    match self.menus.key(&keys.key) {
      Pressed::Ignored => {}
      Pressed::Taken => {
        cx.stop_propagation();
        return cx.notify();
      }
      Pressed::Chose(act) => {
        cx.stop_propagation();
        return look::choose(self, act, window, cx);
      }
    }
    if held.control {
      match keys.key.as_str() {
        "z" if held.shift => self.undo(false, cx),
        "z" => self.undo(true, cx),
        "y" => self.undo(false, cx),
        "o" => self.pick(cx),
        "s" => self.save(held.shift, cx),
        "n" => self.home.open("editor", true),
        "e" => self.export(cx),
        "a" => {
          self.selected = self
            .project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| c.id)
            .collect();
          cx.notify();
        }
        _ => return,
      }
      return cx.stop_propagation();
    }
    let step = if held.shift { SECOND } else { FRAME };
    match keys.key.as_str() {
      "space" => self.toggle_play(cx),
      "s" => self.split(cx),
      "l" => self.normalize(cx),
      "t" => self.add_title(cx),
      "enter" => {
        self.name_now = true;
        cx.notify();
      }
      "n" => {
        self.snapping = !self.snapping;
        cx.notify();
      }
      "delete" | "backspace" => self.remove(held.shift, cx),
      "left" => self.seek(self.at - step, cx),
      "right" => self.seek(self.at + step, cx),
      "home" => self.seek(0, cx),
      "end" => self.seek(self.project.length(), cx),
      "escape" => {
        self.selected.clear();
        cx.notify();
      }
      "=" | "+" => self.zoom_by(1.5, cx),
      "-" => self.zoom_by(1.0 / 1.5, cx),
      "\\" => {
        let width = f32::from(self.lanes_cell.get().size.width).max(100.0);
        let length = self.project.length();
        self.move_view(Some(0.0), |v| v.fit(length, width));
        cx.notify();
      }
      _ => return,
    }
    cx.stop_propagation();
  }

  /// Closer or farther about the playhead.
  pub fn zoom_by(&mut self, by: f32, cx: &mut Context<Self>) {
    let x = self.goal.x(self.at).max(0.0);
    self.move_view(Some(x), |v| v.zoom(by, x));
    cx.notify();
  }
}

impl MenuHost for Editor {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    self.act(act, cx)
  }
}
