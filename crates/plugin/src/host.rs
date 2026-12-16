//! An app's thread. It runs a gpui application while the app has windows,
//! and waits without one in between.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_channel::{Receiver, Sender};
use gpui::{
  App as Gpui, AsyncApp, Bounds, Entity, Global, QuitMode, Render, Task, TitlebarOptions, Window,
  WindowBounds, WindowId, WindowOptions, px, size,
};
use lithe::platform::desktop;
use lithe::platform::identity::{Identified, Identity};

use crate::{About, App, Ask, Opened};

/// A window on its way.
pub type Opening = Opened;

const SIZE: (f32, f32) = (1080., 720.);

/// The app's windows, as Windows knows them.
#[derive(Default)]
struct Windows(Rc<RefCell<HashMap<WindowId, Known>>>);

struct Known {
  native: Option<isize>,
  _identity: Option<Identified>,
}

impl Global for Windows {}

/// Opens a window as all of Winoxide's apps have them.
pub fn open<V: Render>(
  about: &About,
  cx: &mut Gpui,
  view: impl FnOnce(&mut Window, &mut Gpui) -> Entity<V> + 'static,
) -> Opening {
  let about = *about;
  let options = WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
      None,
      size(px(SIZE.0), px(SIZE.1)),
      cx,
    ))),
    titlebar: Some(TitlebarOptions {
      title: Some(about.title.into()),
      appears_transparent: true,
      traffic_light_position: None,
    }),
    window_min_size: Some(size(px(about.smallest.0), px(about.smallest.1))),
    window_background: lithe::platform::mica(),
    app_id: Some(about.taskbar.into()),
    ..Default::default()
  };
  let opened = cx.open_window(options, move |window, cx| {
    let identity = Identity {
      id: about.taskbar,
      name: about.title,
      icon: about.icon,
      arguments: &format!("--open {}", about.id),
    };
    let known = Known {
      native: desktop::window_id(window),
      _identity: Identified::new(window, &identity),
    };
    let id = window.window_handle().window_id();
    cx.default_global::<Windows>()
      .0
      .borrow_mut()
      .insert(id, known);
    view(window, cx)
  });
  cx.spawn(async move |_| opened.await.map(Into::into))
}

/// The app's thread, for as long as Winoxide runs.
pub fn serve(
  app: &'static dyn App,
  asks: &Receiver<Ask>,
  more: &Sender<Ask>,
  windows: &std::sync::Arc<AtomicUsize>,
) {
  /// A thread that dies takes its windows along.
  struct Gone<'a>(&'a AtomicUsize);
  impl Drop for Gone<'_> {
    fn drop(&mut self) {
      self.0.store(0, Ordering::SeqCst);
    }
  }
  while let Ok(first) = asks.recv_blocking() {
    let _gone = Gone(windows);
    live(app, first, asks.clone(), more.clone(), windows.clone());
  }
}

/// From the first window to the last.
fn live(
  app: &'static dyn App,
  first: Ask,
  asks: Receiver<Ask>,
  more: Sender<Ask>,
  windows: std::sync::Arc<AtomicUsize>,
) {
  gpui_platform::application()
    .with_assets(lithe::Assets::new(app.about().glyphs))
    .with_quit_mode(QuitMode::Explicit)
    .run(move |cx| {
      lithe::text_field::bind_keys(cx);
      lithe::platform::steady_text(cx);
      let known = Rc::clone(&cx.default_global::<Windows>().0);
      // What listens. Put down before the app quits, so that what is asked
      // after that stays in the channel for the next `live`.
      let ear: Rc<Cell<Option<Task<()>>>> = Rc::default();
      // A window is on its way: the last one closing isn't the end.
      let busy = Rc::new(Cell::new(true));
      let count = {
        let (ear, busy, over) = (ear.clone(), busy.clone(), Cell::new(false));
        Rc::new(move |cx: &mut Gpui| {
          let left = cx.windows().len();
          windows.store(left, Ordering::SeqCst);
          // Once only: a second message to quit would end the next `live`.
          if left == 0 && !busy.get() && !over.replace(true) {
            drop(ear.take());
            cx.quit();
          }
        })
      };
      let closed = count.clone();
      cx.on_window_closed(move |cx, id| {
        known.borrow_mut().remove(&id);
        closed(cx);
      })
      .detach();
      let listening = cx.spawn(async move |cx| {
        let mut ask = Ok(first);
        while let Ok(now) = ask {
          busy.set(true);
          if let Err(e) = answer(app, now, &more, cx).await {
            eprintln!("{}: no window: {e:#}", app.about().id);
          }
          busy.set(false);
          // It may have closed at once, or never come. Not from here: the
          // end of it puts this task down.
          let count = count.clone();
          cx.update(|cx| cx.defer(move |cx| count(cx)));
          ask = asks.recv().await;
        }
      });
      ear.set(Some(listening));
    });
}

async fn answer(
  app: &dyn App,
  ask: Ask,
  more: &Sender<Ask>,
  cx: &mut AsyncApp,
) -> gpui::Result<()> {
  let Ask { at, another } = ask;
  let there = front(cx).filter(|_| !another && at.is_none());
  let native = if there.is_some() {
    there
  } else {
    let handle = window(app, at, more, cx).await?;
    cx.update(|cx| native(cx, handle.window_id()))
  };
  // Outside any update: gpui hears of it at once.
  if let Some(native) = native {
    desktop::come_forward(native);
  }
  Ok(())
}

fn window(app: &dyn App, at: Option<PathBuf>, more: &Sender<Ask>, cx: &mut AsyncApp) -> Opening {
  cx.update(|cx| app.window(at, more, cx))
}

fn native(cx: &mut Gpui, id: WindowId) -> Option<isize> {
  let known = cx.default_global::<Windows>().0.borrow();
  known.get(&id)?.native
}

/// The app's window in front of its others.
fn front(cx: &mut AsyncApp) -> Option<isize> {
  let all: Vec<isize> = cx.update(|cx| {
    let known = cx.default_global::<Windows>().0.borrow();
    known.values().filter_map(|k| k.native).collect()
  });
  desktop::frontmost(&all)
}
