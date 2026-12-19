//! The project as a file: saved, opened, and asked for through our Explorer
//! (`plugin::pick`), as are the files added and where an export goes.

use std::path::{Path, PathBuf};

use editor_core::saved;
use gpui::{AppContext as _, Context};
use plugin::pick::{self, Wanted};

use crate::app::Editor;

/// Where the project is kept, and whether it changed since.
#[derive(Clone, Debug, Default)]
pub struct Kept {
  pub file: Option<PathBuf>,
  /// The project as it was saved or opened, to tell a change by.
  pub was: String,
}

/// A folder to start choosing in: the user's videos.
fn videos() -> PathBuf {
  let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
  home.map(|h| h.join("Videos")).unwrap_or_default()
}

impl Editor {
  /// Asks our Explorer, then does `then` with what was chosen. Nothing
  /// chosen, nothing is done.
  pub fn ask_explorer(
    &mut self,
    title: &str,
    wanted: Wanted,
    folder: PathBuf,
    cx: &mut Context<Self>,
    then: impl FnOnce(&mut Self, Vec<PathBuf>, &mut Context<Self>) + 'static,
  ) {
    let (picking, answers) = pick::question(title, wanted, folder);
    self.home.pick(picking);
    cx.spawn(async move |this, cx| {
      let Ok(files) = answers.recv().await else {
        return;
      };
      let _ = this.update(cx, |this, cx| then(this, files, cx));
    })
    .detach();
  }

  /// Where files are looked for first: beside the project or the last file.
  pub fn near(&self) -> PathBuf {
    let file = self.kept.file.as_ref();
    let last = self.project.sources.last().map(|s| &s.path);
    file
      .or(last)
      .and_then(|p| p.parent())
      .map_or_else(videos, Path::to_path_buf)
  }

  /// Asks which videos, songs or project to open.
  pub fn pick(&mut self, cx: &mut Context<Self>) {
    let kinds = editor_core::MEDIA
      .iter()
      .chain([&saved::EXTENSION])
      .map(|k| (*k).to_string())
      .collect();
    let wanted = Wanted::Open { kinds, many: true };
    let near = self.near();
    self.ask_explorer(
      "Add to the timeline",
      wanted,
      near,
      cx,
      |this, files, cx| {
        this.add(files, None, None, cx);
      },
    );
  }

  /// Whether it changed since it was saved or opened.
  pub fn is_unsaved(&self) -> bool {
    let empty = self.project.tracks.iter().all(|t| t.clips.is_empty());
    !(empty && self.kept.file.is_none()) && saved::write(&self.project) != self.kept.was
  }

  /// What the project is called.
  pub fn project_name(&self) -> String {
    self
      .kept
      .file
      .as_ref()
      .and_then(|f| f.file_stem())
      .map_or_else(
        || "New project".into(),
        |s| s.to_string_lossy().into_owned(),
      )
  }

  /// Saves where it was saved, or asks where to the first time.
  pub fn save(&mut self, again: bool, cx: &mut Context<Self>) {
    match self.kept.file.clone() {
      Some(file) if !again => self.save_to(file, cx),
      _ => {
        let name = format!("{}.{}", self.project_name(), saved::EXTENSION);
        let wanted = Wanted::Save { name };
        let near = self.near();
        self.ask_explorer("Save the project", wanted, near, cx, |this, files, cx| {
          if let Some(file) = files.into_iter().next() {
            this.save_to(file, cx);
          }
        });
      }
    }
  }

  /// Saves there, for a demo: no question is asked.
  pub fn save_to_demo(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    self.save_to(file, cx);
  }

  fn save_to(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    let text = saved::write(&self.project);
    let (to, kept) = (file.clone(), text.clone());
    let writing = cx.background_spawn(async move { std::fs::write(&to, kept) });
    cx.spawn(async move |this, cx| {
      let done = writing.await;
      let _ = this.update(cx, |this, cx| match done {
        Ok(()) => {
          this.kept = Kept {
            file: Some(file),
            was: text,
          };
          let name = this.project_name();
          this.say(format!("Saved {name}"), cx);
        }
        Err(e) => this.say(format!("Not saved: {e}"), cx),
      });
    })
    .detach();
  }

  /// Opens a project: here if nothing is on the timeline, otherwise in a
  /// window of its own.
  pub fn open_project(&mut self, file: PathBuf, cx: &mut Context<Self>) {
    let empty = self.project.tracks.iter().all(|t| t.clips.is_empty());
    if !empty {
      crate::also(vec![file]);
      self.home.open("editor", true);
      return;
    }
    let path = file.clone();
    let reading = cx.background_spawn(async move {
      let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
      let mut project = saved::read(&text)?;
      let missing = saved::find_moved(&mut project, &path);
      Ok::<_, String>((project, text, missing))
    });
    cx.spawn(async move |this, cx| {
      let read = reading.await;
      let _ = this.update(cx, |this, cx| match read {
        Ok((project, text, missing)) => this.opened(file, project, text, &missing, cx),
        Err(why) => this.say(format!("Not opened: {why}"), cx),
      });
    })
    .detach();
  }

  fn opened(
    &mut self,
    file: PathBuf,
    project: editor_core::Project,
    text: String,
    missing: &[String],
    cx: &mut Context<Self>,
  ) {
    let was = self.project.clone();
    self.history.keep(&was);
    self.project = project;
    // Files found beside the project count as a change to be saved.
    let moved = saved::read(&text).is_ok_and(|p| p.sources != self.project.sources);
    self.kept = Kept {
      file: Some(file),
      was: if moved {
        text
      } else {
        saved::write(&self.project)
      },
    };
    self.known.clear();
    let ids: Vec<u32> = self.project.sources.iter().map(|s| s.id).collect();
    for id in ids {
      self.look_into(id);
    }
    self.selected.clear();
    self.at = 0;
    let width = f32::from(self.lanes_cell.get().size.width).max(400.0);
    let length = self.project.length();
    self.move_view(Some(0.0), |v| v.fit(length, width));
    self.changed(cx);
    match missing {
      [] => {}
      [one] => self.say(format!("{one} isn't there any more"), cx),
      more => self.say(format!("{} files aren't there any more", more.len()), cx),
    }
  }
}
