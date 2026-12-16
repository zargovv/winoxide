//! Windows' icons and names for file types, fetched by workers as rows
//! come into view.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use async_channel::Receiver;
use files_core::Entry;
use gpui::{RenderImage, SharedString};
use icons::{Icon, Kind};
use look::picture;

/// Stands for folders; no extension contains it.
const FOLDER: &str = "/";

pub enum Fetched {
  Kind(String, Kind),
  Program(PathBuf, Option<Icon>),
}

#[derive(Default)]
pub struct Pictures {
  kinds: HashMap<String, (Option<Arc<RenderImage>>, SharedString)>,
  programs: HashMap<PathBuf, Arc<RenderImage>>,
  asked_kinds: HashSet<String>,
  asked_programs: HashSet<PathBuf>,
  ask_kind: Option<mpsc::Sender<String>>,
  ask_program: Option<mpsc::Sender<PathBuf>>,
}

impl Pictures {
  /// The workers stop when this is dropped. File types need no disk, so
  /// they don't wait behind programs on one that sleeps.
  pub fn new() -> (Self, Receiver<Fetched>) {
    let (tx, rx) = async_channel::unbounded();
    let (ask_kind, kinds) = mpsc::channel::<String>();
    let (ask_program, programs) = mpsc::channel::<PathBuf>();
    let out = tx.clone();
    std::thread::spawn(move || {
      icons::prepare();
      for key in kinds {
        let kind = icons::of_kind((key != FOLDER).then_some(key.as_str()));
        if out.send_blocking(Fetched::Kind(key, kind)).is_err() {
          return;
        }
      }
    });
    std::thread::spawn(move || {
      for path in programs {
        let icon = path.to_str().and_then(icons::of_program);
        if tx.send_blocking(Fetched::Program(path, icon)).is_err() {
          return;
        }
      }
    });
    let new = Self {
      ask_kind: Some(ask_kind),
      ask_program: Some(ask_program),
      ..Self::default()
    };
    (new, rx)
  }

  pub fn take(&mut self, fetched: Fetched) {
    match fetched {
      Fetched::Kind(key, kind) => {
        let image = kind.icon.and_then(picture);
        self.kinds.insert(key, (image, kind.name.into()));
      }
      Fetched::Program(path, icon) => {
        if let Some(image) = icon.and_then(picture) {
          self.programs.insert(path, image);
        }
      }
    }
  }

  /// The picture and type of an entry, as far as known; asks for the rest.
  pub fn of(
    &mut self,
    entry: &Entry,
    path: &std::path::Path,
  ) -> (Option<Arc<RenderImage>>, SharedString) {
    let key = if entry.folder {
      FOLDER.to_string()
    } else {
      entry.extension()
    };
    if !entry.folder && matches!(key.as_str(), "exe" | "ico") {
      if !self.asked_programs.contains(path)
        && let Some(ask) = &self.ask_program
      {
        self.asked_programs.insert(path.into());
        // The worker only stops with us.
        let _ = ask.send(path.into());
      }
      let own = self.programs.get(path).cloned();
      let (general, name) = self.kind(key);
      return (own.or(general), name);
    }
    self.kind(key)
  }

  fn kind(&mut self, key: String) -> (Option<Arc<RenderImage>>, SharedString) {
    if let Some(known) = self.kinds.get(&key) {
      return known.clone();
    }
    if !self.asked_kinds.contains(&key)
      && let Some(ask) = &self.ask_kind
    {
      self.asked_kinds.insert(key.clone());
      let _ = ask.send(key);
    }
    (None, SharedString::default())
  }
}
