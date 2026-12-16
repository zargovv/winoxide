//! What surrounds the folder: the path, the places, the footer.

use std::path::Path;

use files_core::path::crumbs;
use files_core::{Place, format};
use gpui::{
  AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, MouseButton,
  MouseDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
  div, prelude::FluentBuilder as _, px,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale, scroll_area};
use look::{Face, Tone};

use crate::app::{Explorer, on_press};
use crate::drag::title;
use crate::menu::MenuOf;

pub const SIDEBAR: f32 = 200.0;
const TOOLBAR: f32 = 42.0;
const PLACE: f32 = 34.0;
const DRIVE: f32 = 52.0;
const GAP: f32 = 2.0;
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

  /// What is pinned, then the disks. A place keeps its line while others
  /// come, go or move: they glide, it fades.
  pub fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
    let t = self.theme;
    let mut content = div().relative();
    let mut y = 4.0;
    for place in self.places.clone() {
      // Pinned again while it was on its way out.
      self.leaving.retain(|l| l.path != place.path);
      let el = self.pin(&place, cx);
      content = content.child(self.settle(&place.path, y, PLACE, true, el));
      y += PLACE + GAP;
    }
    for place in std::mem::take(&mut self.leaving) {
      let key = side_key(&place.path);
      let at = self.m.value(key).unwrap_or(0.0);
      let el = self.pin(&place, cx);
      content = content.child(self.settle(&place.path, at, PLACE, false, el));
      if self.m.value(key.join(":in")).is_some_and(|v| v > 0.01) {
        self.leaving.push(place);
      } else {
        self.m.forget(key);
        self.m.forget(key.join(":in"));
      }
    }
    if self.places.is_empty() {
      content = content.child(
        div()
          .absolute()
          .top(px(y + 4.0))
          .left(px(12.))
          .right(px(12.))
          .text_size(px(12.))
          .text_color(t.faint)
          .child("Right-click a folder to pin it here"),
      );
      y += 40.0;
    }
    let rule = self.m.px("side-rule", y, SpringCfg::DEFAULT);
    content = content.child(
      layer(
        div()
          .absolute()
          .top(px(rule.floor() + 7.0))
          .left(px(10.))
          .right(px(10.))
          .h(px(1.))
          .bg(t.line),
      )
      .offset(0.0, rule - rule.floor()),
    );
    y += 16.0;
    for d in self.drives.clone() {
      let letter = title(&d.root);
      let glyph = if d.network { "network" } else { "disk" };
      let name = format!("{} ({letter})", d.label);
      let tall = if d.space.is_some() { DRIVE } else { PLACE };
      let el = self.place(glyph, name, &d.root, d.space, cx);
      content = content.child(self.settle(&d.root, y, tall, true, el));
      y += tall + GAP;
    }
    let content = content.h(px(y + 14.0)).mx(px(8.));
    let (handle, bars, style) = (self.side.clone(), self.bars.clone(), t.bars());
    let content = scroll_area(self, "side", &handle, &bars, &style, cx, content);
    div()
      .id("sidebar")
      .flex_none()
      .w(px(SIDEBAR))
      .on_mouse_down(
        MouseButton::Right,
        cx.listener(|this, e: &MouseDownEvent, _, cx| {
          this.open_menu(MenuOf::Side, e.position, cx);
        }),
      )
      .child(content)
  }

  fn pin(&mut self, place: &Place, cx: &Context<Self>) -> AnyElement {
    let glyph = match place.name.as_str() {
      "Home" => "home",
      "Desktop" => "desktop",
      "Downloads" => "downloads",
      "Documents" => "documents",
      "Pictures" => "pictures",
      "Music" => "music",
      "Videos" => "videos",
      _ => "folder",
    };
    self.place(glyph, place.name.clone(), &place.path, None, cx)
  }

  /// Puts a line of the sidebar at `y`, gliding there if it was elsewhere.
  fn settle(&mut self, path: &Path, y: f32, tall: f32, stays: bool, el: AnyElement) -> AnyElement {
    let key = side_key(path);
    let at = self.m.px(key, y, SpringCfg::DEFAULT);
    let shown = self.m.spring_from(
      key.join(":in"),
      0.0,
      f32::from(u8::from(stays)),
      SpringCfg::SNAPPY,
    );
    let line = div()
      .absolute()
      .top(px(at.round()))
      .left_0()
      .right_0()
      .h(px(tall))
      .child(
        layer(el)
          .offset((shown - 1.0) * 10.0, at - at.round())
          .opacity(shown.clamp(0.0, 1.0)),
      );
    line.into_any_element()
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
    let rest = mix(t.hover.opacity(hover), pill, here);
    let full = space
      .filter(|(total, _)| *total > 0)
      .map(|(total, free)| 1.0 - free as f32 / total as f32);
    let free = space.map(|(_, free)| format!("{} free", format::size(free)));
    let [to, middle, menu] = [(); 3].map(|()| path.to_path_buf());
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
          .h(px(if space.is_some() { DRIVE } else { PLACE }))
          .px(px(12.))
          .rounded(px(7.))
          .bg(if aimed { t.selected } else { rest }),
        cx,
      ),
      path,
      None,
      cx,
    )
    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
      if e.modifiers().control {
        this.open_tab(to.clone(), false, cx);
      } else {
        this.go(to.clone(), cx);
      }
    }))
    .on_mouse_down(
      MouseButton::Middle,
      cx.listener(move |this, _, _, cx| this.open_tab(middle.clone(), false, cx)),
    )
    .on_mouse_down(
      MouseButton::Right,
      cx.listener(move |this, e: &MouseDownEvent, _, cx| {
        cx.stop_propagation();
        this.open_menu(MenuOf::Place(menu.clone()), e.position, cx);
      }),
    )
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
}

fn side_key(path: &Path) -> Key {
  Key::new("side:").join(&path.to_string_lossy())
}
