//! What would be lost when the window closes or Winoxide ends: the user is
//! asked first. And what is lost all the same, as when Windows logs off or
//! something crashes: a copy of what isn't saved is kept beside our settings
//! and comes back with the next empty Editor.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use editor_core::saved;
use gpui::{AnyWindowHandle, AppContext as _, Context, Window};
use look::{AskHost, Asked, Question, Tone};
use plugin::unsaved::{self, Leave};

use crate::app::{Editor, Exporting};

/// The copy is written this long after the last change.
const REST: Duration = Duration::from_millis(1500);
/// Where the copies are, among our settings.
const COPIES: &str = "editor-unsaved";

/// What the user is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
  Save,
  Lose,
  StopExport,
}

/// What waits for the answer.
pub enum Leaving {
  Window,
  /// All of Winoxide. Dropped, it stays.
  All(Leave),
}

/// The copies that belong to open windows, and one place at a time to write
/// or remove them.
static OURS: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn ours() -> MutexGuard<'static, Option<HashSet<PathBuf>>> {
  OURS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One window's copy. Dropped with its window, it goes.
pub struct Copied(PathBuf);

impl Copied {
  fn new(file: PathBuf) -> Self {
    ours().get_or_insert_default().insert(file.clone());
    Self(file)
  }

  /// Writes or removes it, if the window is still there. Waits for the disk.
  fn keep(&self, text: Option<&str>) {
    let ours = ours();
    if !ours.as_ref().is_some_and(|o| o.contains(&self.0)) {
      return;
    }
    match text {
      Some(text) => {
        let folder = self.0.parent().unwrap_or(Path::new("."));
        let done = std::fs::create_dir_all(folder);
        // Without a copy there is one thing less to fall back on, no more.
        let _ = done.and_then(|()| settings::write_whole(&self.0, text));
      }
      None => {
        let _ = std::fs::remove_file(&self.0);
      }
    }
  }
}

/// A place for a new window's copy.
fn place() -> Option<Copied> {
  let folder = settings::path(COPIES)?;
  let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
  let name = format!("{:x}.{}", now.ok()?.as_nanos(), saved::EXTENSION);
  Some(Copied::new(folder.join(name)))
}

/// The copies no window has, the newest first. Waits for the disk.
fn left_behind(folder: &Path) -> Vec<PathBuf> {
  let mut all: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(folder)
    .into_iter()
    .flatten()
    .filter_map(|e| {
      let e = e.ok()?;
      let path = e.path();
      let changed = e.metadata().ok()?.modified().ok()?;
      editor_core::is_project(&path).then_some((changed, path))
    })
    .collect();
  all.sort_unstable();
  let ours = ours();
  let free = |p: &PathBuf| !ours.as_ref().is_some_and(|o| o.contains(p));
  let all = all.into_iter().rev().map(|(_, p)| p);
  all.filter(free).collect()
}

/// Asks where Winoxide asks whether it may end, and the window's own closing.
pub fn listen(window: &Window, cx: &Context<Editor>) -> (unsaved::Held, gpui::Task<()>) {
  let editor = cx.weak_entity();
  window.on_window_should_close(cx, move |window, cx| {
    let may = |this: &mut Editor, cx: &mut Context<Editor>| {
      window.focus(&this.focus, cx);
      let may = this.leave(Leaving::Window, cx).is_some();
      if may {
        // It is written a while after a change: saved just now, there may
        // still be one.
        this.forget_copy(cx).detach();
      }
      may
    };
    editor.update(cx, may).unwrap_or(true)
  });
  let native = lithe::platform::desktop::window_id(window);
  let (held, asked) = unsaved::hold();
  let listening = cx.spawn(async move |this, cx| {
    while let Some(leave) = unsaved::next(&asked).await {
      let asks = this.update(cx, |this, cx| match this.leave(Leaving::All(leave), cx) {
        Some(leaving) => {
          this.left(leaving, cx);
          false
        }
        None => true,
      });
      // Outside any update: gpui hears of it at once.
      if let (Ok(true), Some(native)) = (asks, native) {
        lithe::platform::desktop::come_forward(native);
      }
    }
  });
  (held, listening)
}

impl Editor {
  /// Gives it back if nothing would be lost; otherwise the user is asked,
  /// and it waits for the answer.
  fn leave(&mut self, leaving: Leaving, cx: &mut Context<Self>) -> Option<Leaving> {
    let question = if let Exporting::Busy(share) = self.exporting {
      Question {
        glyph: "export",
        title: "Stop exporting?".into(),
        words: vec![
          format!(
            "It is at {:.0}%. What was written so far goes.",
            share * 100.0
          )
          .into(),
        ],
        yes: "Stop it",
        act: Answer::StopExport,
        other: None,
        tone: Tone::Danger,
      }
    } else if self.is_unsaved() {
      Question {
        glyph: "save",
        title: format!("Save the changes to “{}”?", self.project_name()).into(),
        words: vec!["They are lost otherwise.".into()],
        yes: "Save",
        act: Answer::Save,
        other: Some(("Don’t save", Answer::Lose)),
        tone: Tone::Primary,
      }
    } else {
      return Some(leaving);
    };
    self.menus.shut();
    self.asked.ask(question);
    self.leaving = Some(leaving);
    cx.notify();
    None
  }

  /// Nothing is to be brought back of this window.
  fn forget_copy(&mut self, cx: &mut Context<Self>) -> gpui::Task<()> {
    self.copying = None;
    let copied = self.copied.clone();
    cx.background_spawn(async move {
      if let Some(copied) = copied {
        copied.keep(None);
      }
    })
  }

  /// Nothing holds the window any more. Its copy goes first.
  pub fn left(&mut self, leaving: Leaving, cx: &mut Context<Self>) {
    let gone = self.forget_copy(cx);
    let window = self.window;
    cx.spawn(async move |_, cx| {
      gone.await;
      match leaving {
        Leaving::All(leave) => leave.go(),
        Leaving::Window => close(window, cx),
      }
    })
    .detach();
  }

  /// The user put the question away: everything stays.
  pub fn settle(&mut self) {
    if !self.asked.is_open() {
      self.leaving = None;
    }
  }

  /// The copy follows the project, once it rests a while.
  pub fn copy_soon(&mut self, cx: &mut Context<Self>) {
    if self.copied.is_none() {
      self.copied = place().map(Arc::new);
    }
    let Some(copied) = self.copied.clone() else {
      return;
    };
    self.copying = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(REST).await;
      let now = |this: &mut Self, _: &mut Context<Self>| {
        let file = this.kept.file.as_deref();
        this
          .is_unsaved()
          .then(|| saved::write_copy(&this.project, file))
      };
      let Ok(text) = this.update(cx, now) else {
        return;
      };
      let writing = cx.background_spawn(async move { copied.keep(text.as_deref()) });
      writing.await;
    }));
  }

  /// Brings back what an earlier run couldn't save, if there is any and
  /// nothing else came onto the timeline meanwhile.
  pub fn bring_back(cx: &mut Context<Self>) {
    let looking = cx.background_spawn(async {
      let folder = settings::path(COPIES)?;
      left_behind(&folder).into_iter().find_map(|file| {
        let text = std::fs::read_to_string(&file).ok()?;
        let mut project = saved::read(&text).ok()?;
        let kept = saved::copy_of(&text);
        let beside = kept.as_deref().unwrap_or(&file);
        let missing = saved::find_moved(&mut project, beside);
        Some((Copied::new(file), project, kept, missing))
      })
    });
    cx.spawn(async move |this, cx| {
      let Some((copied, project, kept, missing)) = looking.await else {
        return;
      };
      let _ = this.update(cx, |this, cx| {
        if !this.is_empty() || this.kept.file.is_some() {
          // Still there for the next one.
          copied.release();
          return;
        }
        this.copied = Some(Arc::new(copied));
        this.opened(kept, project, None, &missing, cx);
        if missing.is_empty() {
          this.say("Brought back what wasn’t saved the last time", cx);
        }
      });
    })
    .detach();
  }
}

impl Copied {
  /// It isn't this window's after all.
  fn release(self) {
    if let Some(ours) = ours().as_mut() {
      ours.remove(&self.0);
    }
  }
}

impl Drop for Copied {
  fn drop(&mut self) {
    // Not removed here: a window that closes in order did that, and one that
    // didn't has its work brought back.
    if let Some(ours) = ours().as_mut() {
      ours.remove(&self.0);
    }
  }
}

fn close(window: AnyWindowHandle, cx: &mut gpui::AsyncApp) {
  let _ = window.update(cx, |_, window, _| window.remove_window());
}

impl AskHost for Editor {
  type Answer = Answer;

  fn asked(&mut self) -> &mut Asked<Answer> {
    &mut self.asked
  }

  fn agreed(&mut self, answer: Answer, _: &mut Window, cx: &mut Context<Self>) {
    let Some(leaving) = self.leaving.take() else {
      return;
    };
    match answer {
      Answer::Save => self.save_then(false, Some(leaving), cx),
      Answer::Lose => self.left(leaving, cx),
      Answer::StopExport => {
        self.cancel_export(cx);
        self.exporting = Exporting::Idle;
        // There may be more to ask about.
        if let Some(leaving) = self.leave(leaving, cx) {
          self.left(leaving, cx);
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_copy_left_behind_is_found_and_one_in_use_is_not() {
    let dir = std::env::temp_dir().join(format!("winoxide-copies-{}", std::process::id()));
    assert_eq!(left_behind(&dir), Vec::<PathBuf>::new(), "no folder yet");
    let one = Copied::new(dir.join("1.wxedit"));
    one.keep(Some("winoxide-editor 1\n"));
    std::fs::write(dir.join("2.wxedit"), "winoxide-editor 1\n").expect("left behind");
    std::fs::write(dir.join("notes.txt"), "").expect("not ours");
    assert_eq!(left_behind(&dir), [dir.join("2.wxedit")]);
    drop(one);
    assert_eq!(left_behind(&dir).len(), 2, "its window is gone");
    let two = Copied::new(dir.join("2.wxedit"));
    two.keep(None);
    assert_eq!(left_behind(&dir), [dir.join("1.wxedit")], "saved: no copy");
    std::fs::remove_dir_all(&dir).expect("cleans up");
  }
}
