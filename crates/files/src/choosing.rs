//! A window that chooses files for another of our apps (`plugin::pick`):
//! the folders are browsed as ever, a bar at the bottom says what for, and
//! Open or Save answers and closes it. Closed any other way, nothing was
//! chosen.

use std::path::{Path, PathBuf};

use gpui::{
  AnyElement, AnyWindowHandle, AppContext as _, Context, Entity, IntoElement as _,
  ParentElement as _, Styled as _, Subscription, Window, div, px,
};
use lithe::text_field::{TextField, TextFieldEvent};
use look::{Face, Tone};
use plugin::pick::{Picking, Wanted};

use crate::app::Explorer;

/// The question being answered.
pub struct Chooser {
  pub picking: Picking,
  /// The name to save under.
  pub name: Option<Entity<TextField>>,
  window: AnyWindowHandle,
  /// Enter was pressed once on a name that is there: the next one replaces.
  armed: bool,
  _sub: Option<Subscription>,
}

impl Chooser {
  pub fn new(picking: Picking, window: &mut Window, cx: &mut Context<Explorer>) -> Self {
    let (name, sub) = match &picking.wanted {
      Wanted::Save { name } => {
        let style = look::Theme::of(window.appearance()).search();
        let field = cx.new(|cx| TextField::new(style, window, cx));
        field.update(cx, |f, cx| {
          f.set_text(name, cx);
          f.select_everything(cx);
        });
        let sub = cx.subscribe(&field, |this: &mut Explorer, _, e: &TextFieldEvent, cx| {
          match e {
            TextFieldEvent::Submitted => this.choose(cx),
            // Another name is to be asked about again.
            TextFieldEvent::Changed => {
              if let Some(c) = this.chooser.as_mut() {
                c.armed = false;
              }
              cx.notify();
            }
          }
        });
        (Some(field), Some(sub))
      }
      Wanted::Open { .. } => (None, None),
    };
    Self {
      picking,
      name,
      window: window.window_handle(),
      armed: false,
      _sub: sub,
    }
  }

  /// Whether a file shows as one that can't be chosen.
  #[must_use]
  pub fn refuses(&self, name: &Path) -> bool {
    !self.picking.takes(name)
  }
}

/// The name a file is saved under: as typed, but always of the kind offered,
/// so that saving never lands on a file of another kind.
fn saved_as(wanted: &Wanted, typed: &Path) -> String {
  let name = typed.to_string_lossy().into_owned();
  let Wanted::Save { name: offered } = wanted else {
    return name;
  };
  let Some(end) = Path::new(offered).extension().and_then(|e| e.to_str()) else {
    return name;
  };
  match typed.extension().and_then(|e| e.to_str()) {
    Some(e) if e.eq_ignore_ascii_case(end) => name,
    // A name picked from another file is that file's, without its kind.
    _ if typed.extension().is_some() && is_file_name_of_other_kind(typed) => {
      let stem = typed.file_stem().map(|s| s.to_string_lossy().into_owned());
      format!("{}.{end}", stem.unwrap_or_default())
    }
    _ => format!("{name}.{end}"),
  }
}

/// Whether the end of a name is the kind of a file (a short word, as `mkv`),
/// rather than part of the name (as in `v1.2 final`).
fn is_file_name_of_other_kind(name: &Path) -> bool {
  name
    .extension()
    .and_then(|e| e.to_str())
    .is_some_and(|e| (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
}

impl Explorer {
  /// What the window's title says: what it chooses for, or the folder.
  pub fn window_title(&self) -> String {
    match &self.chooser {
      Some(c) => c.picking.title.clone(),
      None => crate::drag::title(&self.path),
    }
  }

  /// Whether an entry is drawn faint: hidden, or not of a kind wanted.
  pub fn is_faint(&self, name: &std::ffi::OsStr, folder: bool, hidden: bool) -> bool {
    hidden
      || !folder
        && self
          .chooser
          .as_ref()
          .is_some_and(|c| c.refuses(Path::new(name)))
  }

  /// The files picked that can be chosen.
  fn chosen(&self) -> Vec<PathBuf> {
    let Some(c) = &self.chooser else {
      return Vec::new();
    };
    let picked = self.shown.iter().map(|i| &self.entries[*i]);
    picked
      .filter(|e| self.picked.has(&e.name) && !e.folder && !c.refuses(Path::new(&e.name)))
      .map(|e| self.path.join(&e.name))
      .collect()
  }

  /// What Enter and a double click do while choosing. False: as usual.
  pub fn open_in_chooser(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(c) = &self.chooser else {
      return false;
    };
    let one = self
      .shown
      .iter()
      .map(|i| &self.entries[*i])
      .find(|e| self.picked.has(&e.name));
    let Some(one) = one else {
      return true;
    };
    if one.folder {
      return false;
    }
    match &c.name {
      // A file picked while saving gives its name, to be replaced.
      // A file picked while saving lends its name, of the kind saved: Save
      // is still to be pressed, and says Replace if it is there.
      Some(field) => {
        let name = saved_as(&c.picking.wanted, Path::new(&one.name));
        field.update(cx, |f, cx| {
          f.set_text(&name, cx);
          f.select_everything(cx);
        });
        cx.notify();
      }
      None => self.choose(cx),
    }
    true
  }

  /// The name typed to save under, if any.
  fn save_name(&self, cx: &gpui::App) -> Option<String> {
    let field = self.chooser.as_ref()?.name.as_ref()?;
    let typed = field.read(cx).text().trim().to_string();
    Some(typed)
  }

  /// Whether saving would replace a file that is here.
  fn replaces(&self, cx: &gpui::App) -> bool {
    let wanted = self.chooser.as_ref().map(|c| &c.picking.wanted);
    let name = self.save_name(cx).filter(|n| !n.is_empty());
    let name = name.zip(wanted).map(|(n, w)| saved_as(w, Path::new(&n)));
    name.is_some_and(|name| {
      self
        .entries
        .iter()
        .any(|e| !e.folder && e.name.to_string_lossy().eq_ignore_ascii_case(&name))
    })
  }

  /// Answers with what is chosen, if it is enough. Enter on a name that is
  /// there asks first; the Replace button is the answer to that.
  pub fn choose(&mut self, cx: &mut Context<Self>) {
    self.decide(false, cx);
  }

  fn decide(&mut self, sure: bool, cx: &mut Context<Self>) {
    if !sure && self.replaces(cx) {
      let typed = self.save_name(cx).unwrap_or_default();
      if let Some(c) = self.chooser.as_mut()
        && !std::mem::replace(&mut c.armed, true)
      {
        self.tell(
          format!("{typed} is here already: Enter again replaces it"),
          cx,
        );
        return;
      }
    }
    let Some(c) = &self.chooser else { return };
    let files = match &c.picking.wanted {
      Wanted::Save { .. } => {
        let Some(typed) = self.save_name(cx).filter(|n| !n.is_empty()) else {
          self.tell("Type a name to save it under", cx);
          return;
        };
        if typed.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
          self.tell("A name can't hold \\ / : * ? \" < > |", cx);
          return;
        }
        vec![
          self
            .path
            .join(saved_as(&c.picking.wanted, Path::new(&typed))),
        ]
      }
      Wanted::Open { many, .. } => {
        let mut files = self.chosen();
        if files.is_empty() {
          self.tell("Choose a file: the faint ones can't be used here", cx);
          return;
        }
        if !many {
          files.truncate(1);
        }
        files
      }
    };
    self.answer(files, cx);
  }

  /// Gives the answer and closes the window.
  fn answer(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
    let Some(c) = self.chooser.take() else { return };
    let _ = c.picking.answer.try_send(files);
    let window = c.window;
    cx.defer(move |cx| {
      let _ = window.update(cx, |_, window, _| window.remove_window());
    });
  }

  fn cancel_choosing(&mut self, cx: &mut Context<Self>) {
    if let Some(c) = self.chooser.take() {
      let window = c.window;
      drop(c);
      cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, _| window.remove_window());
      });
    }
  }

  /// The bar that says what the window is choosing for.
  pub fn chooser_bar(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
    let c = self.chooser.as_ref()?;
    let t = self.theme;
    let title = c.picking.title.clone();
    let field = c.name.clone();
    let label = match (&c.picking.wanted, self.replaces(cx)) {
      (Wanted::Save { .. }, true) => "Replace",
      (Wanted::Save { .. }, false) => "Save",
      (Wanted::Open { .. }, _) => "Open",
    };
    let ready = field.is_some() || !self.chosen().is_empty();
    let cancel = Face {
      glyph: None,
      label: "Cancel",
      tone: Tone::Quiet,
      enabled: true,
    };
    let cancel = look::button(self, &t, "choose-cancel", cancel, cx, |this, cx| {
      this.cancel_choosing(cx);
    });
    let go = Face {
      glyph: None,
      label,
      tone: if label == "Replace" {
        Tone::Danger
      } else {
        Tone::Primary
      },
      enabled: ready,
    };
    let go = look::button(self, &t, "choose-go", go, cx, |this, cx| {
      this.decide(true, cx);
    });
    let name = field.map(|f| {
      div()
        .flex_1()
        .max_w(px(420.))
        .min_w(px(120.))
        .h(px(30.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .bg(t.field)
        .child(div().flex_1().min_w_0().child(f))
    });
    let bar = div()
      .flex_none()
      .h(px(56.))
      .px(px(20.))
      .flex()
      .items_center()
      .gap(px(12.))
      .border_t_1()
      .border_color(t.line)
      .child(div().flex_none().text_color(t.dim).child(title))
      .children(name)
      .child(div().flex_1())
      .child(cancel)
      .child(go);
    Some(bar.into_any_element())
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_saved_is_always_of_the_kind_offered() {
    let project = Wanted::Save {
      name: "Trip.wxedit".into(),
    };
    let saved = |typed: &str| saved_as(&project, Path::new(typed));
    assert_eq!(saved("Holiday"), "Holiday.wxedit");
    assert_eq!(saved("Holiday.WXEDIT"), "Holiday.WXEDIT");
    // Never onto the video whose name was taken.
    assert_eq!(saved("two.mkv"), "two.wxedit");
    assert_eq!(saved("cut v1.2 final"), "cut v1.2 final.wxedit");
    let open = Wanted::Open {
      kinds: Vec::new(),
      many: false,
    };
    assert_eq!(saved_as(&open, Path::new("a.mkv")), "a.mkv");
  }
}
