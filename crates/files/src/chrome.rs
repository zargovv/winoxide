//! What surrounds the folder: the path, the places, the footer.

use std::path::Path;

use files_core::format;
use files_core::path::crumbs;
use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use lithe::widgets::icon;
use lithe::{hp, interactive, layer, mix, press_scale};
use look::{Face, Tone};

use crate::app::{Explorer, on_press};

pub const SIDEBAR: f32 = 200.0;
const TOOLBAR: f32 = 42.0;
/// Deeper paths start with a "…" that leads to the rest.
const CRUMBS: usize = 5;

type Act = fn(&mut Explorer, &mut Context<Explorer>);

impl Explorer {
  fn icon_button(
    &mut self,
    key: &'static str,
    enabled: bool,
    act: Act,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let (hover, press) = if enabled { hp(self, key) } else { (0.0, 0.0) };
    let ink = if enabled {
      mix(t.dim, t.text, hover)
    } else {
      t.faint.opacity(0.5)
    };
    let button = div()
      .id(key)
      .size(px(30.))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .occlude()
      .bg(t.row.opacity(hover));
    let button = if enabled {
      interactive(key, button, cx).on_click(on_press(cx, act))
    } else {
      button
    };
    layer(button.child(icon(key, 17.0, ink)))
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  pub fn toolbar(&mut self, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let (back, forward) = (!self.back.is_empty(), !self.forward.is_empty());
    let up = self.path.parent().is_some();
    let steps = div()
      .flex()
      .gap(px(4.))
      .child(self.icon_button("back", back, Self::go_back, cx))
      .child(self.icon_button("forward", forward, Self::go_forward, cx))
      .child(self.icon_button("up", up, Self::go_up, cx));
    let address = self.address(cx);
    div()
      .flex_none()
      .h(px(TOOLBAR))
      .pl(px(12.))
      .pr(px(16.))
      .flex()
      .items_center()
      .child(div().flex_none().w(px(SIDEBAR - 12.)).child(steps))
      .child(address)
      .child(
        div()
          .flex_none()
          .ml(px(10.))
          .w(px(230.))
          .h(px(30.))
          .px(px(10.))
          .flex()
          .items_center()
          .gap(px(8.))
          .rounded(px(8.))
          .bg(t.field)
          .child(icon("search", 15.0, t.dim))
          .child(div().flex_1().min_w_0().child(self.search.clone())),
      )
  }

  /// The path: every part opens and takes files; the rest of the field is
  /// for typing one.
  fn address(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let field = div()
      .id("address")
      .relative()
      .flex_1()
      .min_w_0()
      .h(px(30.))
      .px(px(4.))
      .flex()
      .items_center()
      .rounded(px(8.))
      .bg(t.field)
      .occlude();
    if let Some(a) = &self.address {
      return field
        .px(px(10.))
        .child(self.anchors.track("address"))
        .child(div().flex_1().min_w_0().child(a.field.clone()))
        .into_any_element();
    }
    let mut parts = crumbs(&self.path);
    if parts.len() > CRUMBS {
      let hidden: Vec<_> = parts.drain(..parts.len() - CRUMBS).collect();
      if let Some((_, nearest)) = hidden.into_iter().next_back() {
        parts.insert(0, ("…".into(), nearest));
      }
    }
    let last = parts.len().saturating_sub(1);
    let mut row = div().flex().items_center().min_w_0().overflow_hidden();
    for (i, (name, path)) in parts.into_iter().enumerate() {
      row = row
        .when(i > 0, |d| {
          d.child(icon("chevron", 12.0, t.faint).flex_none())
        })
        .child(self.crumb(name, &path, i == last, cx));
    }
    field
      .on_click(cx.listener(|this, _, window, cx| this.edit_address(window, cx)))
      .child(row)
      .into_any_element()
  }

  fn crumb(&mut self, name: String, path: &Path, here: bool, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = format!("crumb:{}", path.display());
    let (hover, _) = hp(self, &key);
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == *path);
    let to = path.to_path_buf();
    Self::takes(
      interactive(
        &key,
        div()
          .id(SharedString::from(key.clone()))
          .h(px(24.))
          .px(px(7.))
          .max_w(px(180.))
          .flex()
          .items_center()
          .rounded(px(5.))
          .bg(if aimed {
            t.selected
          } else {
            t.row.opacity(hover)
          })
          .text_color(if here {
            t.text
          } else {
            mix(t.dim, t.text, hover)
          }),
        cx,
      ),
      path,
      None,
      cx,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
      // Or the field below would be typed in.
      cx.stop_propagation();
      this.go(to.clone(), cx);
    }))
    .child(div().min_w_0().truncate().child(name))
    .into_any_element()
  }

  /// One line: what letting go will do, who is being waited for, what went
  /// wrong, or what is selected.
  pub fn footer(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let waiting = self.jobs.iter().find_map(|j| {
      j.waiting
        .as_ref()
        .map(|who| (who.clone(), j.running.clone()))
    });
    let line = if let Some(aim) = &self.aim {
      div().text_color(t.text).child(aim.sentence.clone())
    } else if let Some((who, running)) = waiting {
      let who = if who.is_empty() {
        "The other program".to_string()
      } else {
        format!("“{who}”")
      };
      let button = look::button(
        self,
        &t,
        "giveup",
        Face {
          glyph: None,
          label: "Give up",
          tone: Tone::Quiet,
          enabled: true,
        },
        cx,
        move |_, _| running.give_up(),
      );
      div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(format!("{who} hasn't answered the drop yet"))
        .child(button)
    } else if let Some(n) = &self.notice {
      div().child(n.text.clone())
    } else {
      div().text_color(t.dim).child(self.summary())
    };
    div()
      .flex_none()
      .h(px(40.))
      .px(px(20.))
      .flex()
      .items_center()
      .border_t_1()
      .border_color(t.line)
      .text_size(px(12.))
      .child(line.min_w_0().truncate())
      .into_any_element()
  }

  fn summary(&self) -> String {
    let all = format::count(self.shown.len(), "item");
    if self.picked.is_empty() {
      return all;
    }
    let mut folders = false;
    let mut size = 0;
    for e in self.shown.iter().map(|i| &self.entries[*i]) {
      if self.picked.has(&e.name) {
        folders |= e.folder;
        size += e.size;
      }
    }
    let picked = format!("{all}  ·  {} selected", self.picked.len());
    // What folders hold isn't known, so no sum is claimed with one in it.
    if folders {
      picked
    } else {
      format!("{picked}  ·  {}", format::size(size))
    }
  }
}
