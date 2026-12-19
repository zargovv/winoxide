//! The path, typed. A click on the field folds its parts into the text of the
//! path, each name gliding to where it is written and each chevron turning
//! into a backslash; leaving, they come apart again. A place can be named
//! instead of written out: what a name means is listed under the field as it
//! is typed.

use files_core::names::{Kind, Name, known, reach, suggest};
use files_core::path::crumbs;
use gpui::{
  AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
  IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
  Subscription, TextRun, Window, deferred, div, font, px,
};
use lithe::widgets::icon;
use lithe::{SpringCfg, TextField, TextFieldEvent, hp, interactive, layer, mix};
use look::FONT;

use crate::app::Explorer;

/// A line of the list under the field.
const ROW: f32 = 30.0;
/// Where the field's text begins, and where the parts do.
const TEXT: f32 = 10.0;
const PARTS: f32 = 4.0;

pub struct Address {
  pub field: Entity<TextField>,
  _sub: Subscription,
  /// The folders of the one shown, and the names known, when typing began.
  folders: Vec<String>,
  names: Vec<Name>,
  /// What the first part typed may mean, and the one the keys are at.
  offered: Vec<Name>,
  at: usize,
}

/// A part of the path, where it is as a part and where in the text.
pub struct Seg {
  name: String,
  part: f32,
  text: f32,
  /// The chevron before it, as a part and as a backslash.
  slash: Option<(f32, f32)>,
}

/// How wide a text is in the field.
pub fn span(text: &str, window: &Window) -> f32 {
  if text.is_empty() {
    return 0.0;
  }
  let run = TextRun {
    len: text.len(),
    font: font(FONT),
    ..TextRun::default()
  };
  let line = window
    .text_system()
    .shape_line(text.to_string().into(), px(13.), &[run], None);
  f32::from(line.width())
}

/// 0 until `from`, 1 from `to`.
pub fn ramp(p: f32, from: f32, to: f32) -> f32 {
  ((p - from) / (to - from)).clamp(0.0, 1.0)
}

fn var(name: &str) -> Option<String> {
  std::env::var(name).ok()
}

fn glyph(n: &Name) -> &'static str {
  match (n.kind, n.name.as_str()) {
    (Kind::Place, "Home") => "home",
    (Kind::Place, "Desktop") => "desktop",
    (Kind::Place, "Downloads") => "downloads",
    (Kind::Place, "Documents") => "documents",
    (Kind::Place, "Pictures") => "pictures",
    (Kind::Place, "Music") => "music",
    (Kind::Place, "Videos") => "videos",
    _ => "folder",
  }
}

impl Explorer {
  pub fn edit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let style = self.theme.search();
    let field = cx.new(|cx| TextField::new(style, window, cx));
    let text = self.path.display().to_string();
    field.update(cx, |f, cx| {
      f.set_text(&text, cx);
      f.select_everything(cx);
    });
    let handle = field.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
    let sub = cx.subscribe_in(
      &field,
      window,
      |this, _, e: &TextFieldEvent, window, cx| match e {
        TextFieldEvent::Changed => this.offer(cx),
        TextFieldEvent::Submitted => this.submit_address(window, cx),
      },
    );
    let folders = self
      .entries
      .iter()
      .filter(|e| e.folder)
      .map(|e| e.label.clone())
      .collect();
    self.address = Some(Address {
      field: field.clone(),
      _sub: sub,
      folders,
      names: Vec::new(),
      offered: Vec::new(),
      at: 0,
    });
    // Whether a variable holds a folder is asked of the disk.
    let names = cx.background_spawn(async move {
      let mut names = known(&files_core::sys::places(), std::env::vars());
      names.retain(|n| n.kind != Kind::Variable || n.path.is_dir());
      names
    });
    cx.spawn(async move |this, cx| {
      let names = names.await;
      let _ = this.update(cx, |this, cx| {
        if let Some(a) = this.address.as_mut().filter(|a| a.field == field) {
          a.names = names;
          this.offer(cx);
        }
      });
    })
    .detach();
    cx.notify();
  }

  /// Typed in, as if by hand: for scripts.
  pub fn type_address(&mut self, text: &str, cx: &mut Context<Self>) {
    if let Some(a) = &self.address {
      a.field.update(cx, |f, cx| f.set_text(text, cx));
      self.offer(cx);
    }
  }

  /// What the text typed so far may mean.
  fn offer(&mut self, cx: &mut Context<Self>) {
    let here = self.path.clone();
    if let Some(a) = &mut self.address {
      let text = a.field.read(cx).text().to_string();
      a.offered = suggest(&text, &here, &a.folders, &a.names);
      a.at = 0;
      cx.notify();
    }
  }

  fn submit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(a) = self.address.take() else {
      return;
    };
    let text = a.field.read(cx).text().to_string();
    let to = a
      .offered
      .get(a.at)
      .map(|n| n.path.clone())
      .or_else(|| reach(&text, &self.path, &a.folders, &a.names, var));
    window.focus(&self.focus, cx);
    match to {
      Some(to) => self.go(&to, cx),
      None => self.tell(
        r"Type a path such as C:\Users, a folder here, or a place such as Downloads or AppData",
        cx,
      ),
    }
    cx.notify();
  }

  /// `↑`/`↓` in the field go through what is offered.
  pub fn step_offer(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
    let Some(a) = self.address.as_mut().filter(|a| !a.offered.is_empty()) else {
      return false;
    };
    a.at = (a.at as isize + by).rem_euclid(a.offered.len() as isize) as usize;
    cx.notify();
    true
  }

  /// `Tab` writes out the one offered, to go on typing below it.
  pub fn complete_offer(&mut self, cx: &mut Context<Self>) -> bool {
    let Some(a) = self.address.as_mut() else {
      return false;
    };
    let Some(n) = a.offered.get(a.at) else {
      return false;
    };
    let text = format!(r"{}\", n.path.display().to_string().trim_end_matches('\\'));
    a.field.update(cx, |f, cx| f.set_text(&text, cx));
    a.offered.clear();
    cx.notify();
    true
  }

  /// The parts of the path and where each goes in its text, or nothing
  /// where they can't be matched: some are folded away, or the text is
  /// wider than the field.
  pub fn segments(&self, widths: &[f32], window: &Window) -> Option<(Vec<Seg>, f32)> {
    if self.folded > 0 {
      return None;
    }
    let text = self.path.display().to_string();
    let whole = span(&text, window);
    let room = self
      .anchors
      .get("address")
      .map(|b| f32::from(b.size.width))?;
    if TEXT * 2.0 + whole > room {
      return None;
    }
    let mut out = Vec::new();
    let (mut part, mut from) = (PARTS, 0);
    for (i, ((name, _), w)) in crumbs(&self.path).into_iter().zip(widths).enumerate() {
      let start = from + text.get(from..)?.find(name.as_str())?;
      let slash = (i > 0 && start > 0).then(|| {
        let before = span(&text[..start - 1], window);
        let wide = span(&text[start - 1..start], window);
        (
          part - super::chrome::BETWEEN,
          TEXT + before + wide / 2.0 - 6.0,
        )
      });
      out.push(Seg {
        text: TEXT + span(&text[..start], window),
        part: part + super::chrome::CRUMB / 2.0,
        slash,
        name: name.clone(),
      });
      part += w + super::chrome::BETWEEN;
      from = start + name.len();
    }
    Some((out, whole))
  }

  /// The parts on their way into the text, or out of it. `p` is 0 as parts
  /// and 1 as text.
  pub fn fold_parts(&self, segs: &[Seg], whole: f32, p: f32, typing: bool) -> AnyElement {
    let t = self.theme;
    let last = segs.len().saturating_sub(1);
    let mut el = div().absolute().inset_0();
    if typing {
      // All of it is chosen as typing begins: the choice spreads under it.
      el = el.child(
        div()
          .absolute()
          .left(px(TEXT))
          .top(px(6.))
          .h(px(18.))
          .w(px(whole * p))
          .bg(t.accent.opacity(0.35 * p)),
      );
    }
    for (i, s) in segs.iter().enumerate() {
      let x = s.part + (s.text - s.part) * p;
      let ink = if i == last {
        t.text
      } else {
        mix(t.dim, t.text, p)
      };
      el = el.child(
        layer(
          div()
            .absolute()
            .left(px(x.round()))
            .top(px(6.))
            .h(px(18.))
            .text_color(ink)
            .whitespace_nowrap()
            .child(s.name.clone()),
        )
        .offset(x - x.round(), 0.0),
      );
      if let Some((chevron, slash)) = s.slash {
        let x = chevron + (slash - chevron) * p;
        let mark =
          |el: gpui::Div, opacity: f32| layer(el).offset(x - x.round(), 0.0).opacity(opacity);
        el = el
          .child(mark(
            div()
              .absolute()
              .left(px(x.round()))
              .top(px(9.))
              .child(icon("chevron", 12.0, t.faint)),
            1.0 - ramp(p, 0.1, 0.6),
          ))
          .child(mark(
            div()
              .absolute()
              .left(px(x.round() + 3.0))
              .top(px(6.))
              .h(px(18.))
              .text_color(t.text)
              .child("\\"),
            ramp(p, 0.4, 0.9),
          ));
      }
    }
    el.into_any_element()
  }

  /// What the typed name means, under the field: the ones it may be, or
  /// where the whole text goes.
  pub fn address_list(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
    let t = self.theme;
    let a = self.address.as_ref()?;
    let text = a.field.read(cx).text().to_string();
    let mut rows: Vec<(Name, bool)> = a.offered.iter().cloned().map(|n| (n, false)).collect();
    if rows.is_empty() {
      let to = reach(&text, &self.path, &a.folders, &a.names, var);
      // Said only where it isn't what was typed.
      let differs = to
        .as_ref()
        .is_some_and(|to| to.display().to_string() != text.trim());
      if let Some(path) = to.filter(|_| differs) {
        let name = Name {
          name: "Goes to".into(),
          vars: Vec::new(),
          path,
          kind: Kind::Here,
        };
        rows.push((name, true));
      }
    }
    let at = a.at;
    let tall = rows.len() as f32 * ROW + if rows.is_empty() { 0.0 } else { 8.0 };
    let h = self.m.px("address:list", tall, SpringCfg::SNAPPY).max(0.0);
    if h < 0.5 {
      return None;
    }
    let mut list = div()
      .id("address-list")
      .absolute()
      .top(px(36.))
      .left_0()
      .right_0()
      .h(px(h))
      .py(px(4.))
      .overflow_hidden()
      .rounded(px(8.))
      .bg(t.raised)
      .border_1()
      .border_color(t.line)
      .shadow(vec![look::shadow(t.shadow, 0.6)])
      .occlude()
      .child(self.anchors.track("address-list"))
      .opacity(ramp(h / tall.max(1.0), 0.0, 0.6));
    for (i, (n, preview)) in rows.into_iter().enumerate() {
      list = list.child(self.offered_row(i, &n, preview, i == at && !preview, cx));
    }
    Some(deferred(list).with_priority(2).into_any_element())
  }

  fn offered_row(
    &mut self,
    i: usize,
    n: &Name,
    preview: bool,
    chosen: bool,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key = format!("offered:{i}");
    let (hover, _) = hp(self, &key);
    let to = n.path.clone();
    let lit = if chosen { 1.0 } else { hover * 0.6 };
    let what = n.vars.first().map(|v| format!("%{v}%"));
    let row = div()
      .id(SharedString::from(key.clone()))
      .h(px(ROW))
      .mx(px(4.))
      .px(px(8.))
      .flex()
      .items_center()
      .gap(px(10.))
      .rounded(px(6.))
      .bg(t.row.opacity(lit))
      .child(
        icon(
          if preview { "forward" } else { glyph(n) },
          15.0,
          mix(t.dim, t.accent, lit),
        )
        .flex_none(),
      )
      .child(div().flex_none().text_color(t.text).child(n.name.clone()))
      .children(what.filter(|_| !preview).map(|w| {
        div()
          .flex_none()
          .text_color(t.faint)
          .text_size(px(12.))
          .child(w)
      }))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .text_right()
          .text_color(t.dim)
          .text_size(px(12.))
          .truncate()
          .child(n.path.display().to_string()),
      );
    interactive(&key, row, cx)
      .on_click(cx.listener(move |this, _, window, cx| {
        this.address = None;
        window.focus(&this.focus, cx);
        this.go(&to, cx);
      }))
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ramps_hold_at_their_ends() {
    assert!((ramp(0.5, 0.0, 1.0) - 0.5).abs() < 1e-6);
    assert!(ramp(-1.0, 0.2, 0.4).abs() < 1e-6);
    assert!((ramp(2.0, 0.2, 0.4) - 1.0).abs() < 1e-6);
  }
}
