//! The menu at the tray. Its window is there only while the menu is.

use std::time::Instant;

use gpui::{
  AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
  ParentElement as _, Pixels, Point, Render, Styled as _, Subscription, WeakEntity, Window, div,
  px,
};
use lithe::platform::InputRegion;
use lithe::{Host, Motion, Pointer};
use look::{Contents, FONT, Mark, MenuHost, MenuItem, Menus, Pressed, Theme, picture};

use crate::apps::{App, Found};
use crate::shell::Shell;
use crate::sys;

/// Room for the shadow: the window is cut to what is drawn.
pub const SHADOW: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
  Open(App),
  Another(App),
  Startup(bool),
  Quit,
}

pub struct Popup {
  m: Motion,
  ptr: Pointer,
  region: InputRegion,
  pub focus: FocusHandle,
  menus: Menus<Do>,
  shell: WeakEntity<Shell>,
  /// The menu was shown: once it has folded away, the window goes.
  shown: bool,
  _active: Subscription,
}

impl Host for Popup {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl MenuHost for Popup {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    match act {
      Do::Open(app) => self.tell(cx, move |_, cx| Shell::launch(app, false, cx)),
      Do::Another(app) => self.tell(cx, move |_, cx| Shell::launch(app, true, cx)),
      Do::Quit => self.tell(cx, Shell::quit),
      Do::Startup(on) => {
        self.switch_startup(on, cx);
        return true;
      }
    }
    false
  }
}

impl Popup {
  pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    let active = cx.observe_window_activation(window, |this: &mut Self, window, cx| {
      if !window.is_window_active() {
        this.dismiss(cx);
      }
    });
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("LAUNCHER_REDUCED_MOTION"));
    Self {
      m,
      ptr: Pointer::default(),
      region: InputRegion::default(),
      focus: cx.focus_handle(),
      menus: Menus::default(),
      shell,
      shown: false,
      _active: active,
    }
  }

  /// Opens the menu at `at`, in the window.
  pub fn show(
    &mut self,
    at: Point<Pixels>,
    found: Vec<Found>,
    startup: bool,
    cx: &mut Context<Self>,
  ) {
    self.shown = true;
    self.menus.open(at, contents(found, startup), 0);
    cx.notify();
  }

  pub fn dismiss(&mut self, cx: &mut Context<Self>) {
    if self.menus.shut() {
      self.tell(cx, |s, _| s.dismissed = Some(Instant::now()));
      cx.notify();
    }
  }

  pub fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
    if let Pressed::Chose(act) = self.menus.key(key) {
      look::choose(self, act, window, cx);
    }
    cx.notify();
  }

  fn tell(
    &self,
    cx: &mut Context<Self>,
    what: impl FnOnce(&mut Shell, &mut Context<Shell>) + 'static,
  ) {
    let shell = self.shell.clone();
    // After this view's turn: the shell reaches back into it.
    cx.defer(move |cx| {
      shell.update(cx, what).ok();
    });
  }

  fn switch_startup(&mut self, on: bool, cx: &mut Context<Self>) {
    // Shown at once, and corrected if Windows says otherwise.
    self.mark_startup(on);
    cx.notify();
    // A scripted run leaves the user's own choice alone.
    if std::env::var_os("LAUNCHER_DEMO").is_some() {
      return;
    }
    let set = cx.background_spawn(async move { (sys::set_startup(on), sys::startup()) });
    cx.spawn(async move |this, cx| {
      let (set, is) = set.await;
      this
        .update(cx, |this, cx| {
          this.mark_startup(is);
          if let Err(why) = set {
            this.tell(cx, move |s, _| {
              s.say("Start with Windows could not be changed", &why);
            });
          }
          cx.notify();
        })
        .ok();
    })
    .detach();
  }

  fn mark_startup(&mut self, on: bool) {
    let rows = self.menus.contents().map(|c| &mut c.rows);
    let row = rows
      .into_iter()
      .flatten()
      .find(|r| matches!(r.act, Some(Do::Startup(_))));
    if let Some(row) = row {
      *row = startup_row(on);
    }
  }
}

fn startup_row(on: bool) -> MenuItem<Do> {
  MenuItem {
    mark: Mark::Tick(on),
    ..MenuItem::new("", "Start with Windows", Do::Startup(!on)).apart()
  }
}

fn contents(found: Vec<Found>, startup: bool) -> Contents<Do> {
  let mut rows = Vec::new();
  for f in found {
    let there = f.program.is_some();
    let hint = match (there, f.open) {
      (false, _) => "Not found",
      (true, true) => "Running",
      (true, false) => "",
    };
    rows.push(MenuItem {
      mark: f
        .icon
        .and_then(picture)
        .map_or(Mark::Glyph("program"), Mark::Picture),
      ..MenuItem::new("program", f.app.label(), Do::Open(f.app))
        .hint(hint)
        .enabled(there)
    });
    // The Task Manager has one window only.
    if f.open && f.app == App::Explorer {
      rows.push(MenuItem::new("newwindow", "New Explorer window", Do::Another(f.app)).under());
    }
  }
  rows.push(startup_row(startup));
  rows.push(MenuItem::new("close", "Quit", Do::Quit).apart());
  Contents {
    strip: Vec::new(),
    rows,
  }
}

impl Render for Popup {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let t = Theme::of(window.appearance());
    let menus = look::menus(self, &t, window, cx);
    let visible = self.menus.visible();
    if self.shown && visible.is_empty() {
      self.tell(cx, Shell::folded);
    }
    self.region.set(&visible, px(SHADOW), window, cx);
    let root = div()
      .id("popup")
      .relative()
      .size_full()
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(
        cx.listener(|this, e: &KeyDownEvent, window, cx| this.key(&e.keystroke.key, window, cx)),
      )
      .child(lithe::press_guard(cx))
      .child(lithe::any_press(cx, |this: &mut Self, e, cx| {
        if !this.menus.contains(e.position) {
          this.dismiss(cx);
        }
      }))
      .child(div().size_0().track_focus(&self.focus))
      .children(menus);
    self.m.end_frame(window);
    root
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn found(app: App, there: bool, open: bool) -> Found {
    Found {
      app,
      program: there.then(|| "app".into()),
      open,
      icon: None,
    }
  }

  fn acts(c: &Contents<Do>) -> Vec<Do> {
    c.rows
      .iter()
      .filter(|r| r.enabled)
      .filter_map(|r| r.act)
      .collect()
  }

  #[test]
  fn a_new_window_is_offered_only_beside_an_open_explorer() {
    let both = |open| App::ALL.map(|a| found(a, true, open)).into();
    let (open, another) = (Do::Open, Do::Another(App::Explorer));
    let [explorer, tasks] = App::ALL.map(open);
    let rest = [Do::Startup(true), Do::Quit];
    assert_eq!(
      acts(&contents(both(false), false)),
      [vec![explorer, tasks], rest.into()].concat()
    );
    assert_eq!(
      acts(&contents(both(true), false)),
      [vec![explorer, another, tasks], rest.into()].concat()
    );
  }

  #[test]
  fn what_is_missing_can_not_be_started() {
    let c = contents(vec![found(App::Tasks, false, false)], true);
    assert_eq!(acts(&c), [Do::Startup(false), Do::Quit]);
    assert_eq!(c.rows[0].hint, "Not found");
  }
}
