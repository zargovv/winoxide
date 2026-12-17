//! An app's thread. It runs a gpui application while the app has windows,
//! and waits without one in between.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use async_channel::{Receiver, Sender};
use gpui::{
  App as Gpui, AsyncApp, Bounds, DisplayId, Entity, Global, Pixels, QuitMode, Render, SharedString,
  Size, Task, TitlebarOptions, Window, WindowBounds, WindowId, WindowOptions, px, size,
};
use lithe::platform::desktop;
use lithe::platform::identity::{Identified, Identity};

use crate::door::{At, Gone, Home, Order, Shared};
use crate::{About, Ask, Opening, Plugin};

/// How an app asks for another window of its own.
#[derive(Clone)]
pub struct More {
  orders: Sender<Order>,
  home: Arc<dyn Home>,
}

impl More {
  pub(crate) fn new(orders: Sender<Order>, home: Arc<dyn Home>) -> Self {
    Self { orders, home }
  }

  /// What the app can have from Winoxide, other apps included.
  #[must_use]
  pub fn home(&self) -> Arc<dyn Home> {
    self.home.clone()
  }

  pub fn window(&self, at: PathBuf) {
    // Heard by the thread it is called on: it is there.
    let _ = self.orders.try_send(Order::Window(Ask {
      at: Some(At::folder(at)),
      another: true,
    }));
  }
}

const SIZE: (f32, f32) = (1080., 720.);

/// The app's windows, as Windows knows them.
#[derive(Default)]
struct Open(Rc<RefCell<HashMap<WindowId, Known>>>);

struct Known {
  native: Option<isize>,
  _identity: Option<Identified>,
}

impl Global for Open {}

/// A window beside an app's own: about one thing, and closed again soon.
pub struct Sheet {
  pub title: SharedString,
  pub bounds: Bounds<Pixels>,
  pub smallest: Size<Pixels>,
}

/// Opens a window as all of Winoxide's apps have them, where it was before if
/// that is still on a screen.
pub fn open<V: Render>(
  about: &About,
  was: Option<WindowBounds>,
  cx: &mut Gpui,
  view: impl FnOnce(&mut Window, &mut Gpui) -> Entity<V> + 'static,
) -> Opening {
  let (wide, tall) = about.windows.smallest;
  let sheet = Sheet {
    title: about.windows.title.into(),
    bounds: Bounds::centered(None, size(px(SIZE.0), px(SIZE.1)), cx),
    smallest: size(px(wide), px(tall)),
  };
  let there = was.and_then(|was| {
    let middle = was.get_bounds().center();
    let mut all = cx.displays().into_iter();
    let on = all.find(|d| d.bounds().contains(&middle))?;
    Some((was, on.id()))
  });
  window_of(about, sheet, Kept { main: true, there }, cx, view)
}

/// What is special about a window.
struct Kept {
  /// It is the app's, and comes forward for it.
  main: bool,
  /// Where it was before.
  there: Option<(WindowBounds, DisplayId)>,
}

/// Opens a window that belongs to the app without being it: asked to come
/// forward, the app brings another of its windows, or opens one.
pub fn open_sheet<V: Render>(
  about: &About,
  sheet: Sheet,
  cx: &mut Gpui,
  view: impl FnOnce(&mut Window, &mut Gpui) -> Entity<V> + 'static,
) -> Opening {
  let kept = Kept {
    main: false,
    there: None,
  };
  window_of(about, sheet, kept, cx, view)
}

fn window_of<V: Render>(
  about: &About,
  sheet: Sheet,
  Kept { main, there }: Kept,
  cx: &mut Gpui,
  view: impl FnOnce(&mut Window, &mut Gpui) -> Entity<V> + 'static,
) -> Opening {
  let about = *about;
  let options = WindowOptions {
    window_bounds: Some(there.map_or(WindowBounds::Windowed(sheet.bounds), |(was, _)| was)),
    display_id: there.map(|(_, on)| on),
    titlebar: Some(TitlebarOptions {
      title: Some(sheet.title),
      appears_transparent: true,
      traffic_light_position: None,
    }),
    window_min_size: Some(sheet.smallest),
    window_background: lithe::platform::mica(),
    app_id: Some(about.windows.taskbar.into()),
    ..Default::default()
  };
  let opened = cx.open_window(options, move |window, cx| {
    let identity = Identity {
      id: about.windows.taskbar,
      name: about.windows.title,
      icon: about.icon,
      arguments: &format!("--open {}", about.id),
    };
    let known = Known {
      native: desktop::window_id(window).filter(|_| main),
      _identity: Identified::new(window, &identity),
    };
    let id = window.window_handle().window_id();
    cx.default_global::<Open>().0.borrow_mut().insert(id, known);
    view(window, cx)
  });
  cx.spawn(async move |_| opened.await.map(Into::into))
}

/// The app's thread, for as long as Winoxide runs.
pub(crate) fn serve(
  app: &'static dyn Plugin,
  orders: &Receiver<Order>,
  more: &More,
  shared: &Shared,
) {
  let _gone = Gone(shared);
  while let Ok(order) = orders.recv_blocking() {
    match order {
      Order::Window(first) => {
        live(app, first, orders.clone(), more.clone(), shared.clone());
        shared.windows.store(0, Ordering::SeqCst);
      }
      Order::Ping => shared.pulse.answer(),
      // The next window finds it as it was remembered.
      Order::Set(..) | Order::Start | Order::Stop => {}
    }
  }
}

/// From the first window to the last.
fn live(
  app: &'static dyn Plugin,
  first: Ask,
  orders: Receiver<Order>,
  more: More,
  Shared { windows, pulse, .. }: Shared,
) {
  gpui_platform::application()
    .with_assets(lithe::Assets::new(app.about().windows.glyphs))
    .with_quit_mode(QuitMode::Explicit)
    .run(move |cx| {
      lithe::text_field::bind_keys(cx);
      lithe::platform::steady_text(cx);
      let known = Rc::clone(&cx.default_global::<Open>().0);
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
        let mut order = Ok(Order::Window(first));
        while let Ok(now) = order {
          match now {
            Order::Window(ask) => {
              busy.set(true);
              if let Err(e) = answer(app, ask, &more, cx).await {
                eprintln!("{}: no window: {e:#}", app.about().id);
              }
              busy.set(false);
              // It may have closed at once, or never come. Not from here:
              // the end of it puts this task down.
              let count = count.clone();
              cx.update(|cx| cx.defer(move |cx| count(cx)));
            }
            Order::Set(control, value) => cx.update(|cx| app.told(control, value, cx)),
            Order::Ping => pulse.answer(),
            Order::Start | Order::Stop => {}
          }
          order = orders.recv().await;
        }
      });
      ear.set(Some(listening));
    });
}

async fn answer(app: &dyn Plugin, ask: Ask, more: &More, cx: &mut AsyncApp) -> gpui::Result<()> {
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

fn window(app: &dyn Plugin, at: Option<At>, more: &More, cx: &mut AsyncApp) -> Opening {
  cx.update(|cx| app.window(at, more, cx))
}

fn native(cx: &mut Gpui, id: WindowId) -> Option<isize> {
  let known = cx.default_global::<Open>().0.borrow();
  known.get(&id)?.native
}

/// The app's window in front of its others.
fn front(cx: &mut AsyncApp) -> Option<isize> {
  let all: Vec<isize> = cx.update(|cx| {
    let known = cx.default_global::<Open>().0.borrow();
    known.values().filter_map(|k| k.native).collect()
  });
  desktop::frontmost(&all)
}
