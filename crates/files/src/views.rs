//! How the folder is shown: the switch for it, and the views made of pictures.

use files_core::Entry;
use files_core::groups::{Group, Kind};
use files_core::views::{self, Layout, View};
use gpui::{
  AnyElement, AppContext as _, Context, Corners, DispatchPhase, Edges, InteractiveElement as _,
  IntoElement, MouseButton, ParentElement as _, ScrollEvent, SharedString,
  StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, img, point,
  prelude::FluentBuilder as _, px, size,
};
use lithe::widgets::icon;
use lithe::{Key, SELECTED_CONTRAST, SpringCfg, distinct, hp, interactive, layer, mix};

use crate::app::{Explorer, Press, on_press};
use crate::chrome::SIDEBAR;
use crate::folding::{Fold, Shot};
use crate::thumbs::Found;

/// So much turning of the wheel is a step to the next view.
const TURN: f32 = 40.0;
/// Farther than this, an entry doesn't travel: that would only be a blur.
const FAR: f32 = 900.0;

#[must_use]
pub fn glyph(view: View) -> &'static str {
  match view {
    View::Details => "details",
    View::Grid => "grid",
    View::Large => "large",
  }
}

#[must_use]
pub fn shortcut(view: View) -> &'static str {
  match view {
    View::Details => "Ctrl+Shift+1",
    View::Grid => "Ctrl+Shift+2",
    View::Large => "Ctrl+Shift+3",
  }
}

/// The side of the pictures.
fn side(view: View) -> f32 {
  match view {
    View::Details => 18.0,
    View::Grid => 80.0,
    View::Large => 144.0,
  }
}

/// How large a picture is drawn: whole, and never larger than it is.
fn fitted((wide, tall): (f32, f32), side: f32, scale: f32) -> (f32, f32) {
  let (wide, tall) = (wide / scale, tall / scale);
  let less = (side / wide.max(tall).max(1.0)).min(1.0);
  ((wide * less).max(1.0), (tall * less).max(1.0))
}

impl Explorer {
  /// Where everything is in this frame.
  pub fn lay_out(&mut self, window: &Window) {
    // Known before the list has been drawn, and while the window is resized.
    let width = f32::from(window.viewport_size().width) - SIDEBAR;
    let layout = Layout::new(self.view, width);
    self.layout = if self.spans.is_empty() {
      layout
    } else {
      layout.banded(self.spans.iter().map(|s| (s.start, s.len)))
    };
    self.scale = window.scale_factor();
  }

  /// Puts this folder's entries, and those of the folders below, in groups.
  pub fn group_by(&mut self, group: Group, cx: &mut Context<Self>) {
    if group == self.group {
      return;
    }
    views::set_grouping(&self.path, group);
    cx.background_spawn(async {
      if let Err(e) = views::save_groups() {
        eprintln!("explorer: the groups aren't remembered: {e}");
      }
    })
    .detach();
    self.group = group;
    self.fold.shut.clear();
    self.refilter();
    cx.notify();
  }

  /// Folds a group away, or opens it again.
  pub fn fold_group(&mut self, kind: &Kind, cx: &mut Context<Self>) {
    let from = Shot::of(self.layout.clone(), &self.shown);
    if let Some(at) = self.fold.shut.iter().position(|k| k == kind) {
      self.fold.shut.remove(at);
    } else {
      self.fold.shut.push(kind.clone());
    }
    self.refilter();
    let banded = self
      .layout
      .clone()
      .banded(self.spans.iter().map(|s| (s.start, s.len)));
    let to = Shot::of(banded, &self.shown);
    // One still on its way stops where it is, and this one goes on from there.
    let before = self.fold.now.take().and_then(|f| {
      let p = self.m.value(Key::from(("fold", f.n as usize)))?;
      Some((f, p))
    });
    self.fold.count += 1;
    let (n, entries) = (self.fold.count, self.entries.clone());
    self.fold.now = Some(Fold::new(n, (from, to), entries, before));
    cx.notify();
  }

  /// Shows this folder, and those below it, another way.
  pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
    if view == self.view {
      return;
    }
    views::set(&self.path, view);
    cx.background_spawn(async {
      if let Err(e) = views::save() {
        eprintln!("explorer: the views aren't remembered: {e}");
      }
    })
    .detach();
    let (was, tall) = (self.layout.clone(), self.view_height());
    let down = -f32::from(self.list.offset().y);
    // What is selected stays in view if it was, or else what is at the top.
    let in_view = |i: &usize| (down - was.tall..down + tall).contains(&was.at(*i).1);
    let top = ((down / was.tall).max(0.0) as usize) * was.columns;
    let keep = self.lead_at().filter(in_view).unwrap_or(top);
    let now = Layout::new(view, was.wide * was.columns as f32 + views::SIDE * 2.0);
    let now = now.banded(was.bands.iter().map(|b| (b.start, b.len)));
    let at = (was.at(keep).1 - down).min(tall - now.tall).max(0.0);
    let most = (now.height(self.shown.len()) - tall).max(0.0);
    let down = if down <= 0.0 && keep == 0 {
      0.0
    } else {
      (now.at(keep).1 - at).clamp(0.0, most)
    };
    self.undo_sweep();
    self.sweep = None;
    (self.view, self.layout) = (view, now);
    self.placed = Some((down, 0));
    self.wave.begin();
    cx.notify();
  }

  /// The wheel with Ctrl: to larger pictures and back.
  pub fn view_wheel(cx: &Context<Self>) -> AnyElement {
    let this = cx.entity().downgrade();
    canvas(
      |_, _, _| {},
      move |bounds, (), window, _| {
        window.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
          let ours = phase == DispatchPhase::Capture && e.modifiers.control;
          if !ours || !bounds.contains(&e.position) {
            return;
          }
          // Nothing scrolls meanwhile.
          cx.stop_propagation();
          let by = f32::from(e.delta.pixel_delta(px(20.)).y);
          // The window may be closing.
          let _ = this.update(cx, |this, cx| this.turn_view(by, cx));
        });
      },
    )
    .absolute()
    .size_full()
    .into_any_element()
  }

  fn turn_view(&mut self, by: f32, cx: &mut Context<Self>) {
    // Turning back begins anew.
    if self.turned * by < 0.0 {
      self.turned = 0.0;
    }
    self.turned += by;
    if self.turned.abs() < TURN {
      return;
    }
    let next = self.view.beside(if self.turned > 0.0 { 1 } else { -1 });
    self.turned = 0.0;
    if let Some(next) = next {
      self.set_view(next, cx);
    }
  }

  /// One of three, marked by a pill that slides there.
  pub fn view_switch(&mut self, cx: &Context<Self>) -> AnyElement {
    const CELL: f32 = 32.0;
    const INSET: f32 = 2.0;
    let t = self.theme;
    let at = self
      .m
      .spring("view", self.view as usize as f32, SpringCfg::DEFAULT);
    let pill = distinct(t.raised, t.field, t.page, SELECTED_CONTRAST);
    let mut cells = div().absolute().inset_0().px(px(INSET)).flex();
    for view in View::ALL {
      let key = format!("view:{}", view.name());
      let (hover, _) = hp(self, &key);
      let on = self.m.spring(
        Key::new(&key).join(":on"),
        f32::from(u8::from(view == self.view)),
        SpringCfg::SNAPPY,
      );
      let ink = mix(mix(t.dim, t.text, hover * 0.6), t.text, on);
      let cell = div()
        .id(SharedString::from(key.clone()))
        .w(px(CELL))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(glyph(view), 16.0, ink))
        .on_click(on_press(cx, move |this, cx| this.set_view(view, cx)));
      cells = cells.child(interactive(&key, cell, cx));
    }
    div()
      .relative()
      .flex_none()
      .w(px(CELL * View::ALL.len() as f32 + INSET * 2.0))
      .h(px(30.))
      .rounded(px(7.))
      .bg(t.field)
      .child(
        // Painted where it is: laid out, it would slide in whole pixels.
        canvas(
          |_, _, _| {},
          move |b, (), window, _| {
            let pill_at = gpui::Bounds::new(
              point(b.origin.x + px(INSET + CELL * at), b.origin.y + px(INSET)),
              size(px(CELL), b.size.height - px(INSET * 2.0)),
            );
            let mut quad = fill(pill_at, pill.fill).corner_radii(Corners::all(px(5.)));
            if let Some(edge) = pill.outline {
              quad = quad.border_widths(Edges::all(px(1.))).border_color(edge);
            }
            window.paint_quad(quad);
          },
        )
        .absolute()
        .inset_0(),
      )
      .child(cells)
      .into_any_element()
  }

  /// An entry as its picture, with its name below. It travels to another
  /// place rather than turning up there.
  pub fn tile(&mut self, entry: &Entry, i: usize, cx: &mut Context<Self>) -> AnyElement {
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
    let renaming = self.renaming.as_ref().is_some_and(|r| r.name == entry.name);
    let side = side(self.view);
    let picture = self.portrait(entry, &path, i, side);
    let faded = self.cut_fade(entry);
    let badge = self.badge(entry, 20.0);
    let held = cx.listener(|this: &mut Self, _: &gpui::MouseDownEvent, _, _| {
      this.press = Press::Name;
    });
    let name = if renaming {
      self.name(entry)
    } else {
      div()
        .max_w_full()
        .max_h(px(32.))
        .line_clamp(2)
        .text_ellipsis()
        .text_center()
        .text_size(px(12.))
        .line_height(px(16.))
        .when(self.new_name(entry).is_some(), |d| d.text_color(t.accent))
        .child(self.new_name(entry).unwrap_or(&entry.label).clone())
        .on_mouse_down(
          MouseButton::Left,
          cx.listener(|this, _, _, _| this.press = Press::Name),
        )
        .into_any_element()
    };
    let edge = if aimed { 1.0 } else { 0.5 * lit };
    let mut tile = interactive(
      &key,
      div()
        .id(SharedString::from(key.clone()))
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .pt(px(7.))
        .px(px(5.))
        .rounded(px(8.))
        .border_1()
        .border_color(t.accent.opacity(edge))
        .bg(look::row_fill(&t, if aimed { 1.0 } else { lit }, hover)),
      cx,
    )
    .child(
      div()
        .flex_none()
        .h(px(side))
        .flex()
        .items_center()
        .justify_center()
        .when(faint, |d| d.opacity(0.6))
        .child(
          div()
            .id("picture")
            .relative()
            .on_mouse_down(MouseButton::Left, held)
            .child(div().opacity(faded).child(picture))
            .children(badge),
        ),
    )
    .child(
      div()
        .w_full()
        .flex()
        .justify_center()
        .when(faint, |d| d.opacity(0.6))
        .child(name),
    );
    let tile = if renaming {
      tile.into_any_element()
    } else {
      if entry.folder {
        tile = Self::takes(tile, &path, Some("list"), cx);
      }
      self.pressable_row(tile, entry, path, picked, cx)
    };
    let (x, y) = self.travel(entry, i);
    layer(div().size_full().p(px(2.)).child(tile))
      .offset(x, y)
      .into_any_element()
  }

  /// How far an entry still is from its place.
  fn travel(&mut self, entry: &Entry, i: usize) -> (f32, f32) {
    let to = self.layout.at(i);
    let key = Key::from(("at", self.visit as usize * 4 + self.view as usize)).join(&entry.key());
    // A fold moves it itself.
    let folding = self.fold.now.is_some();
    let mut off = |key: Key, to: f32| {
      if folding || self.m.value(key).is_some_and(|now| (now - to).abs() > FAR) {
        self.m.set(key, to);
      }
      self.m.px(key, to, SpringCfg::DEFAULT) - to
    };
    (off(key.join(":x"), to.0), off(key.join(":y"), to.1))
  }

  /// What a file looks like, or a sign for it until that is known.
  fn portrait(&mut self, entry: &Entry, path: &std::path::Path, i: usize, side: f32) -> AnyElement {
    let t = self.theme;
    let top = self.layout.at(i).1 + f32::from(self.list.offset().y);
    let in_view = top + self.layout.tall > 0.0 && top < self.view_height().max(1.0);
    let sharp = (side * self.scale).round() as u32;
    let shown = self.looks.of(path, entry, sharp, in_view);
    let sign = |ink: f32| {
      let glyph = if entry.folder { "folder" } else { "file" };
      icon(glyph, side * 0.6, t.faint.opacity(t.faint.a * ink))
    };
    let shown = match shown {
      Found::Picture(shown) => shown,
      Found::Awaited => return sign(1.0).into_any_element(),
      // Then at least what all of its kind look like.
      Found::Nothing => {
        return match self.pictures.of(entry, path).0 {
          Some(kind) => img(kind).size(px(32.)).into_any_element(),
          None => sign(1.0).into_any_element(),
        };
      }
    };
    let (wide, tall) = fitted((shown.wide, shown.tall), side, self.scale);
    let come = if shown.comes {
      let key = Key::from(("look", self.view as usize)).join(&path.to_string_lossy());
      self.m.spring_from(key, 0.0, 1.0, SpringCfg::SNAPPY)
    } else {
      1.0
    };
    let picture = img(shown.picture)
      .w(px(wide))
      .h(px(tall))
      .when(shown.own, |i| i.rounded(px(4.)));
    if come > 0.995 {
      return picture.into_any_element();
    }
    let center = || {
      div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
    };
    div()
      .relative()
      .size(px(side))
      .child(center().child(sign((1.0 - come).max(0.0))))
      .child(layer(center().child(picture)).opacity(come.clamp(0.0, 1.0)))
      .into_any_element()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_picture_is_drawn_whole_and_no_larger_than_it_is() {
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.01;
    assert!(near(fitted((200.0, 100.0), 64.0, 1.0), (64.0, 32.0)));
    assert!(near(fitted((192.0, 96.0), 128.0, 1.5), (128.0, 64.0)));
    assert!(near(fitted((32.0, 32.0), 128.0, 1.0), (32.0, 32.0)));
    assert!(near(fitted((900.0, 1.0), 64.0, 1.0), (64.0, 1.0)));
  }
}
