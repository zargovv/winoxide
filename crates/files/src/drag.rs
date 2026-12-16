//! Dragging files: within the window by gpui, beyond it by a helper process.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use files_core::job::Job;
use files_core::path::{Effect, Held, crumbs, drop_effect};
use files_core::{format, sys};
use gpui::{
  Bounds, Context, DragMoveEvent, ExternalPaths, InteractiveElement, IntoElement,
  ParentElement as _, Pixels, Point, Render, Styled as _, Window, div, px,
};
use look::{FONT, Theme};

use crate::app::Explorer;

/// Files on their way, from this window.
#[derive(Clone)]
pub struct Dragged(pub Arc<Vec<PathBuf>>);

/// What letting go now would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Aim {
  pub to: PathBuf,
  pub effect: Effect,
  pub sentence: String,
}

/// What follows the pointer.
pub struct Ghost {
  pub text: String,
  pub theme: Theme,
  pub offset: Point<Pixels>,
}

impl Render for Ghost {
  fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
    let t = self.theme;
    div()
      .pl(self.offset.x + px(14.))
      .pt(self.offset.y + px(10.))
      .child(
        div()
          .px(px(10.))
          .py(px(5.))
          .max_w(px(260.))
          .truncate()
          .rounded(px(7.))
          .bg(t.raised)
          .border_1()
          .border_color(t.line)
          .text_color(t.text)
          .text_size(px(12.))
          .font_family(FONT)
          .child(self.text.clone()),
      )
  }
}

pub fn title(path: &Path) -> String {
  crumbs(path)
    .pop()
    .map_or_else(|| path.display().to_string(), |(name, _)| name)
}

pub fn describe(paths: &[PathBuf]) -> String {
  match paths {
    [one] => title(one),
    many => format::count(many.len(), "item"),
  }
}

impl Explorer {
  fn keys(window: &Window) -> Held {
    // While another program's drag is over us its keys aren't ours to see.
    sys::held().unwrap_or_else(|| {
      let m = window.modifiers();
      Held {
        control: m.control,
        shift: m.shift,
      }
    })
  }

  /// What dropping here does. Files from another program are copied unless
  /// Shift is held: that is what the pointer says then.
  fn aim_at(paths: &[PathBuf], to: &Path, ours: bool, held: Held) -> Option<Aim> {
    let effect = match drop_effect(paths, to, held)? {
      Effect::Move if !ours && !held.shift => Effect::Copy,
      e => e,
    };
    let verb = match effect {
      Effect::Move => "Move",
      Effect::Copy => "Copy",
    };
    Some(Aim {
      to: to.into(),
      effect,
      sentence: format!("{verb} {} to {}", describe(paths), title(to)),
    })
  }

  fn aimed(&mut self, aim: Option<Aim>, cx: &mut Context<Self>) {
    if self.aim != aim {
      self.aim = aim;
      cx.notify();
    }
  }

  /// Makes `el` take files for the folder `to`. `within` names the surface
  /// that clips it, beyond which it can't be meant.
  pub fn takes<E: InteractiveElement>(
    el: E,
    to: &Path,
    within: Option<&'static str>,
    cx: &Context<Self>,
  ) -> E {
    let meant = move |this: &Self, bounds: Bounds<Pixels>, at: Point<Pixels>| {
      bounds.contains(&at) && within.is_none_or(|w| this.anchors.contains(w, at))
    };
    let folders = [(); 4].map(|()| to.to_path_buf());
    let [over, over_out, on, on_out] = folders;
    el.on_drag_move(
      cx.listener(move |this, e: &DragMoveEvent<Dragged>, window, cx| {
        if meant(this, e.bounds, e.event.position) {
          let paths = e.drag(cx).0.clone();
          let aim = Self::aim_at(&paths, &over, true, Self::keys(window));
          this.aimed(aim, cx);
        }
      }),
    )
    .on_drag_move(
      cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, window, cx| {
        if meant(this, e.bounds, e.event.position) {
          let paths = e.drag(cx).paths().to_vec();
          let aim = Self::aim_at(&paths, &over_out, this.drags_out(), Self::keys(window));
          this.aimed(aim, cx);
        }
      }),
    )
    .on_drop(cx.listener(move |this, d: &Dragged, window, cx| {
      let aim = Self::aim_at(&d.0, &on, true, Self::keys(window));
      this.dropped(&d.0, aim, cx);
    }))
    .on_drop(cx.listener(move |this, d: &ExternalPaths, window, cx| {
      let aim = Self::aim_at(d.paths(), &on_out, this.drags_out(), Self::keys(window));
      this.dropped(d.paths(), aim, cx);
    }))
  }

  fn dropped(&mut self, paths: &[PathBuf], aim: Option<Aim>, cx: &mut Context<Self>) {
    self.aim = None;
    if let Some(Aim { to, effect, .. }) = aim {
      let paths = paths.to_vec();
      self.start(
        match effect {
          Effect::Move => Job::Move { paths, to },
          Effect::Copy => Job::Copy { paths, to },
        },
        cx,
      );
    }
    cx.notify();
  }

  /// On the root, before any target: nothing is aimed at until one says so,
  /// and beyond the window a helper takes over.
  pub fn drag_moved(
    &mut self,
    e: &DragMoveEvent<Dragged>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let inside = Bounds::new(Point::default(), window.viewport_size()).contains(&e.event.position);
    if inside {
      self.aimed(None, cx);
      return;
    }
    let paths = e.drag(cx).0.to_vec();
    cx.stop_active_drag(window);
    self.ptr.pressed = None;
    self.aim = None;
    self.drag_out(paths, cx);
  }

  pub fn drag_out(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
    // Released here first, so that the helper can take the pointer.
    sys::let_go_of_pointer();
    self.start(Job::Drag(paths), cx);
  }
}
