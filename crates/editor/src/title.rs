//! Titles: words over the picture. The one that is chosen has a row under the
//! stage with its words, how it stands out, and its color.

use std::sync::Arc;

use editor_core::{Clip, Style, Title};
use gpui::{
  AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
  IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription,
  Window, div, px,
};
use lithe::text_field::{TextField, TextFieldEvent, TextFieldStyle};
use lithe::{SegmentedStyle, SpringCfg, hp, interactive, layer, press_scale, segmented};

use crate::app::Editor;

/// The row's height with one line of words, and what a second adds.
const ROW: f32 = 46.0;
const LINE: f32 = 18.0;
const COLORS: [(&str, u32); 6] = [
  ("White", 0x00FF_FFFF),
  ("Black", 0x0014_1518),
  ("Yellow", 0x00FF_D84D),
  ("Red", 0x00FF_6B57),
  ("Blue", 0x005A_B8FA),
  ("Green", 0x007B_E08A),
];

/// The title whose words are in the row.
pub struct Naming {
  clip: u32,
  field: Entity<TextField>,
  /// Typing goes on: it is taken back in one step.
  pub typed: bool,
  _typing: Subscription,
}

impl Editor {
  /// Puts a title at the playhead, over everything there, to be written.
  pub fn add_title(&mut self, cx: &mut Context<Self>) {
    let title = Title {
      text: "Title".into(),
      style: Style::Shadow,
      color: COLORS[0].1,
    };
    let at = self.at;
    let mut made = 0;
    self.change(|p| made = p.place_title(title, at), cx);
    self.selected = vec![made];
    self.name_now = true;
    cx.notify();
  }

  /// The one title that is chosen.
  fn chosen_title(&self) -> Option<(u32, Arc<Title>)> {
    let [id] = self.selected.as_slice() else {
      return None;
    };
    let (_, Clip { title, .. }) = self.project.clip(*id)?;
    Some((*id, title.clone()?))
  }

  /// Whether what is typed goes into a title.
  pub fn is_naming(&self, window: &Window, cx: &gpui::App) -> bool {
    let field = self.naming.as_ref().map(|n| n.field.focus_handle(cx));
    field.is_some_and(|f| f.is_focused(window))
  }

  /// The row's field holds the words of the title that is chosen now.
  fn follow_title(&mut self, id: u32, title: &Title, window: &mut Window, cx: &mut Context<Self>) {
    if self.naming.as_ref().is_none_or(|n| n.clip != id) {
      let style = TextFieldStyle {
        max_lines: 2,
        ..self.theme.search()
      };
      let field = cx.new(|cx| {
        TextField::new(style, window, cx)
          .multiline()
          .placeholder("Words over the picture")
      });
      let typing = cx.subscribe(&field, |this, field, e: &TextFieldEvent, cx| {
        if *e == TextFieldEvent::Changed {
          let text = field.read(cx).text().to_string();
          this.retitle(true, |t| t.text.clone_from(&text), cx);
        }
      });
      self.naming = Some(Naming {
        clip: id,
        field,
        typed: false,
        _typing: typing,
      });
    }
    let Some(field) = self.naming.as_ref().map(|n| n.field.clone()) else {
      return;
    };
    // Its first words, and those that were taken back.
    if field.read(cx).text() != title.text {
      field.update(cx, |f, cx| f.load_text(&title.text, cx));
    }
    if std::mem::take(&mut self.name_now) {
      let handle = field.focus_handle(cx);
      window.focus(&handle, cx);
      field.update(cx, TextField::select_everything);
    }
  }

  /// Changes the chosen title. What is `typed` in one go is one step back.
  fn retitle(&mut self, typed: bool, how: impl Fn(&mut Title), cx: &mut Context<Self>) {
    let Some((id, _)) = self.chosen_title() else {
      return;
    };
    let was = self.project.clone();
    self.project.change_only(&[id], |c| {
      if let Some(t) = &mut c.title {
        how(Arc::make_mut(t));
      }
    });
    if self.project == was {
      return;
    }
    let goes_on = typed && self.naming.as_ref().is_some_and(|n| n.typed);
    if !goes_on {
      self.history.keep(&was);
    }
    if let Some(n) = &mut self.naming {
      n.typed = typed;
    }
    self.changed(cx);
  }

  /// The row of the title that is chosen. It opens under the stage, and
  /// folds away with the last one it was for.
  pub fn title_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
    let chosen = self.chosen_title();
    let lines = chosen
      .as_ref()
      .map_or(0, |(_, t)| t.text.split('\n').count().clamp(1, 2));
    // Not while a picture is held: the stage would shrink under the hand.
    if self.hold.is_none() {
      self.row_high = if lines == 0 {
        0.0
      } else {
        ROW + LINE * (lines - 1) as f32
      };
    }
    let goal = self.row_high;
    let open = self.m.px("title:row", goal, SpringCfg::DEFAULT);
    if let Some((id, title)) = &chosen {
      self.follow_title(*id, title, window, cx);
      self.titled_last = Some(title.clone());
    } else if open < 1.0 {
      self.naming = None;
    }
    self.name_now = false;
    let (t, title) = (self.theme, self.titled_last.clone()?);
    let field = self.naming.as_ref()?.field.clone();
    let style = SegmentedStyle {
      behind: t.page,
      track: t.field,
      indicator: t.raised,
      indicator_shadow: Vec::new(),
      text: t.dim,
      text_selected: t.text,
      width: 210.0,
      height: 30.0,
      radius: 8.0,
      inset: 2.0,
      font_size: 12.5,
    };
    let styles = segmented(
      self,
      "title:style",
      &["Plain", "Shadow", "Plate"],
      title.style as usize,
      &style,
      cx,
      |this, i, cx| this.retitle(false, |t| t.style = Style::ALL[i], cx),
    );
    let colors: Vec<AnyElement> = COLORS
      .iter()
      .map(|(name, rgb)| self.swatch(name, *rgb, title.color == *rgb, cx))
      .collect();
    let row = div()
      .absolute()
      .left_0()
      .right_0()
      .bottom_0()
      .h(px(ROW.max(goal)))
      .px(px(12.))
      .flex()
      .items_center()
      .gap(px(14.))
      .child(
        div()
          .flex_1()
          .max_w(px(420.))
          .min_w(px(120.))
          .px(px(10.))
          .rounded(px(8.))
          .bg(t.field)
          .child(field),
      )
      .child(styles)
      .child(div().flex().gap(px(4.)).children(colors));
    let seen = (open / ROW).clamp(0.0, 1.0);
    Some(
      div()
        .relative()
        .flex_none()
        .h(px(open.max(0.0)))
        .overflow_hidden()
        .child(layer(row).opacity(seen))
        .into_any_element(),
    )
  }

  /// One of the colors words can have.
  fn swatch(
    &mut self,
    name: &'static str,
    rgb: u32,
    chosen: bool,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let (hover, press) = hp(self, name);
    let on = self.m.spring(
      ("swatch", rgb),
      f32::from(u8::from(chosen)),
      SpringCfg::SNAPPY,
    );
    if hover > 0.5 {
      self.hint = Some(name);
    }
    let el = div()
      .id(name)
      .size(px(26.))
      .rounded_full()
      .flex()
      .items_center()
      .justify_center()
      .border_2()
      .border_color(t.text.opacity(on.max(0.3 * hover)))
      .child(
        div()
          .size(px(16.))
          .rounded_full()
          .border_1()
          .border_color(t.text.opacity(0.25))
          .bg(gpui::rgb(rgb)),
      );
    let el = interactive(name, el, cx)
      .on_click(cx.listener(move |this, _, _, cx| this.retitle(false, |t| t.color = rgb, cx)));
    layer(el).scale(press_scale(press, 0.1)).into_any_element()
  }
}
