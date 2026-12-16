//! What is there without a window: the tray icon, and the popup while it is
//! open.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  App as Gpui, AppContext as _, Bounds, Context, Pixels, Point, Task, WindowBackgroundAppearance,
  WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px, size,
};
use lithe::platform::desktop::{self, Monitor};
use lithe::platform::tray::{Tray, TrayEvent};

use crate::apps::{App, Change, Doors};
use crate::popup::{Popup, SHADOW};
use crate::sys;
use crate::wish::Wish;

/// Room around the pointer, whichever way the menu opens, with a panel beside
/// it.
const REACH: (f32, f32) = (600.0 + SHADOW, 300.0 + SHADOW);
/// A press on the icon takes the focus, which closes the menu; the click it
/// becomes must not open it again.
const SAME_CLICK: Duration = Duration::from_millis(400);
/// The menu folds away before the program ends.
const FAREWELL: Duration = Duration::from_millis(350);
/// When an app that was asked for a sign of life counts as stuck for sure.
const VERDICT: Duration = plugin::PATIENCE.saturating_add(Duration::from_millis(100));

pub enum Event {
  Tray(TrayEvent),
  /// Winoxide was started again, for this.
  Wish(Wish),
}

pub struct Shell {
  tray: Tray,
  doors: Arc<Doors>,
  changes: async_channel::Sender<Change>,
  /// Makes the changes, one after the other.
  _changing: Task<()>,
  popup: Option<WindowHandle<Popup>>,
  /// Its window is being made.
  opening: bool,
  pub dismissed: Option<Instant>,
}

impl Shell {
  pub fn new(tray: Tray, cx: &mut Context<Self>) -> Self {
    let doors = Arc::new(Doors::new());
    let (changes, made) = async_channel::unbounded();
    Self {
      tray,
      _changing: Self::changing(&doors, made, cx),
      doors,
      changes,
      popup: None,
      opening: false,
      dismissed: None,
    }
  }

  /// Starts what was left on, then makes the changes as they come.
  fn changing(
    doors: &Arc<Doors>,
    made: async_channel::Receiver<Change>,
    cx: &mut Context<Self>,
  ) -> Task<()> {
    let doors = doors.clone();
    cx.spawn(async move |this, cx| {
      let woken = doors.clone();
      let failed = cx.background_spawn(async move { woken.wake() }).await;
      for (app, why) in failed {
        let title = format!("{} did not start", app.label());
        this.update(cx, |this, _| this.say(&title, &why)).ok();
      }
      while let Ok(change) = made.recv().await {
        let doors = doors.clone();
        let done = cx.background_spawn(async move {
          let done = doors.change(change);
          done.map_err(|why| (why, doors.found()))
        });
        let Err((why, found)) = done.await else {
          continue;
        };
        let title = format!("{} could not be changed", change.app().label());
        let told = this.update(cx, |this, cx| {
          this.say(&title, &why);
          // The menu showed it as done.
          if let Some(popup) = this.popup {
            popup.update(cx, |p, _, cx| p.correct(found, cx)).ok();
          }
        });
        if told.is_err() {
          return;
        }
      }
    })
  }

  pub fn change(&self, change: Change) {
    // Heard by a task of our own.
    let _ = self.changes.try_send(change);
  }

  pub fn say(&self, title: &str, body: &str) {
    self.tray.notify(title, body);
  }

  pub fn heard(&mut self, event: Event, cx: &mut Context<Self>) {
    let at = match event {
      Event::Tray(TrayEvent::Open { at } | TrayEvent::Menu { at }) => Some(at),
      Event::Wish(Wish::Open(app, at)) => return self.launch(app, at, false, cx),
      Event::Wish(_) => desktop::cursor(),
    };
    if self
      .dismissed
      .take()
      .is_some_and(|d| d.elapsed() < SAME_CLICK)
    {
      return;
    }
    if let Some(at) = at {
      self.open(at, cx);
    }
  }

  /// Opens the menu at a point of the screen, in physical pixels. Open, it
  /// closes.
  pub fn open(&mut self, at: Point<f32>, cx: &mut Context<Self>) {
    if let Some(popup) = self.popup {
      popup.update(cx, |p, _, cx| p.dismiss(cx)).ok();
      return;
    }
    if std::mem::replace(&mut self.opening, true) {
      return;
    }
    let asked = Instant::now();
    self.doors.ping();
    let doors = self.doors.clone();
    let looked = cx.background_spawn(async move {
      let monitor = desktop::monitor_at(&desktop::monitors(), at);
      (monitor, doors.found(), sys::startup())
    });
    cx.spawn(async move |this, cx| {
      let (monitor, found, startup) = looked.await;
      let made = match monitor {
        Some(monitor) => {
          let area = around(&monitor, at);
          let made = this.update(cx, |_, cx| {
            let shell = cx.weak_entity();
            let options = options(&monitor, area, cx);
            cx.open_window(options, move |window, cx| {
              cx.new(|cx| Popup::new(shell, window, cx))
            })
          });
          match made {
            Ok(made) => made.await.ok().map(|w| (w, monitor, area)),
            Err(_) => None,
          }
        }
        None => None,
      };
      let here = this.update(cx, |this, _| {
        this.opening = false;
        this.popup = made.as_ref().map(|(w, ..)| *w);
      });
      let (Some((popup, monitor, area)), Ok(())) = (made, here) else {
        return;
      };
      // Placed outside any update (`desktop::place_popup`).
      if let Ok(Some(id)) = popup.update(cx, |_, window, _| desktop::window_id(window)) {
        desktop::place_popup(id, physical(&monitor, area));
      }
      popup
        .update(cx, |p, window, cx| {
          desktop::activate(window);
          window.focus(&p.focus, cx);
          p.show(monitor.local(at) - area.origin, found, startup, cx);
          if lithe::platform::env_flag("WINOXIDE_TRACE") {
            eprintln!("open after {} ms", asked.elapsed().as_millis());
          }
        })
        .ok();
      cx.background_executor().timer(VERDICT).await;
      let stuck = this.update(cx, |this, _| this.doors.stuck());
      let stuck = stuck.unwrap_or_default();
      if !stuck.is_empty() {
        popup.update(cx, |p, _, cx| p.mark_stuck(&stuck, cx)).ok();
      }
    })
    .detach();
  }

  /// The menu has folded away: its window goes, and what it costs.
  pub fn folded(&mut self, cx: &mut Context<Self>) {
    if let Some(popup) = self.popup.take() {
      popup.update(cx, |_, window, _| window.remove_window()).ok();
    }
  }

  pub fn launch(&self, app: App, at: Option<PathBuf>, another: bool, cx: &mut Context<Self>) {
    if let Err(why) = self.doors.ask(app, at, another) {
      self.say(&format!("{} did not start", app.label()), &why);
      return;
    }
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(VERDICT).await;
      this
        .update(cx, |this, _| {
          if this.doors.stuck().contains(&app) {
            let title = format!("{} isn't responding", app.label());
            this.say(&title, "Restart Winoxide from its menu to get it back.");
          }
        })
        .ok();
    })
    .detach();
  }

  /// The only way to get back an app that is stuck: a thread can't be ended
  /// by itself.
  pub fn restart(&mut self, cx: &mut Context<Self>) {
    let ours = std::process::id().to_string();
    match sys::start_ourselves(&[crate::wish::AFTER, &ours]) {
      Ok(()) => self.quit(cx),
      Err(e) => self.say("Winoxide could not be restarted", &e.to_string()),
    }
  }

  pub fn quit(&mut self, cx: &mut Context<Self>) {
    self.tray.stop();
    cx.spawn(async move |_, cx| {
      cx.background_executor().timer(FAREWELL).await;
      cx.update(|cx| cx.quit());
    })
    .detach();
  }

  /// `open=x,y` (physical pixels), `key=down`, `shut`; `app=explorer` opens an
  /// app, `quit` ends it all.
  pub fn demo(&mut self, step: &str, cx: &mut Context<Self>) {
    let (name, arg) = step.split_once('=').unwrap_or((step, ""));
    let popup = self.popup;
    match name {
      "open" => {
        if let Some((x, y)) = arg.split_once(',')
          && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
        {
          self.open(point(x, y), cx);
        }
      }
      "app" => {
        if let Some(app) = App::of_id(arg) {
          self.launch(app, None, false, cx);
        }
      }
      "quit" => self.quit(cx),
      "key" => {
        let key = arg.to_string();
        if let Some(popup) = popup {
          cx.defer(move |cx| {
            popup
              .update(cx, |p, window, cx| p.key(&key, window, cx))
              .ok();
          });
        }
      }
      "shut" => {
        if let Some(popup) = popup {
          popup.update(cx, |p, _, cx| p.dismiss(cx)).ok();
        }
      }
      _ => eprintln!("no such step: {step}"),
    }
  }
}

/// The part of a monitor the menu can need: all of it would cost a picture
/// the size of the screen. In the monitor's own logical pixels.
fn around(monitor: &Monitor, at: Point<f32>) -> Bounds<Pixels> {
  let at = monitor.local(at);
  let reach = point(px(REACH.0), px(REACH.1));
  Bounds::from_corners(at - reach, at + reach).intersect(&monitor.area())
}

fn physical(monitor: &Monitor, area: Bounds<Pixels>) -> Bounds<f32> {
  let on = |v: Pixels| (f32::from(v) * monitor.scale).round();
  Bounds::new(
    monitor.rect.origin + point(on(area.origin.x), on(area.origin.y)),
    size(on(area.size.width), on(area.size.height)),
  )
}

fn options(monitor: &Monitor, area: Bounds<Pixels>, cx: &Gpui) -> WindowOptions {
  let bounds = Bounds::new(monitor.logical().origin + area.origin, area.size);
  WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(bounds)),
    titlebar: None,
    focus: false,
    show: false,
    kind: WindowKind::PopUp,
    is_movable: false,
    is_resizable: false,
    is_minimizable: false,
    display_id: cx.displays().get(monitor.index).map(|d| d.id()),
    window_background: WindowBackgroundAppearance::Transparent,
    app_id: Some("Winoxide.Menu".into()),
    // It folds away without the focus, at the full rate.
    inactive_frame_interval: None,
    ..WindowOptions::default()
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_window_is_around_the_pointer_and_on_its_monitor() {
    let rect = Bounds::new(point(-3840.0, 0.0), size(3840.0, 2160.0));
    let monitor = Monitor {
      index: 1,
      rect,
      work: rect,
      scale: 1.5,
      primary: false,
    };
    // The middle: room on every side.
    let middle = around(&monitor, point(-1920.0, 1080.0));
    assert_eq!(middle.size, size(px(REACH.0 * 2.0), px(REACH.1 * 2.0)));
    // The corner where the tray is: not past the edges.
    let at = point(-30.0, 2140.0);
    let corner = around(&monitor, at);
    let placed = physical(&monitor, corner);
    assert!((placed.right() - rect.right()).abs() < 1.0, "{placed:?}");
    assert!((placed.bottom() - rect.bottom()).abs() < 1.0, "{placed:?}");
    assert!(placed.contains(&at));
  }
}
