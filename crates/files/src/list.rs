//! The folder: its heading, columns and rows.

use std::sync::Arc;

use files_core::format;
use files_core::groups::{self, Span};
use files_core::order::Column;
use files_core::selection::{Reach, Selection};
use files_core::views::{self, View};
use files_core::{Entry, sys};
use gpui::{
  AnyElement, AppContext as _, ClickEvent, Context, Focusable as _, InteractiveElement as _,
  IntoElement, MouseButton, MouseDownEvent, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, Window, div, img, prelude::FluentBuilder as _, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, scroll_area};
use look::{Face, Tone};

use crate::app::{Explorer, PATIENCE, Press, State, on_press};
use crate::drag::{Dragged, Ghost, describe, title};
use crate::folding::Fold;
use crate::menu::MenuOf;

const HEAD: f32 = 34.0;
const COLUMNS: [(&str, Column, f32); 3] = [
  ("Date modified", Column::Modified, 160.0),
  ("Type", Column::Type, 170.0),
  ("Size", Column::Size, 90.0),
];

impl Explorer {
  pub fn page(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
    self.lay_out(window);
    let heading = self.heading(cx);
    let heads = self.column_heads(cx);
    let list = self.rows(cx);
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == self.path);
    let t = self.theme;
    let body = Self::takes(
      div()
        .id("page")
        .relative()
        .flex_1()
        .min_h_0()
        .child(self.anchors.track("list"))
        .child(Self::view_wheel(cx)),
      &self.path,
      None,
      cx,
    )
    // A press in the list, rows too, takes the keys back from the search
    // field: Home, End and letters are the list's again.
    .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
      if this.search.read(cx).focus_handle(cx).is_focused(window) {
        window.focus(&this.focus, cx);
      }
    }))
    .on_mouse_down(
      MouseButton::Left,
      cx.listener(|this, e: &MouseDownEvent, _, cx| {
        // Rows stop this: only the empty part gets here.
        if !e.modifiers.control && !e.modifiers.shift {
          this.pick_none();
        }
        this.begin_sweep(e.position, this.picked.clone(), e.modifiers);
        cx.notify();
      }),
    )
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(|this, e: &MouseDownEvent, _, cx| {
        this.pick_none();
        this.open_menu(MenuOf::Folder, e.position, cx);
      }),
    )
    .child(div().absolute().inset_0().child(list))
    .when(aimed, |d| {
      d.child(
        div()
          .absolute()
          .inset(px(4.))
          .rounded(px(8.))
          .border_2()
          .border_color(t.accent),
      )
    });
    div()
      .size_full()
      .flex()
      .flex_col()
      .child(heading)
      .child(heads)
      .child(body)
      .into_any_element()
  }

  fn heading(&mut self, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let ready = matches!(self.state, State::Ready);
    let button = look::button(
      self,
      &t,
      "new",
      Face {
        glyph: Some("newfolder"),
        label: "New folder",
        tone: Tone::Quiet,
        enabled: ready,
      },
      cx,
      Self::new_folder,
    );
    let file = look::button(
      self,
      &t,
      "new-file",
      Face {
        glyph: Some("newfile"),
        label: "New file",
        tone: Tone::Quiet,
        enabled: ready,
      },
      cx,
      Self::new_file,
    );
    div()
      .flex_none()
      .h(px(58.))
      .px(px(20.))
      .flex()
      .items_center()
      .justify_between()
      .gap(px(16.))
      .child(
        // The folder itself: its menu is the one of where nothing is.
        div()
          .id("title")
          .min_w_0()
          .truncate()
          .text_size(px(20.))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .child(title(&self.path))
          .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, e: &MouseDownEvent, _, cx| {
              cx.stop_propagation();
              this.pick_none();
              this.open_menu(MenuOf::Folder, e.position, cx);
            }),
          ),
      )
      .child(
        div()
          .flex_none()
          .flex()
          .items_center()
          .gap(px(10.))
          .child(self.view_switch(cx))
          .child(button)
          .child(file),
      )
  }

  fn column_heads(&mut self, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    // What is no table needs no heads: they fold away.
    let open = f32::from(u8::from(self.view == View::Details));
    let open = self.m.spring("heads", open, SpringCfg::SNAPPY);
    let mut head = div()
      .flex_none()
      .h(px((HEAD * open).max(0.0).round()))
      .opacity(open.clamp(0.0, 1.0))
      .overflow_hidden()
      .px(px(8.))
      .flex()
      .border_b_1()
      .border_color(t.line)
      .child(self.head("Name", Column::Name, None, cx));
    for (name, column, width) in COLUMNS {
      head = head.child(self.head(name, column, Some(width), cx));
    }
    head
  }

  fn head(
    &mut self,
    name: &'static str,
    column: Column,
    width: Option<f32>,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key = format!("head:{name}");
    let (hover, _) = hp(self, &key);
    let sorted = self.sort.column == column;
    let shown = self.m.spring(
      Key::new("sorted:").join(name),
      f32::from(u8::from(sorted)),
      SpringCfg::SNAPPY,
    );
    let turn = self.m.spring(
      Key::new("turn:").join(name),
      if sorted && self.sort.descending {
        0.5
      } else {
        0.0
      },
      SpringCfg::DEFAULT,
    );
    let arrow = icon("arrow", 12.0, t.accent.opacity(shown.clamp(0.0, 1.0))).with_transformation(
      gpui::Transformation::rotate(gpui::percentage(turn.clamp(0.0, 1.0))),
    );
    interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h_full()
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(3.))
        .text_size(px(12.))
        .text_color(lithe::mix(t.dim, t.text, hover)),
      cx,
    )
    .map(|d| match width {
      Some(w) => d.flex_none().w(px(w)),
      None => d.flex_1().min_w_0(),
    })
    // Sizes are compared by their right edge.
    .when(column == Column::Size, gpui::Styled::flex_row_reverse)
    .on_click(on_press(cx, move |this, cx| this.sort_by(column, cx)))
    .child(name)
    .child(arrow)
    .into_any_element()
  }

  /// What to say instead of a list.
  fn instead(&self) -> Option<SharedString> {
    match &self.state {
      State::Failed(why) => Some(why.clone()),
      _ if !self.shown.is_empty() => None,
      State::Reading(since) if since.elapsed() < PATIENCE => Some("".into()),
      State::Reading(_) => {
        let disk = title(self.path.ancestors().last().unwrap_or(&self.path));
        Some(format!("Waiting for {disk} to answer. You can go elsewhere meanwhile.").into())
      }
      State::Ready if self.deep.is_looking() => {
        Some(format!("Looking for “{}” in subfolders", self.query.trim()).into())
      }
      State::Ready if !self.query.trim().is_empty() => {
        let query = self.query.trim();
        Some(format!("Nothing here or in subfolders matches “{query}”").into())
      }
      State::Ready if !self.entries.is_empty() => Some("Only hidden files here".into()),
      State::Ready => Some("This folder is empty".into()),
    }
  }

  fn rows(&mut self, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    if let Some(text) = self.instead() {
      let said = !text.is_empty();
      let p = self.m.spring_from(
        Key::from(("said", self.visit as usize)),
        0.0,
        f32::from(u8::from(said)),
        SpringCfg::DEFAULT,
      );
      let line = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(t.dim)
        .child(text);
      return layer(line)
        .opacity(p)
        .offset(0.0, (1.0 - p) * 6.0)
        .into_any_element();
    }
    let view = f32::from(self.list.bounds().size.height).max(720.0);
    let scrolled = (-f32::from(self.list.offset().y)).max(0.0);
    let l = self.layout.clone();
    let seen = l.seen(scrolled, view, self.shown.len());
    let first = seen.start;
    self.on_clipboard = crate::kept::within(&self.path);
    let fold = self.folding();
    let tall = l.height(self.shown.len());
    let tall = fold.as_ref().map_or(tall, |(f, _)| f.height().max(tall));
    let mut content = div().relative().w_full().h(px(tall));
    let near = scrolled - 128.0..scrolled + view + 128.0;
    for (at, band) in l.bands.iter().enumerate() {
      let y = fold.as_ref().and_then(|(f, p)| f.head(at, *p));
      let top = y.unwrap_or(band.y) - views::HEAD;
      if top + views::HEAD < near.start || top > near.end {
        continue;
      }
      if let Some(span) = self.spans.get(at).cloned() {
        content = content.child(self.group_head(&span, top, cx));
      }
    }
    let entries = self.entries.clone();
    if let Some((fold, p)) = &fold {
      content = content.children(self.folding_rows(fold, *p, &near, cx));
    }
    let seen = if fold.is_some() { 0..0 } else { seen };
    let wave = std::mem::take(&mut self.wave);
    for i in seen {
      let Some(entry) = self.shown.get(i).and_then(|e| entries.get(*e)) else {
        break;
      };
      let row = if self.view == View::Details {
        self.row(entry, cx)
      } else {
        self.tile(entry, i, cx)
      };
      let row = wave.carry(self, (i - first) / l.columns, row);
      let (left, top) = l.at(i);
      content = content.child(
        div()
          .absolute()
          .top(px(top))
          .left(px(left))
          .w(px(l.wide))
          .h(px(l.tall))
          .child(row),
      );
    }
    self.wave = wave;
    self.looks.ask();
    // One mark for the one chosen, which slides to the next.
    let one = (self.picked.len() == 1 && self.view == View::Details)
      .then(|| self.picked.lead())
      .flatten();
    let one = one.and_then(|n| self.shown.iter().position(|i| entries[*i].name == n));
    let glide = self.marked == (self.visit, self.sort, entries.len());
    self.marked = (self.visit, self.sort, entries.len());
    let mark = look::marker(self, &t, one.map(|i| l.at(i).1 - l.top), l.tall, glide);
    content = content.child(
      div()
        .absolute()
        .top(px(l.top))
        .left(px(views::SIDE))
        .children(mark),
    );
    content = content.children(self.swept());
    let (handle, bars, style) = (self.list.clone(), self.bars.clone(), t.bars());
    scroll_area(self, "files", &handle, &bars, &style, cx, content)
  }

  /// The fold on its way, and how far it is. Gone once it is there, or once
  /// what it was made of is.
  fn folding(&mut self) -> Option<(Fold, f32)> {
    let fold = self.fold.now.take()?;
    if !Arc::ptr_eq(&fold.entries, &self.entries) || self.view_changed(&fold) {
      return None;
    }
    let key = Key::from(("fold", fold.n as usize));
    let p = self.m.spring_from(key, 0.0, 1.0, SpringCfg::DEFAULT);
    if self.m.is_settled(key) && p > 0.999 {
      self.m.forget(key);
      return None;
    }
    self.fold.now = Some(fold.clone());
    Some((fold, p))
  }

  /// Another view or width has other places than the fold knows.
  fn view_changed(&self, fold: &Fold) -> bool {
    let (a, b) = (&fold.to.layout(), &self.layout);
    a.view != b.view || a.columns != b.columns || (a.wide - b.wide).abs() > 0.5
  }

  /// The rows while a group folds: on their way, and those going or coming
  /// fading.
  fn folding_rows(
    &mut self,
    fold: &Fold,
    p: f32,
    near: &std::ops::Range<f32>,
    cx: &mut Context<Self>,
  ) -> Vec<AnyElement> {
    let entries = self.entries.clone();
    let l = self.layout.clone();
    let mut rows = Vec::new();
    for e in fold.seen(near) {
      let (Some((x, y, seen)), Some(entry)) = (fold.place(e, p), entries.get(e)) else {
        continue;
      };
      if y + l.tall < near.start || y > near.end || seen < 0.01 {
        continue;
      }
      let row = if self.view == View::Details {
        self.row(entry, cx)
      } else {
        self.tile(entry, fold.index(e).unwrap_or(0), cx)
      };
      rows.push(
        div()
          .absolute()
          .top(px(y))
          .left(px(x))
          .w(px(l.wide))
          .h(px(l.tall))
          .child(layer(row).opacity(seen))
          .into_any_element(),
      );
    }
    rows
  }

  /// A group's heading: what it has in common, how many there are, and what
  /// folds it.
  fn group_head(&mut self, span: &Span, top: f32, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let today = sys::day(std::time::SystemTime::now());
    let name = groups::label(span, today, sys::long_date);
    let key = format!("group:{name}");
    let (hover, press) = hp(self, &key);
    let open = self.m.spring(
      Key::from(("group-open", self.visit as usize)).join(&name),
      f32::from(u8::from(!self.fold.shut.contains(&span.kind))),
      SpringCfg::SNAPPY,
    );
    let turn = gpui::Transformation::rotate(gpui::radians(open * std::f32::consts::FRAC_PI_2));
    let kind = span.kind.clone();
    let head = interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .h(px(30.))
        .pl(px(6.))
        .pr(px(10.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(6.))
        .occlude()
        .bg(t.row.opacity(hover * 0.8))
        .child(icon("chevron", 12.0, t.dim).with_transformation(turn))
        .child(
          div()
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(t.text)
            .child(name),
        )
        .child(
          div()
            .text_size(px(12.))
            .text_color(t.faint)
            .child(span.count.to_string()),
        ),
      cx,
    )
    .on_click(on_press(cx, move |this, cx| this.fold_group(&kind, cx)));
    div()
      .absolute()
      .top(px(top))
      .left(px(views::SIDE))
      .right(px(views::SIDE))
      .h(px(views::HEAD))
      .flex()
      .items_end()
      .pb(px(4.))
      .gap(px(10.))
      .child(layer(head).scale(lithe::press_scale(press, 0.03)))
      .child(div().flex_1().h(px(1.)).mb(px(14.)).bg(t.line))
      .into_any_element()
  }

  /// On what was cut or copied: which of the two, faded in and out.
  pub fn badge(&mut self, entry: &Entry, side: f32) -> Option<AnyElement> {
    let t = self.theme;
    let (names, cut) = &self.on_clipboard;
    let (on, cut) = (names.contains(&entry.name), *cut);
    let p = self.m.spring(
      Key::from(("kept", self.visit as usize)).join(&entry.key()),
      f32::from(u8::from(on)),
      SpringCfg::SNAPPY,
    );
    (p > 0.01).then(|| {
      let glyph = if cut { "cut" } else { "copy" };
      let mark = div()
        .size(px(side + 4.0))
        .rounded_full()
        .bg(t.page)
        .flex()
        .items_center()
        .justify_center()
        .child(
          div()
            .size(px(side))
            .rounded_full()
            .bg(t.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(glyph, side * 0.66, gpui::white())),
        );
      div()
        .absolute()
        .right(px(-side * 0.4))
        .bottom(px(-side * 0.35))
        .child(layer(mark).scale(0.5 + 0.5 * p).opacity(p.clamp(0.0, 1.0)))
        .into_any_element()
    })
  }

  /// How far an entry's picture fades for being cut, as in Windows.
  pub fn cut_fade(&mut self, entry: &Entry) -> f32 {
    let cut = self.on_clipboard.1 && self.on_clipboard.0.contains(&entry.name);
    let p = self.m.spring(
      Key::from(("cut", self.visit as usize)).join(&entry.key()),
      f32::from(u8::from(cut)),
      SpringCfg::SNAPPY,
    );
    1.0 - 0.55 * p
  }

  fn row(&mut self, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
    let t = self.theme;
    let faint = self.is_faint(&entry.name, entry.folder, entry.hidden);
    let path = self.path.join(&entry.name);
    let key = format!("file:{}", entry.key());
    let (hover, _) = hp(self, &key);
    let picked = self.picked.has(&entry.name);
    let lit = self.m.spring(
      Key::from(("lit", self.visit as usize)).join(&entry.key()),
      f32::from(u8::from(picked)),
      SpringCfg::SNAPPY,
    );
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == path);
    let (picture, kind) = self.pictures.of(entry, &path);
    let picture = picture.map_or_else(
      || {
        let glyph = if entry.folder { "folder" } else { "file" };
        icon(glyph, 18.0, t.faint).into_any_element()
      },
      |i| img(i).size(px(18.)).into_any_element(),
    );
    let name = self.name(entry);
    let renaming = self.renaming.as_ref().is_some_and(|r| r.name == entry.name);
    let quiet = |width: f32, text: SharedString| {
      div()
        .flex_none()
        .w(px(width))
        .px(px(12.))
        .truncate()
        .text_size(px(12.))
        .text_color(t.dim)
        .child(text)
    };
    let modified = entry.modified.map(sys::when).unwrap_or_default();
    let faded = self.cut_fade(entry);
    let size = if entry.folder {
      String::new()
    } else {
      format::size(entry.size)
    };
    let mut row = interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .size_full()
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(t.accent.opacity(f32::from(u8::from(aimed))))
        .bg(look::row_fill(&t, if aimed { 1.0 } else { lit }, hover)),
      cx,
    )
    .child(
      div()
        .flex_1()
        .min_w_0()
        .pl(px(11.))
        .flex()
        .h_full()
        .items_center()
        .when(faint, |d| d.opacity(0.6))
        .child(
          // What files are dragged by.
          div()
            .when(renaming, gpui::Styled::flex_1)
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .on_mouse_down(
              MouseButton::Left,
              cx.listener(|this, _, _, _| this.press = Press::Name),
            )
            .child(
              div()
                .flex_none()
                .relative()
                .child(div().opacity(faded).child(picture))
                .children(self.badge(entry, 13.0)),
            )
            .child(name),
        )
        .children(self.beside(entry).filter(|_| !renaming)),
    )
    .child(quiet(COLUMNS[0].2, modified.into()))
    .child(quiet(COLUMNS[1].2, kind))
    .child(quiet(COLUMNS[2].2, size.into()).text_right());
    if renaming {
      return row.into_any_element();
    }
    if entry.folder {
      row = Self::takes(row, &path, Some("list"), cx);
    }
    self.pressable_row(row, entry, path, picked, cx)
  }

  /// Selecting, opening, the menu, and dragging.
  pub fn pressable_row(
    &self,
    row: gpui::Stateful<gpui::Div>,
    entry: &Entry,
    path: std::path::PathBuf,
    picked: bool,
    cx: &Context<Self>,
  ) -> AnyElement {
    let [down, up, menu] = [(); 3].map(|()| entry.name.clone());
    let tab = entry.folder.then_some(path);
    let theme = self.theme;
    row
      .when_some(tab, |row, to| {
        row.on_mouse_down(
          MouseButton::Middle,
          cx.listener(move |this, _, _, cx| this.open_tab(to.clone(), false, cx)),
        )
      })
      .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
          cx.stop_propagation();
          let named = this.press == Press::Name;
          let before = this.picked.clone();
          let taken = before.has(&down);
          let reach = if e.modifiers.shift {
            Reach::Range
          } else if e.modifiers.control {
            Reach::Toggle
          } else if taken {
            // Maybe the start of dragging all of them: decided on release.
            return;
          } else {
            Reach::Only
          };
          this.pick(&down, reach, cx);
          // Beside the name a row is as good as empty: a box begins there.
          if !named && !taken {
            let before = match reach {
              Reach::Only => Selection::default(),
              Reach::Toggle | Reach::Range => before,
            };
            this.begin_sweep(e.position, before, e.modifiers);
          }
        }),
      )
      .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
        let m = e.modifiers();
        if this.press == Press::Boxed || m.control || m.shift {
          return;
        }
        if e.click_count() == 2 {
          this.open_selected(cx);
        } else if e.click_count() == 1 {
          this.pick(&up, Reach::Only, cx);
        }
      }))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
          cx.stop_propagation();
          if !this.picked.has(&menu) {
            this.pick(&menu, Reach::Only, cx);
          }
          this.open_menu(MenuOf::Selection, e.position, cx);
        }),
      )
      .when(picked && !self.sweeping(), |row| {
        row.on_drag(Dragged(self.paths.clone()), move |d, offset, _, cx| {
          let text = describe(&d.0);
          cx.new(|_| Ghost {
            text,
            theme,
            offset,
          })
        })
      })
      .into_any_element()
  }

  /// Beside a name: what it was while it gets another, or where a search
  /// found it, further down.
  fn beside(&self, entry: &Entry) -> Option<gpui::Div> {
    let text = match self.new_name(entry) {
      Some(_) => format!("was {}", entry.label),
      None => entry.place()?.into_owned(),
    };
    let line = div().flex_1().min_w_0().pl(px(12.)).truncate();
    let line = line.text_size(px(12.)).text_color(self.theme.faint);
    Some(line.child(text))
  }

  pub fn name(&self, entry: &Entry) -> AnyElement {
    let t = self.theme;
    if let Some(r) = self.renaming.as_ref().filter(|r| r.name == entry.name) {
      return div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(t.page)
        .border_1()
        .border_color(t.accent)
        .child(self.anchors.track("rename"))
        .child(div().flex_1().min_w_0().child(r.field.clone()))
        .into_any_element();
    }
    let new = self.new_name(entry);
    div()
      .min_w_0()
      .truncate()
      .when(new.is_some(), |d| d.text_color(t.accent))
      .child(new.unwrap_or(&entry.label).clone())
      .into_any_element()
  }
}
