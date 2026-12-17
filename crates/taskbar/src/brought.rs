//! What comes into Start from elsewhere: apps dragged out of its list, files
//! dragged in from a window, and what the Explorer pins.
//!
//! Held over the cells, it has a place among them, as a pin that is moved
//! does. Nothing of that is kept until it is let go of there.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Bounds, Context, DragMoveEvent, ExternalPaths, Pixels, Point, Task, Window, px};
use plugin::shelf::{self, Put};

use crate::apps::{App, is_file};
use crate::bar::{START, View};
use crate::board::{Board, Which};
use crate::pinned::PLACE;
use crate::state::State;

/// Held over the Start button for so long, files open it.
const OPENS: Duration = Duration::from_millis(350);
/// They may leave the window for a moment, between two parts of it.
const AWAY: Duration = Duration::from_millis(250);
/// Around the cells, where it is still over them.
const NEAR: f32 = 10.0;
/// Windows' list is asked for once all else is there.
const CALM: Duration = Duration::from_secs(5);

/// The files there are in Start, and those on their way.
pub struct Stock {
  /// Files that aren't where they were: not shown, but kept.
  missing: HashSet<String>,
  /// Came before it was known which apps there are.
  waiting: Vec<Put>,
  _shelf: Task<()>,
}

impl Stock {
  pub fn new(cx: &Context<State>) -> Self {
    let puts = shelf::keep();
    let shelf = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(CALM).await;
      if this.update(cx, State::list_apps).is_err() {
        return;
      }
      while let Ok(put) = puts.recv().await {
        if this.update(cx, |s, cx| s.take_put(put, cx)).is_err() {
          return;
        }
      }
    });
    Self {
      missing: HashSet::new(),
      waiting: Vec::new(),
      _shelf: shelf,
    }
  }
}

/// The files that aren't there, of those that are in Start. Waits for disks.
pub fn missing(ids: Vec<String>) -> HashSet<String> {
  let gone = |id: &String| !Path::new(id).exists();
  ids.into_iter().filter(gone).collect()
}

impl State {
  /// An app of Windows' list, or a file that is in Start.
  #[must_use]
  pub fn app(&self, id: &str) -> Option<App> {
    let known = self.apps.iter().find(|a| a.id == id);
    known.cloned().or_else(|| {
      let there = self.listed && is_file(id) && !self.stock.missing.contains(id);
      there.then(|| App::of_file(id))
    })
  }

  /// The files in Start that Windows' list may not have.
  pub(crate) fn files(&self) -> Vec<String> {
    self
      .board
      .apps()
      .filter(|id| is_file(id))
      .cloned()
      .collect()
  }

  pub(crate) fn note_missing(&mut self, missing: HashSet<String>) {
    self.stock.missing = missing;
  }

  /// What Start knows a file by: the app whose program it is, or itself.
  fn known_as(&self, path: &Path) -> String {
    let path = path.to_string_lossy();
    let mut all = self.apps.iter();
    all
      .find(|a| !a.program.is_empty() && a.program.to_lowercase() == path.to_lowercase())
      .map_or_else(|| path.into_owned(), |a| a.id.clone())
  }

  /// Files are pinned, or not any more. Those that came too early wait.
  fn take_put(&mut self, put: Put, cx: &mut Context<Self>) {
    if !self.listed {
      self.stock.waiting.push(put);
      return self.list_apps(cx);
    }
    for path in &put.paths {
      let id = self.known_as(path);
      self.stock.missing.remove(&id);
      self.keep_in_start(&id, put.on, cx);
    }
    let bars: Vec<_> = self.bars.iter().map(|(_, w, _)| *w).collect();
    cx.defer(move |cx| {
      for bar in bars {
        bar.update(cx, |v, _, cx| v.start_nods(cx)).ok();
      }
    });
  }

  pub(crate) fn take_waiting(&mut self, cx: &mut Context<Self>) {
    for put in std::mem::take(&mut self.stock.waiting) {
      self.take_put(put, cx);
    }
  }

  /// Has the Explorer know what is pinned.
  pub(crate) fn tell_shelf(&self) {
    let each = self.board.apps().map(|id| {
      let mut all = self.apps.iter().filter(|_| !is_file(id));
      all
        .find(|a| a.id == *id)
        .map_or(id.as_str(), |a| &a.program)
    });
    shelf::tell((!self.theirs).then_some(each));
  }

  /// It has a place among the others, though nothing is kept yet.
  fn try_in_start(&mut self, id: &str, cx: &mut Context<Self>) {
    self.stock.missing.remove(id);
    self.show_large(id);
    self.change_board(|b| b.add(id), cx);
  }
}

/// What is held that may come into Start.
pub struct Brought {
  ids: Vec<String>,
  /// How it was before, for as long as it is over the cells.
  before: Option<Board>,
}

impl Brought {
  pub fn new(ids: Vec<String>) -> Self {
    Self { ids, before: None }
  }

  #[must_use]
  pub fn is_over(&self) -> bool {
    self.before.is_some()
  }

  #[must_use]
  pub fn is(&self, which: &Which) -> bool {
    matches!(which, Which::App(id) if self.ids.first() == Some(id))
  }
}

/// Files that are dragged over the bar or Start, from any program.
#[derive(Default)]
pub struct Files {
  held: bool,
  /// Start opened for them.
  opened: bool,
  opening: Option<Task<()>>,
  leaving: Option<Task<()>>,
}

impl View {
  /// Over the cells, with its middle there, or not over them any more.
  pub(crate) fn bring(&mut self, middle: Option<Point<f32>>, cx: &mut Context<Self>) {
    let Some(brought) = &mut self.pins.brought else {
      return;
    };
    let Some(first) = brought.ids.first().cloned() else {
      return;
    };
    let Some(middle) = middle else {
      if let Some(before) = brought.before.take() {
        self.pins.onto = None;
        self
          .state
          .update(cx, |s, cx| s.change_board(|b| *b = before, cx));
      }
      return;
    };
    if brought.before.is_none() {
      let before = self.state.read(cx).board().clone();
      brought.before = Some(before);
      self.state.update(cx, |s, cx| s.try_in_start(&first, cx));
      self.shut_folder(cx);
    }
    self.put_pin(&Which::App(first), middle, cx);
  }

  /// It was let go of. True if it stays.
  pub(crate) fn settle(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(brought) = self.pins.brought.take() else {
      return false;
    };
    let onto = self.pins.onto.take();
    cx.notify();
    if !brought.is_over() {
      return false;
    }
    self.state.update(cx, |s, cx| {
      let mut onto = onto;
      for (at, id) in brought.ids.iter().enumerate() {
        s.try_in_start(id, cx);
        s.change_board(
          |b| match (&onto, brought.ids.first()) {
            (Some(folder), _) => {
              b.join(id, folder);
              // It may have become one just now.
              onto = b.around(id).map(Which::Folder).or(onto.take());
            }
            // The rest goes with the first.
            (None, Some(first)) if at > 0 => {
              b.put(&Which::App(id.clone()), Some(&Which::App(first.clone())));
            }
            (None, _) => {}
          },
          cx,
        );
      }
      s.keep_board(cx);
    });
    true
  }

  /// Files are dragged over our window.
  pub(crate) fn files_over(
    &mut self,
    e: &DragMoveEvent<ExternalPaths>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let paths = e.drag(cx).paths().to_vec();
    self.files_at(&paths, e.event.position, window, cx);
  }

  pub(crate) fn files_at(
    &mut self,
    paths: &[PathBuf],
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    self.files.held = true;
    self.files.leaving = None;
    let on = |b: Option<Bounds<Pixels>>, room: f32| {
      b.is_some_and(|b: Bounds<Pixels>| b.dilate(px(room)).contains(&at))
    };
    let s = self.state.read(cx);
    let opens = !self.starts() && !s.theirs && on(self.anchors.get(START), NEAR);
    if !opens {
      self.files.opening = None;
    } else if self.files.opening.is_none() {
      self.files.opening = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(OPENS).await;
        this.update_in(cx, Self::open_for_files).ok();
      }));
    }
    let grid = self.anchors.get(PLACE).filter(|_| self.starts());
    let over = s.knows_apps() && on(grid, NEAR);
    if over && self.pins.brought.is_none() {
      let ids = paths.iter().map(|p| s.known_as(p)).collect();
      self.pins.brought = Some(Brought::new(ids));
    }
    let middle = grid.map(|g| (at - g.origin).map(f32::from));
    self.bring(middle.filter(|_| over), cx);
    cx.notify();
  }

  /// Without the keyboard: the other window is in the middle of something.
  fn open_for_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    self.files.opening = None;
    self.files.opened = true;
    self.pop = false;
    self.menus.shut();
    self.set_panel(Some(START), cx);
    self.fresh_start(window, cx);
  }

  /// Let go of over our window.
  pub(crate) fn drop_files(&mut self, cx: &mut Context<Self>) {
    if !std::mem::take(&mut self.files.held) {
      return;
    }
    let opened = self.files.opened;
    self.files = Files::default();
    if self.settle(cx) {
      // It is a panel like any other from now on.
      self.files.opened = true;
    } else if opened {
      self.set_panel(None, cx);
    }
  }

  pub(crate) fn files_held(&self) -> bool {
    self.files.held
  }

  /// Called with each frame: nobody tells an element that files have left.
  pub(crate) fn tend_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.files.held {
      if std::mem::take(&mut self.files.opened) {
        cx.defer_in(window, |v, window, cx| {
          v.listen(window, cx);
          v.search_again(window, cx);
        });
      }
      return;
    }
    if cx.has_active_drag() || self.files.leaving.is_some() {
      return;
    }
    self.files.leaving = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(AWAY).await;
      this.update(cx, Self::files_left).ok();
    }));
  }

  fn files_left(&mut self, cx: &mut Context<Self>) {
    self.bring(None, cx);
    self.pins.brought = None;
    if std::mem::take(&mut self.files).opened {
      self.set_panel(None, cx);
    }
    cx.notify();
  }
}
