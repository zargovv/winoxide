//! What is there without a window: the tray icon, and the popup while it is
//! open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  App as Gpui, AppContext as _, Bounds, Context, Pixels, Point, Task, WindowBackgroundAppearance,
  WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px, size,
};
use lithe::platform::desktop::{self, Monitor};
use lithe::platform::tray::{Tray, TrayEvent};

use plugin::{At, Home, PartOfScreen, Value};

use crate::apps::{App, Change, Doors};
use crate::popup::{Popup, SHADOW};
use crate::shortcuts;
use crate::summon::OWED;
use crate::wish::Wish;
use crate::{crash, sys};

/// Room around the pointer, whichever way the menu opens, with a panel beside
/// it and another beside that.
const REACH: (f32, f32) = (890.0 + SHADOW, 420.0 + SHADOW);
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
  /// A plugin wants the menu there.
  Menu(Point<f32>),
  /// And an app, or one more window of it.
  Open(App, bool),
  /// And a place, in the Explorer.
  Show(At),
  /// And a photo or a video, in the viewer.
  View(At),
  /// And videos and sound, in the editor.
  Edit(At),
  /// All of it is to end.
  Quit,
}

/// What plugins have from us: the tray icon, what it says, and the menu.
struct AtTray(Arc<Tray>, async_channel::Sender<Event>);

impl Home for AtTray {
  fn say(&self, title: &str, body: &str) {
    self.0.notify(title, body);
  }

  fn icon(&self) -> Option<Bounds<f32>> {
    self.0.rect()
  }

  fn menu(&self, at: Point<f32>) {
    let _ = self.1.try_send(Event::Menu(at));
  }

  fn open(&self, app: &str, another: bool) {
    if let Some(app) = App::of_id(app) {
      let _ = self.1.try_send(Event::Open(app, another));
    }
  }

  fn show(&self, at: At) {
    let _ = self.1.try_send(Event::Show(at));
  }

  fn view(&self, file: &Path) {
    if let Some(at) = At::file(file) {
      let _ = self.1.try_send(Event::View(at));
    }
  }

  fn quit(&self) {
    let _ = self.1.try_send(Event::Quit);
  }

  fn pick(&self, picking: plugin::pick::Picking) {
    let at = At::folder(picking.folder.clone());
    plugin::pick::leave(picking);
    let _ = self.1.try_send(Event::Show(at));
  }

  fn edit(&self, files: &[PathBuf]) {
    let Some((first, rest)) = files.split_first() else {
      return;
    };
    editor::also(rest.to_vec());
    if let Some(at) = At::file(first) {
      let _ = self.1.try_send(Event::Edit(at));
    }
  }
}

pub struct Shell {
  tray: Arc<Tray>,
  doors: Arc<Doors>,
  changes: async_channel::Sender<Change>,
  /// Makes the changes, one after the other.
  _changing: Task<()>,
  popup: Option<WindowHandle<Popup>>,
  /// Its window is being made.
  opening: bool,
  pub dismissed: Option<Instant>,
  /// The window with the shortcuts, if it was opened.
  shortcuts: Option<gpui::AnyWindowHandle>,
}

impl Shell {
  /// `bare`: nothing runs in the background until it is switched on again.
  pub fn new(
    tray: Tray,
    events: async_channel::Sender<Event>,
    bare: bool,
    cx: &mut Context<Self>,
  ) -> Self {
    let tray = Arc::new(tray);
    let home: Arc<dyn Home> = Arc::new(AtTray(tray.clone(), events));
    let doors = Arc::new(Doors::new(&home));
    let (changes, made) = async_channel::unbounded();
    Self {
      tray,
      _changing: Self::changing(&doors, made, bare, cx),
      doors,
      changes,
      popup: None,
      opening: false,
      dismissed: None,
      shortcuts: None,
    }
  }

  /// Starts what was left on, unless `bare`, then makes the changes as they come.
  fn changing(
    doors: &Arc<Doors>,
    made: async_channel::Receiver<Change>,
    bare: bool,
    cx: &mut Context<Self>,
  ) -> Task<()> {
    let doors = doors.clone();
    cx.spawn(async move |this, cx| {
      let woken = doors.clone();
      let failed = cx
        .background_spawn(async move {
          // A run that could not tidy up left Windows' taskbar hidden.
          taskbar::put_back();
          if bare { Vec::new() } else { woken.wake() }
        })
        .await;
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

  /// A change to something that runs for it, started if it doesn't.
  pub fn apply(&self, change: Change) {
    let app = change.app();
    if !self.doors.is_at_work(app) {
      self.change(Change::Switch(app, true));
    }
    self.change(change);
  }

  /// Opens the window with all shortcuts, or brings it forward.
  pub fn show_shortcuts(&mut self, cx: &mut Context<Self>) {
    if let Some(window) = self.shortcuts
      && window
        .update(cx, |_, window, _| window.activate_window())
        .is_ok()
    {
      return;
    }
    let doors = self.doors.clone();
    let found = doors.clone();
    let found = cx.background_spawn(async move { found.keys() });
    cx.spawn(async move |this, cx| {
      let found = found.await;
      let shell = this.clone();
      let opened = cx.update(|cx| shortcuts::open(found, doors, shell, cx));
      if let Ok(window) = opened.await {
        this.update(cx, |s, _| s.shortcuts = Some(window)).ok();
        let front = |_: gpui::AnyView, window: &mut gpui::Window, _: &mut Gpui| {
          window.activate_window();
        };
        window.update(cx, front).ok();
      }
    })
    .detach();
  }

  /// Our settings' folder, in our Explorer.
  pub fn show_kept(cx: &mut Context<Self>) {
    let found = cx.background_spawn(async {
      let kept = crash::file().or_else(|| settings::path("winoxide.txt"));
      kept.and_then(|f| At::file(&f))
    });
    cx.spawn(async move |this, cx| {
      let at = found.await;
      let _ = this.update(cx, |this, cx| this.launch(App::Explorer, at, false, cx));
    })
    .detach();
  }

  pub fn say(&self, title: &str, body: &str) {
    self.tray.notify(title, body);
  }

  pub fn heard(&mut self, event: Event, cx: &mut Context<Self>) {
    let beside = matches!(event, Event::Menu(_));
    let at = match event {
      Event::Tray(TrayEvent::Open { at } | TrayEvent::Menu { at }) | Event::Menu(at) => Some(at),
      Event::Open(app, another) => return self.launch(app, None, another, cx),
      Event::Wish(Wish::Open(app, at)) => {
        let at = at.and_then(|at| match app {
          App::Viewer | App::Editor => At::file(&at),
          _ => Some(At::folder(at)),
        });
        return self.launch(app, at, false, cx);
      }
      Event::View(at) => return self.launch(App::Viewer, Some(at), false, cx),
      Event::Edit(at) => return self.launch(App::Editor, Some(at), false, cx),
      Event::Quit => return Self::quit(cx),
      Event::Show(at) => return self.launch(App::Explorer, Some(at), true, cx),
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
      self.open(at, beside, cx);
    }
  }

  /// Opens the menu at a point of the screen, in physical pixels. Open, it
  /// closes. `beside`: something is there that stays as it is, and the menu
  /// goes over it; otherwise the pointer is.
  pub fn open(&mut self, at: Point<f32>, beside: bool, cx: &mut Context<Self>) {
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
          p.part = desktop::window_id(window).map(PartOfScreen::new);
          let at = monitor.local(at) - area.origin;
          p.show((at, beside), found, startup, cx);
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

  pub fn launch(&self, app: App, at: Option<At>, another: bool, cx: &mut Context<Self>) {
    if let Err(why) = self.doors.ask(app, at, another) {
      self.say(&format!("{} did not start", app.label()), &why);
      return;
    }
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(VERDICT).await;
      let stuck = |this: &mut Self, _: &mut Context<Self>| this.doors.stuck().contains(&app);
      if this.update(cx, stuck).unwrap_or(false) {
        this
          .update(cx, |this, _| {
            let title = format!("{} isn't responding", app.label());
            this.say(&title, "Restart Winoxide from its menu to get it back.");
          })
          .ok();
        // Until it does, its shortcut opens Windows' own.
        while this.update(cx, stuck).unwrap_or(false) {
          cx.background_executor().timer(VERDICT).await;
        }
      }
      if app == App::Tasks {
        OWED.paid();
      }
    })
    .detach();
  }

  /// The only way to get back an app that is stuck: a thread can't be ended
  /// by itself.
  pub fn restart(cx: &mut Context<Self>) {
    Self::end_with(cx, |this, cx| {
      let ours = std::process::id().to_string();
      match sys::start_ourselves(&[crate::wish::AFTER, &ours]) {
        Ok(()) => this.end(cx),
        Err(e) => this.say("Winoxide could not be restarted", &e.to_string()),
      }
    });
  }

  pub fn quit(cx: &mut Context<Self>) {
    Self::end_with(cx, Self::end);
  }

  /// Ends it in this way, once every window with something unsaved agrees.
  fn end_with(cx: &mut Context<Self>, how: fn(&mut Self, &mut Context<Self>)) {
    cx.spawn(async move |this, cx| {
      let timers = cx.background_executor().clone();
      let later = move |after: Duration, then: Box<dyn FnOnce() + Send>| {
        let up = timers.timer(after);
        timers
          .spawn(async move {
            up.await;
            then();
          })
          .detach();
      };
      if plugin::unsaved::may_end(later).await {
        let _ = this.update(cx, how);
      }
    })
    .detach();
  }

  fn end(&mut self, cx: &mut Context<Self>) {
    sys::ending();
    self.tray.stop();
    cx.spawn(async move |_, cx| {
      cx.background_executor().timer(FAREWELL).await;
      cx.update(|cx| cx.quit());
    })
    .detach();
  }

  /// `open=x,y` or `beside=x,y` (physical pixels), `key=down`, `shut`; `app=explorer` opens an
  /// app, `quit` ends it all.
  pub fn demo(&mut self, step: &str, cx: &mut Context<Self>) {
    let (name, arg) = step.split_once('=').unwrap_or((step, ""));
    let popup = self.popup;
    match name {
      "open" | "beside" => {
        if let Some((x, y)) = arg.split_once(',')
          && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
        {
          self.open(point(x, y), name == "beside", cx);
        }
      }
      "app" => {
        if let Some(app) = App::of_id(arg) {
          self.launch(app, None, false, cx);
        }
      }
      // A folder, or a file in it.
      "show" => {
        if let Some(at) = At::file(std::path::Path::new(arg)) {
          self.heard(Event::Show(at), cx);
        }
      }
      // `on=shutter`, `off=shutter`.
      "on" | "off" => {
        if let Some(app) = App::named(arg) {
          self.change(Change::Switch(app, name == "on"));
        }
      }
      "shortcuts" => self.show_shortcuts(cx),
      // `touch=cursor:keep:on`, `touch=shutter:folder`.
      "touch" => {
        let mut arg = arg.split(':');
        let (plugin, control) = (arg.next(), arg.next());
        let value = arg.next().map_or(Value::Done, |v| Value::On(v == "on"));
        let found = self.doors.found().into_iter();
        let mut found = found.filter(|f| Some(f.app.id()) == plugin);
        let of = found.next().map(|f| (f.app, f.controls));
        let id = of.and_then(|(app, all)| {
          let control = all.into_iter().find(|c| Some(c.id) == control)?;
          Some((app, control.id))
        });
        if let Some((app, id)) = id {
          self.change(Change::Set(app, id, value));
        }
      }
      "quit" => Self::quit(cx),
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
