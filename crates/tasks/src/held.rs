//! Which programs have a file open: its path in the search, typed, pasted or
//! dropped, leaves only them in the list.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::Context;
use tasks_core::held::{Found, path_in};
use tasks_core::sys;
use tasks_core::tree::Sought;

use crate::app::{Page, Tasks};

/// Asked again so often while it is shown: they open and close it.
const AGAIN: Duration = Duration::from_secs(4);

pub struct Held {
  path: PathBuf,
  /// None before the first answer.
  found: Option<Result<Found, String>>,
  asked: Instant,
  asking: bool,
}

impl Held {
  /// The file's own name, for a sentence.
  fn name(&self) -> String {
    let name = self.path.file_name().unwrap_or(self.path.as_os_str());
    name.to_string_lossy().into_owned()
  }

  /// What the page says about it.
  pub fn says(&self) -> String {
    let name = self.name();
    match &self.found {
      None => format!("Looking for what has “{name}” open…"),
      Some(Err(why)) => why.clone(),
      Some(Ok(found)) => {
        let part = if found.more {
          " (of its first 1,000 files)"
        } else {
          ""
        };
        if found.by.is_empty() {
          format!("Nothing has “{name}” open{part}")
        } else {
          format!("What has “{name}” open{part}")
        }
      }
    }
  }
}

impl Tasks {
  /// What the list is narrowed to now.
  pub fn sought(&self) -> Sought<'_> {
    match &self.held {
      Some(held) => {
        let found = held.found.as_ref().and_then(|f| f.as_ref().ok());
        Sought::These(found.map(|f| &f.by))
      }
      None => Sought::Words(&self.query),
    }
  }

  /// The search has changed: it may be about a file now, or not anymore.
  pub fn follow_file(&mut self, cx: &mut Context<Self>) {
    let path = path_in(&self.query);
    if self.held.as_ref().map(|h| &h.path) == path.as_ref() {
      return;
    }
    self.held = path.map(|path| Held {
      path,
      found: None,
      asked: Instant::now(),
      asking: false,
    });
    if self.held.is_some() {
      self.go(Page::Processes, cx);
    }
    self.look_who(cx);
  }

  /// Asks again, if the last answer is old.
  pub fn look_again(&mut self, cx: &mut Context<Self>) {
    let old = |h: &Held| !h.asking && h.asked.elapsed() > AGAIN;
    if self.held.as_ref().is_some_and(old) {
      self.look_who(cx);
    }
  }

  fn look_who(&mut self, cx: &mut Context<Self>) {
    let Some(held) = &mut self.held else { return };
    held.asking = true;
    held.asked = Instant::now();
    let path = held.path.clone();
    let (tx, rx) = async_channel::bounded(1);
    // A thread of its own: the disk may sleep, or the server be away.
    std::thread::spawn(move || {
      let found = sys::who_has(&path);
      let _ = tx.send_blocking((path, found));
    });
    cx.spawn(async move |this, cx| {
      let Ok((path, found)) = rx.recv().await else {
        return;
      };
      let _ = this.update(cx, |this, cx| {
        let Some(held) = this.held.as_mut().filter(|h| h.path == path) else {
          return;
        };
        held.asking = false;
        held.asked = Instant::now();
        held.found = Some(found.map_err(|e| e.message));
        this.refold();
        cx.notify();
      });
    })
    .detach();
  }

  /// A file dropped on the window is looked for.
  pub fn dropped(&mut self, files: &gpui::ExternalPaths, cx: &mut Context<Self>) {
    let Some(path) = files.paths().first() else {
      return;
    };
    let path = path.to_string_lossy().into_owned();
    self.search.update(cx, |s, cx| s.set_text(&path, cx));
    self.searched(cx);
  }
}
