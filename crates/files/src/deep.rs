//! What a search finds in the folders within the one shown: it joins what is
//! found here, in a group of its own, named by the way to it.

use std::sync::Arc;
use std::time::Duration;

use files_core::past::Step;
use files_core::search::{self, MOST, Progress, Query};
use files_core::{Entry, format, order};
use gpui::{Context, Task};

use crate::app::Explorer;

/// Typing goes on meanwhile: the disk isn't troubled with every letter.
const PAUSE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Deep {
  /// How many of the entries the folder itself holds: they come first.
  pub own: usize,
  /// None while nothing is searched for.
  progress: Option<Progress>,
  task: Option<Task<()>>,
}

impl Deep {
  pub fn is_looking(&self) -> bool {
    matches!(self.progress, Some(Progress::Looking(_)))
  }

  /// For the line at the bottom.
  pub fn told(&self) -> Option<String> {
    match self.progress? {
      Progress::Looking(0) => Some("looking in subfolders".into()),
      Progress::Looking(n) => {
        let n = format::count(n, "subfolder");
        Some(format!("looking further, {n} so far"))
      }
      Progress::Enough => Some(format!("only the first {MOST} in subfolders")),
      Progress::Done => None,
    }
  }
}

impl Explorer {
  /// What the folder itself holds has been read; what was found further down
  /// stays.
  pub fn set_own(&mut self, mut own: Vec<Entry>) {
    let count = own.len();
    own.extend_from_slice(self.entries.get(self.deep.own..).unwrap_or_default());
    (self.entries, self.deep.own) = (Arc::new(own), count);
  }

  /// What the folder itself holds, without what was found further down.
  pub fn own(&self) -> Arc<Vec<Entry>> {
    match self.entries.get(..self.deep.own) {
      Some(own) if own.len() < self.entries.len() => Arc::new(own.to_vec()),
      _ => self.entries.clone(),
    }
  }

  /// Lists again what [`Self::own`] gave. The count goes with it: without it
  /// all of this would be taken for found further down, and stay beside what
  /// is read next.
  pub fn restore(&mut self, own: Arc<Vec<Entry>>) {
    self.deep = Deep {
      own: own.len(),
      ..Deep::default()
    };
    self.entries = own;
  }

  fn set_found(&mut self, found: Vec<Entry>, instead: bool) {
    let all = Arc::make_mut(&mut self.entries);
    if instead {
      all.truncate(self.deep.own);
    }
    all.extend(found);
    self.refilter();
  }

  /// In the order just chosen.
  pub fn sort_found(&mut self) {
    let all = Arc::make_mut(&mut self.entries);
    if let Some(found) = all.get_mut(self.deep.own..).filter(|f| !f.is_empty()) {
      order::arrange(found, self.sort);
      self.refilter();
    }
  }

  /// Looks for what was typed further down. `again` when it is only to find
  /// out what has changed: then nothing moves until that is known.
  pub fn look_deeper(&mut self, again: bool, cx: &mut Context<Self>) {
    let query = Query::new(&self.query);
    if query.is_empty() {
      self.deep.task = None;
      if self.deep.progress.take().is_some() {
        self.set_found(Vec::new(), true);
      }
      return;
    }
    let again = again && self.deep.progress.is_some() && !self.deep.is_looking();
    if !again {
      self.deep.progress = Some(Progress::Looking(0));
    }
    let (root, hidden, sort) = (self.path.clone(), self.hidden, self.sort);
    self.deep.task = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PAUSE).await;
      let news = search::below(root, query, hidden, sort);
      let (mut all, mut first) = (Vec::new(), true);
      while let Ok(news) = news.recv().await {
        let ends = !matches!(news.progress, Progress::Looking(_));
        all.extend(news.found);
        let there = this.update(cx, |this, cx| {
          if again && !ends {
            return;
          }
          this.deep.progress = Some(news.progress);
          if ends || !all.is_empty() {
            let instead = std::mem::take(&mut first);
            this.set_found(std::mem::take(&mut all), instead);
          }
          cx.notify();
        });
        if there.is_err() || ends {
          return;
        }
      }
    }));
  }

  /// Something was moved or deleted: if it was found further down, it isn't
  /// there anymore.
  pub fn forget_found(&mut self, step: &Step, cx: &mut Context<Self>) {
    let (Step::Moved { from, .. } | Step::Binned { from, .. }) = step else {
      return;
    };
    let Ok(way) = from.strip_prefix(&self.path) else {
      return;
    };
    let found = self.entries.get(self.deep.own..).unwrap_or_default();
    if let Some(at) = found.iter().position(|e| *e.name == *way) {
      Arc::make_mut(&mut self.entries).remove(self.deep.own + at);
      self.refilter();
      cx.notify();
    }
  }
}
