//! What surrounds the folder: the path, the places, the footer.

use std::path::Path;

use files_core::format;
use files_core::path::crumbs;
use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, TextRun, Window, div, font,
  prelude::FluentBuilder as _, px,
};
use lithe::widgets::icon;
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale};
use look::{FONT, Face, Tone};

use crate::address::ramp;
use crate::app::{Explorer, on_press};

pub const SIDEBAR: f32 = 200.0;
const TOOLBAR: f32 = 42.0;
const SEARCH: f32 = 230.0;
/// What a part of the path adds to its name, the widest it gets, and what is
/// between two.
pub const CRUMB: f32 = 14.0;
const CRUMB_MAX: f32 = 180.0;
/// The "…" for those that don't fit.
const ABOVE: f32 = 28.0;
pub const BETWEEN: f32 = 12.0;
/// Of the path's field, always left to click on to type.
const TYPING: f32 = 40.0;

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

  pub fn toolbar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let (back, forward) = (!self.back.is_empty(), !self.forward.is_empty());
    let up = self.path.parent().is_some();
    let steps = div()
      .flex()
      .gap(px(4.))
      .child(self.icon_button("back", back, Self::go_back, cx))
      .child(self.icon_button("forward", forward, Self::go_forward, cx))
      .child(self.icon_button("up", up, Self::go_up, cx));
    let address = self.address(window, cx);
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
          .w(px(SEARCH))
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
  /// for typing one. Typing, the parts fold into the text of the path.
  fn address(&mut self, window: &Window, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let typing = self.address.is_some();
    let p = self.m.spring(
      "address:edit",
      f32::from(u8::from(typing)),
      SpringCfg::DEFAULT,
    );
    let mut parts = crumbs(&self.path);
    let widths: Vec<f32> = parts.iter().map(|(name, _)| wide(name, window)).collect();
    let around = SIDEBAR + 16.0 + 10.0 + SEARCH + 8.0 + TYPING;
    let room = f32::from(window.viewport_size().width) - around;
    self.folded = folded(&widths, room);
    let segs = self.segments(&widths, window);
    // How far the field, or the parts, have taken over from the folding.
    let (text, shown) = if segs.is_some() {
      (ramp(p, 0.8, 1.0), ramp(1.0 - p, 0.8, 1.0))
    } else {
      (p, 1.0 - p)
    };
    let mut field = div()
      .id("address")
      .relative()
      .flex_1()
      .min_w_0()
      .h(px(30.))
      .rounded(px(8.))
      .bg(t.field)
      .occlude()
      .child(self.anchors.track("address"));
    if p > 0.01 {
      field = field.child(
        div()
          .absolute()
          .inset_0()
          .rounded(px(8.))
          .border_1()
          .border_color(t.accent.opacity(0.55 * p.clamp(0.0, 1.0))),
      );
    }
    if let Some(a) = &self.address {
      let input = div()
        .absolute()
        .inset_0()
        .px(px(10.))
        .flex()
        .items_center()
        .child(div().flex_1().min_w_0().child(a.field.clone()));
      field = field
        .child(layer(input).opacity(text).blur((1.0 - text) * 4.0))
        .capture_action(cx.listener(|this, _: &lithe::text_field::Up, _, cx| {
          if this.step_offer(-1, cx) {
            cx.stop_propagation();
          }
        }))
        .capture_action(cx.listener(|this, _: &lithe::text_field::Down, _, cx| {
          if this.step_offer(1, cx) {
            cx.stop_propagation();
          }
        }))
        .capture_action(
          cx.listener(|this, _: &lithe::text_field::NextField, _, cx| {
            if this.complete_offer(cx) {
              cx.stop_propagation();
            }
          }),
        );
    } else {
      parts.drain(..self.folded);
      let last = parts.len().saturating_sub(1);
      let mut row = div().flex().items_center().min_w_0().overflow_hidden();
      if self.folded > 0 {
        row = row
          .child(self.above(cx))
          .child(icon("chevron", 12.0, t.faint).flex_none());
      }
      for (i, (name, path)) in parts.into_iter().enumerate() {
        row = row
          .when(i > 0, |d| {
            d.child(icon("chevron", 12.0, t.faint).flex_none())
          })
          .child(self.crumb(name, &path, i == last, cx));
      }
      let row = div()
        .absolute()
        .inset_0()
        .px(px(4.))
        .flex()
        .items_center()
        .child(row);
      field = field
        .on_click(cx.listener(|this, _, window, cx| this.edit_address(window, cx)))
        .child(layer(row).opacity(shown).blur((1.0 - shown) * 4.0));
    }
    if let Some((segs, whole)) = segs.filter(|_| p > 0.01 && p < 0.99) {
      let between = 1.0 - text.max(shown);
      let folding = self.fold_parts(&segs, whole, p, typing);
      field = field.child(layer(folding).opacity(between));
    }
    field.children(self.address_list(cx)).into_any_element()
  }

  /// What stands for the folders the path has no room for, and shows them.
  fn above(&mut self, cx: &Context<Self>) -> impl IntoElement {
    let t = self.theme;
    let (hover, press) = hp(self, "above");
    let open = f32::from(u8::from(self.above_open()));
    let open = self
      .m
      .spring("above:open", open, lithe::SpringCfg::SNAPPY)
      .clamp(0.0, 1.0);
    let lit = hover.max(open);
    interactive(
      "above",
      div()
        .id("above")
        .relative()
        .flex_none()
        .w(px(ABOVE))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .bg(t.row.opacity(lit))
        .text_color(mix(t.dim, t.text, lit)),
      cx,
    )
    .on_click(cx.listener(|this, _, _, cx| {
      cx.stop_propagation();
      this.toggle_above(cx);
    }))
    .child(self.anchors.track("above"))
    .child(layer(div().child("…")).scale(press_scale(press, 0.1)))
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
          .px(px(CRUMB / 2.))
          .max_w(px(CRUMB_MAX))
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
      this.go(&to, cx);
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
    let line_row = div()
      .flex_none()
      .h(px(40.))
      .px(px(20.))
      .flex()
      .items_center()
      .border_t_1()
      .border_color(t.line)
      .text_size(px(12.))
      .child(line.min_w_0().truncate());
    // A window that chooses for another app says what for, under it.
    match self.chooser_bar(cx) {
      Some(bar) => div()
        .flex_none()
        .flex()
        .flex_col()
        .child(line_row)
        .child(bar)
        .into_any_element(),
      None => line_row.into_any_element(),
    }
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

/// How wide a part of the path is.
fn wide(name: &str, window: &Window) -> f32 {
  let run = TextRun {
    len: name.len(),
    font: font(FONT),
    ..TextRun::default()
  };
  let line = window
    .text_system()
    .shape_line(name.to_string().into(), px(13.), &[run], None);
  (f32::from(line.width()).ceil() + CRUMB).min(CRUMB_MAX)
}

/// How many parts of a path from the disk down have to go, so that the rest
/// fits. Where we are always stays.
fn folded(widths: &[f32], room: f32) -> usize {
  let all = widths.iter().sum::<f32>() + BETWEEN * widths.len().saturating_sub(1) as f32;
  if all <= room {
    return 0;
  }
  let mut left = room - ABOVE;
  let stay = widths
    .iter()
    .rev()
    .take_while(|w| {
      left -= **w + BETWEEN;
      left >= 0.0
    })
    .count();
  widths.len() - stay.max(1).min(widths.len())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_path_folds_to_what_fits() {
    let widths = [40.0, 60.0, 80.0, 100.0];
    assert_eq!(folded(&widths, 316.0), 0, "all of it");
    assert_eq!(folded(&widths, 305.0), 1);
    assert_eq!(folded(&widths, 232.0), 2);
    assert_eq!(folded(&widths, 10.0), 3, "where we are stays");
    assert_eq!(folded(&[], 10.0), 0);
  }
}
