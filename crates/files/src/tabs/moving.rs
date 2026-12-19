//! A tab carried from one Explorer window into another. While it is over
//! another window's bar, that window makes room for it and shows it under the
//! pointer; let go there, it moves in with what it had: its history, its
//! choice and how far down it was.

use std::cell::RefCell;

use gpui::{AnyWindowHandle, Context, Pixels, Point, Window, point, px};
use lithe::widgets::caption_width;

use super::{BAR, LEFT, Tab, key, title};
use crate::app::Explorer;

/// How far below a bar a tab is still over it.
const BELOW: f32 = 14.0;

thread_local! {
  /// The Explorer windows' bars, as they were drawn last. All the windows
  /// live on this thread.
  static BARS: RefCell<Vec<Bar>> = const { RefCell::new(Vec::new()) };
}

/// Where a window's bar is on the screen.
#[derive(Clone, Copy)]
struct Bar {
  window: AnyWindowHandle,
  /// What Windows knows it by, where it is Windows.
  native: isize,
  /// The window's corner, in the screen's pixels.
  origin: (f32, f32),
  scale: f32,
  /// Up to the caption buttons, in the window's own pixels.
  wide: f32,
}

impl Bar {
  /// A point on the screen in the window's own pixels.
  fn local(&self, at: (f32, f32)) -> (f32, f32) {
    (
      (at.0 - self.origin.0) / self.scale,
      (at.1 - self.origin.1) / self.scale,
    )
  }

  fn holds(&self, at: (f32, f32)) -> bool {
    let (x, y) = self.local(at);
    (0.0..self.wide).contains(&x) && (0.0..BAR + BELOW).contains(&y)
  }
}

/// This window on the screen, as drawn last.
#[derive(Clone, Copy, Default)]
pub struct Screen {
  window: Option<AnyWindowHandle>,
  origin: (f32, f32),
  scale: f32,
  size: (f32, f32),
}

/// A tab from another window, over this one's bar.
pub struct Coming {
  pub name: String,
  /// Where its left edge is, in the window's pixels.
  pub x: f32,
  /// Still over the bar; otherwise it fades.
  pub here: bool,
}

impl Explorer {
  /// Says where this window's bar is, for tabs carried from the others.
  pub(super) fn note_bar(&mut self, window: &Window) {
    let me = window.window_handle();
    let scale = window.scale_factor();
    let corner = window.bounds().origin;
    let origin = (f32::from(corner.x) * scale, f32::from(corner.y) * scale);
    let room = window.viewport_size();
    let size = (f32::from(room.width), f32::from(room.height));
    self.tabs.screen = Screen {
      window: Some(me),
      origin,
      scale,
      size,
    };
    let bar = Bar {
      window: me,
      native: native(window),
      origin,
      scale,
      wide: size.0 - caption_width(),
    };
    BARS.with_borrow_mut(|bars| {
      bars.retain(|b| b.window != me);
      bars.push(bar);
    });
  }

  /// A point on another window's bar, so far from its left, in this
  /// window's pixels: for scripts.
  pub fn over_other(&self, x: f32) -> Option<Point<Pixels>> {
    let s = self.tabs.screen;
    let bar = BARS.with_borrow(|bars| bars.iter().copied().find(|b| Some(b.window) != s.window))?;
    let on_screen = (
      bar.origin.0 + x * bar.scale,
      bar.origin.1 + 20.0 * bar.scale,
    );
    let local = (
      (on_screen.0 - s.origin.0) / s.scale,
      (on_screen.1 - s.origin.1) / s.scale,
    );
    Some(point(px(local.0), px(local.1)))
  }

  /// The tab carried may be over another window's bar: that one is told, and
  /// the one it left.
  pub(super) fn seek_window(&mut self, cx: &mut Context<Self>) {
    let s = self.tabs.screen;
    let Some(g) = self.tabs.grab.as_ref().filter(|g| g.moved) else {
      return;
    };
    let (x, y) = (f32::from(g.at.x), f32::from(g.at.y));
    let on_screen = (s.origin.0 + x * s.scale, s.origin.1 + y * s.scale);
    // The window seen there, in front of the others; where that can't be
    // asked, over its own window the tab stays.
    let seen = files_core::sys::window_at(on_screen.0, on_screen.1);
    let mine = (0.0..s.size.0).contains(&x) && (0.0..s.size.1).contains(&y);
    let open = cx.windows();
    let found = BARS.with_borrow(|bars| {
      bars
        .iter()
        .filter(|b| if seen == 0 { !mine } else { b.native == seen })
        .find(|b| Some(b.window) != s.window && open.contains(&b.window) && b.holds(on_screen))
        .map(|b| (b.window, b.local(on_screen).0))
    });
    let (id, offset, was) = (g.id, g.offset, g.over);
    let name = self.tabs.all.iter().position(|t| t.id == id).map(|at| {
      if at == self.tabs.at {
        title(&self.path)
      } else {
        title(&self.tabs.all[at].path)
      }
    });
    let now = found.map(|(w, _)| w);
    if let Some(g) = &mut self.tabs.grab {
      g.over = now;
    }
    if was.is_some() && was != now {
      tell(was, None, cx);
    }
    if let (Some((w, x)), Some(name)) = (found, name) {
      let coming = Coming {
        name,
        x: x - offset,
        here: true,
      };
      tell(Some(w), Some(coming), cx);
    }
  }

  /// Let go over another window: the tab goes there. This window closes if
  /// it was its last.
  pub(super) fn hand_over(
    &mut self,
    at: usize,
    to: AnyWindowHandle,
    cx: &mut Context<Self>,
  ) -> bool {
    let Some(there) = to.downcast::<Explorer>() else {
      return false;
    };
    if at == self.tabs.at {
      self.park();
    }
    let tab = self.tabs.all[at].clone();
    if there
      .update(cx, |this, window, cx| this.take_in(tab, window, cx))
      .is_err()
    {
      // Closed meanwhile: the tab stays.
      return false;
    }
    if self.tabs.all.len() == 1 {
      if let Some(me) = self.tabs.screen.window {
        cx.defer(move |cx| {
          let _ = me.update(cx, |_, window, _| window.remove_window());
        });
      }
    } else {
      self.drop_tab(at, false, cx);
    }
    true
  }

  /// A tab from another window, from where it was seen arriving.
  fn take_in(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
    let n = self.tabs.all.len();
    let to = self.tabs.gap.unwrap_or(n).min(n);
    let seen = self
      .tabs
      .coming
      .take()
      .map(|c| c.x - LEFT + self.tabs.scroll);
    self.tabs.gap = None;
    let id = self.tabs.next;
    self.tabs.next += 1;
    self.tabs.all.insert(to, Tab { id, ..tab });
    if to <= self.tabs.at {
      self.tabs.at += 1;
    }
    let k = key(id);
    if let Some(x) = seen {
      self.m.set(k, x);
    }
    self.m.set(k.join(":in"), 1.0);
    self.m.set(k.join(":lift"), 1.0);
    self.m.forget("tab-coming");
    self.show_tab(to, cx);
    window.activate_window();
    self.note_session(window, cx);
    cx.notify();
  }
}

/// What Windows knows a window by, or 0.
fn native(window: &Window) -> isize {
  use raw_window_handle::{HasWindowHandle, RawWindowHandle};
  match HasWindowHandle::window_handle(window)
    .ok()
    .map(|h| h.as_raw())
  {
    Some(RawWindowHandle::Win32(h)) => h.hwnd.get(),
    _ => 0,
  }
}

/// Tells a window that a tab is over its bar, or no longer.
fn tell(to: Option<AnyWindowHandle>, coming: Option<Coming>, cx: &mut Context<Explorer>) {
  let Some(there) = to.and_then(|w| w.downcast::<Explorer>()) else {
    return;
  };
  let _ = there.update(cx, |this, _, cx| {
    match coming {
      Some(c) => this.tabs.coming = Some(c),
      None => {
        if let Some(c) = &mut this.tabs.coming {
          c.here = false;
        }
      }
    }
    cx.notify();
  });
}
