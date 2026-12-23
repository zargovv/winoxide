//! Renaming everything selected at once: the line at the bottom takes what is
//! to be found and what it becomes, and the list shows the new names while
//! they are typed.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use files_core::job::Job;
use files_core::selection::Selection;
use files_core::{Entry, format, renames};
use gpui::prelude::*;
use gpui::{
  AnyElement, Context, Entity, Focusable as _, SharedString, Subscription, Window, div, px,
};
use lithe::{SpringCfg, TextField, TextFieldEvent, layer};
use look::{Face, Tone};

use crate::app::{Explorer, names};

pub struct Several {
  /// What is to be found, and what it becomes.
  fields: [Entity<TextField>; 2],
  typed: [String; 2],
  /// The new names of those that get one.
  plan: HashMap<OsString, String>,
  trouble: Option<String>,
  _subs: [Subscription; 2],
}

impl Explorer {
  pub fn rename_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let style = self.theme.search();
    let fields = ["All of the name", "New name, # counts them"].map(|hint| {
      let style = style.clone();
      cx.new(|cx| TextField::new(style, window, cx).placeholder(hint))
    });
    let subs = [0, 1].map(|at| {
      cx.subscribe_in(
        &fields[at],
        window,
        move |this, field, e: &TextFieldEvent, window, cx| match e {
          TextFieldEvent::Changed => {
            let text = field.read(cx).text().to_string();
            if let Some(s) = &mut this.several {
              s.typed[at] = text;
            }
            this.plan_names();
            cx.notify();
          }
          TextFieldEvent::Submitted => this.finish_all(true, window, cx),
        },
      )
    });
    let handle = fields[1].read(cx).focus_handle(cx);
    window.focus(&handle, cx);
    self.several = Some(Several {
      fields,
      typed: Default::default(),
      plan: HashMap::new(),
      trouble: None,
      _subs: subs,
    });
    cx.notify();
  }

  /// To be called when something else is typed or selected.
  pub fn plan_names(&mut self) {
    let Some(s) = &mut self.several else {
      return;
    };
    let shown = self.shown.iter().map(|i| &self.entries[*i]);
    let picked: Vec<&Entry> = shown.filter(|e| self.picked.has(&e.name)).collect();
    let were: Vec<_> = picked
      .iter()
      .map(|e| (e.label.as_str(), e.folder))
      .collect();
    let [find, with] = &s.typed;
    let new = renames::plan(&were, find, with);
    let changed = picked
      .into_iter()
      .zip(new)
      .filter(|(e, new)| e.label != *new);
    s.plan = changed.map(|(e, new)| (e.name.clone(), new)).collect();
    let renamed: Vec<_> = s
      .plan
      .iter()
      .map(|(was, new)| (Path::new(was), new.as_str()))
      .collect();
    let others = self
      .entries
      .iter()
      .filter(|e| !s.plan.contains_key(&e.name));
    s.trouble = renames::trouble(&renamed, others.map(|e| Path::new(&e.name)));
  }

  /// What an entry is going to be called.
  pub fn new_name(&self, entry: &Entry) -> Option<&String> {
    self.several.as_ref()?.plan.get(&entry.name)
  }

  /// Whether typing goes there.
  pub fn names_several(&self, window: &Window, cx: &Context<Self>) -> bool {
    self.several.as_ref().is_some_and(|s| {
      let mut fields = s.fields.iter();
      fields.any(|f| f.read(cx).focus_handle(cx).is_focused(window))
    })
  }

  /// Keys that are the bottom line's while it is open.
  pub fn several_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let Some(s) = &self.several else {
      return false;
    };
    match key {
      "enter" => self.finish_all(true, window, cx),
      "tab" => {
        let handles = s.fields.each_ref().map(|f| f.read(cx).focus_handle(cx));
        let next = usize::from(!handles[1].is_focused(window));
        window.focus(&handles[next], cx);
      }
      _ => return false,
    }
    true
  }

  /// For demonstrations: `find>with`.
  pub fn type_names(&mut self, text: &str, cx: &mut Context<Self>) {
    if let Some(s) = &self.several {
      let (find, with) = text.split_once('>').unwrap_or(("", text));
      let fields = s.fields.clone();
      for (field, text) in fields.into_iter().zip([find, with]) {
        field.update(cx, |f, cx| {
          f.set_text(text, cx);
          cx.emit(TextFieldEvent::Changed);
        });
      }
    }
  }

  pub fn finish_all(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
    // It says what is wrong, and stays until that is put right.
    if keep && self.several.as_ref().is_some_and(|s| s.trouble.is_some()) {
      return;
    }
    let Some(s) = self.several.take() else {
      return;
    };
    window.focus(&self.focus, cx);
    cx.notify();
    if !keep || s.plan.is_empty() {
      return;
    }
    let order = names(&self.entries, &self.shown);
    let all = order.into_iter().filter_map(|was| {
      let new = s.plan.get(was)?;
      Some((self.path.join(was), OsString::from(new)))
    });
    let all: Vec<(PathBuf, OsString)> = all.collect();
    // Shown by their new names at once.
    for e in Arc::make_mut(&mut self.entries) {
      if let Some(new) = s.plan.get(&e.name) {
        e.name = Path::new(&e.name).with_file_name(new).into();
        e.label.clone_from(new);
      }
    }
    self.pick_renamed(&all);
    self.start(Job::RenameAll(all), cx);
  }

  /// What was selected stays so by its new name.
  pub fn pick_renamed(&mut self, all: &[(PathBuf, OsString)]) {
    let now = all.iter().filter_map(|(at, name)| {
      let at = at.with_file_name(name);
      Some(at.strip_prefix(&self.path).ok()?.as_os_str().to_owned())
    });
    let now: Vec<OsString> = now.collect();
    if !now.is_empty() {
      self.picked = Selection::of(now);
      self.refilter();
    }
  }

  /// The line at the bottom while there is something to rename.
  pub fn several_line(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
    // Drawn again and again, so that it comes in whenever it is opened.
    let open = f32::from(u8::from(self.several.is_some()));
    let p = self.m.spring("several", open, SpringCfg::SNAPPY);
    let s = self.several.as_ref()?;
    let t = self.theme;
    let (note, ink) = match &s.trouble {
      Some(why) => (why.clone(), t.danger),
      None if self.picked.is_empty() => ("Select what to rename".into(), t.dim),
      None => {
        let all = format::count(self.picked.len(), "item");
        (format!("{} of {all} change", s.plan.len()), t.dim)
      }
    };
    let ready = s.trouble.is_none() && !s.plan.is_empty();
    let [find, with] = s.fields.clone().map(|field| {
      div()
        .flex_1()
        .max_w(px(230.))
        .min_w(px(90.))
        .h(px(28.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .bg(t.field)
        .child(div().flex_1().min_w_0().child(field))
    });
    let word = |text: &'static str| div().flex_none().text_color(t.dim).child(text);
    let face = |label, tone, enabled| Face {
      glyph: None,
      label,
      tone,
      enabled,
    };
    let cancel = face("Cancel", Tone::Quiet, true);
    let cancel = look::button(self, &t, "several-cancel", cancel, cx, |this, cx| {
      this.wish_names(false);
      cx.notify();
    });
    let go = face("Rename", Tone::Primary, ready);
    let go = look::button(self, &t, "several-go", go, cx, |this, cx| {
      this.wish_names(true);
      cx.notify();
    });
    let line = div()
      .size_full()
      .flex()
      .items_center()
      .gap(px(10.))
      .child(word("Replace"))
      .child(find)
      .child(word("with"))
      .child(with)
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .text_color(ink)
          .child(SharedString::from(note)),
      )
      .child(cancel)
      .child(go);
    let line = layer(line).opacity(p.clamp(0.0, 1.0));
    Some(line.offset(0.0, (1.0 - p) * 6.0).into_any_element())
  }
}
