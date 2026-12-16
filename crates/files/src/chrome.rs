//! What surrounds the folder: title bar with the path, places, footer, menu.

use std::path::Path;

use files_core::format;
use files_core::job::Job;
use files_core::path::crumbs;
use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, div,
  prelude::FluentBuilder as _, px,
};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale, scroll_area};
use look::{Face, Menu, MenuItem, Tone};

use crate::app::{Explorer, MenuOf, on_press};
use crate::drag::title;

const SIDEBAR: f32 = 200.0;
const TITLE_BAR: f32 = 44.0;
const PLACE: f32 = 34.0;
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
      .bg(t.hover.opacity(t.hover.a * 2.0 * hover));
    let button = if enabled {
      interactive(key, button, cx).on_click(on_press(cx, act))
    } else {
      button
    };
    layer(button.child(icon(key, 17.0, ink)))
      .scale(press_scale(press, 0.08))
      .into_any_element()
  }

  pub fn title_bar(&mut self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let captions = cfg!(target_os = "windows").then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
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
      .relative()
      .flex_none()
      .h(px(TITLE_BAR))
      .child(
        div()
          .absolute()
          .inset_0()
          .window_control_area(WindowControlArea::Drag),
      )
      .child(
        div()
          .absolute()
          .left(px(12.))
          .right(px(caption_width() + 16.0))
          .top_0()
          .bottom_0()
          .flex()
          .items_center()
          .child(div().flex_none().w(px(SIDEBAR - 12.)).child(steps))
          .child(address)
          .child(
            div()
              .flex_none()
              .ml(px(10.))
              .w(px(210.))
              .h(px(30.))
              .px(px(10.))
              .flex()
              .items_center()
              .gap(px(8.))
              .rounded(px(8.))
              .bg(t.field)
              .occlude()
              .child(icon("search", 15.0, t.dim))
              .child(div().flex_1().min_w_0().child(self.search.clone())),
          ),
      )
      .children(captions)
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
            t.hover.opacity(t.hover.a * 2.0 * hover)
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

  pub fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let mut column = div().px(px(8.)).pt(px(4.)).pb(px(14.)).flex().flex_col();
    for place in self.places.clone() {
      let glyph = match place.name.as_str() {
        "Desktop" => "desktop",
        "Downloads" => "downloads",
        "Documents" => "documents",
        "Pictures" => "pictures",
        "Music" => "music",
        "Videos" => "videos",
        _ => "home",
      };
      column = column.child(self.place(glyph, place.name, &place.path, None, cx));
    }
    column = column.child(div().h(px(1.)).mx(px(10.)).my(px(8.)).bg(t.line));
    for d in self.drives.clone() {
      let letter = title(&d.root);
      let glyph = if d.network { "network" } else { "disk" };
      let name = format!("{} ({letter})", d.label);
      column = column.child(self.place(glyph, name, &d.root, d.space, cx));
    }
    let (handle, bars, style) = (self.side.clone(), self.bars.clone(), t.bars());
    let content = scroll_area(self, "side", &handle, &bars, &style, cx, column);
    div().flex_none().w(px(SIDEBAR)).child(content)
  }

  fn place(
    &mut self,
    glyph: &'static str,
    name: String,
    path: &Path,
    space: Option<(u64, u64)>,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key = format!("place:{}", path.display());
    let (hover, press) = hp(self, &key);
    let here = self.m.spring(
      lithe::Key::new("here:").join(&key),
      f32::from(u8::from(path == self.path)),
      SpringCfg::SNAPPY,
    );
    let aimed = self.aim.as_ref().is_some_and(|a| a.to == *path);
    let pill = lithe::distinct(t.page, t.base, t.base, 1.15).fill;
    let ink = mix(t.dim, t.text, here.max(hover));
    let rest = mix(t.hover.opacity(t.hover.a * hover), pill, here);
    let full = space
      .filter(|(total, _)| *total > 0)
      .map(|(total, free)| 1.0 - free as f32 / total as f32);
    let free = space.map(|(_, free)| format!("{} free", format::size(free)));
    let to = path.to_path_buf();
    let label = div()
      .flex_1()
      .min_w_0()
      .child(div().truncate().child(name))
      .when_some(free, |d, free| {
        d.child(div().text_size(px(11.)).text_color(t.faint).child(free))
      })
      .when_some(full, |d, full| {
        // The scale of one blue the Task Manager uses for load.
        d.child(
          div().mt(px(3.)).h(px(3.)).rounded_full().bg(t.field).child(
            div()
              .h_full()
              .w(gpui::relative(full.clamp(0.0, 1.0)))
              .rounded_full()
              .bg(t.heat.opacity(0.35 + 0.65 * full.clamp(0.0, 1.0))),
          ),
        )
      });
    Self::takes(
      interactive(
        &key,
        div()
          .id(SharedString::from(key.clone()))
          .relative()
          .flex_none()
          .h(px(if space.is_some() { 52. } else { PLACE }))
          .mb(px(2.))
          .px(px(12.))
          .rounded(px(7.))
          .bg(if aimed { t.selected } else { rest }),
        cx,
      ),
      path,
      None,
      cx,
    )
    .on_click(on_press(cx, move |this, cx| this.go(to.clone(), cx)))
    .child(
      div()
        .absolute()
        .left_0()
        .top(gpui::relative(0.5))
        .mt(px(-8.))
        .w(px(3.))
        .h(px(16.))
        .rounded_full()
        .bg(t.accent.opacity(here.clamp(0.0, 1.0))),
    )
    .child(
      layer(
        div()
          .size_full()
          .flex()
          .items_center()
          .gap(px(11.))
          .text_color(ink)
          .child(icon(glyph, 18.0, mix(ink, t.accent, here)).flex_none())
          .child(label),
      )
      .scale(press_scale(press, 0.03)),
    )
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

  pub fn context_menu(&mut self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
    // While it folds away it is still about the same.
    let of = self.menu.unwrap_or(self.menu_was);
    let hide = if self.hidden {
      "Hide hidden files"
    } else {
      "Show hidden files"
    };
    let items = match of {
      MenuOf::Selection => vec![
        MenuItem::new("open", "Open"),
        MenuItem::new("cut", "Cut").apart(),
        MenuItem::new("copy", "Copy"),
        MenuItem::new("rename", "Rename"),
        MenuItem::new("trash", "Delete"),
        MenuItem::new("window", "Show in Windows Explorer").apart(),
      ],
      MenuOf::Folder => vec![
        MenuItem::new("paste", "Paste"),
        MenuItem::new("newfolder", "New folder"),
        MenuItem::new("hidden", hide).apart(),
        MenuItem::new("window", "Open in Windows Explorer"),
      ],
    };
    let menu = Menu {
      open: self.menu.is_some(),
      at: self.menu_at,
      track: self.anchors.track("menu").into_any_element(),
    };
    let t = self.theme;
    look::menu(self, &t, menu, &items, window, cx, |this, i, window, cx| {
      let Some(of) = this.menu.take() else { return };
      match (of, i) {
        (MenuOf::Selection, 0) => this.open_selected(cx),
        (MenuOf::Selection, 1) => this.keep(true, cx),
        (MenuOf::Selection, 2) => this.keep(false, cx),
        (MenuOf::Selection, 3) => this.rename(window, cx),
        (MenuOf::Selection, 4) => this.recycle(cx),
        (MenuOf::Selection, _) => {
          if let Some(path) = this.paths.first().cloned() {
            this.start(Job::Reveal(path), cx);
          }
        }
        (MenuOf::Folder, 0) => this.paste(cx),
        (MenuOf::Folder, 1) => this.new_folder(cx),
        (MenuOf::Folder, 2) => this.toggle_hidden(cx),
        (MenuOf::Folder, _) => this.start(Job::Open(this.path.clone()), cx),
      }
    })
  }
}
