//! Alt+Tab, from the first press until Alt comes up: what is chosen, and the
//! window that shows it.

use std::time::{Duration, Instant};

use gpui::{AppContext as _, Bounds, Context, Task, WindowHandle, point, size};
use lithe::platform::desktop::{self, Monitor};

use crate::state::{State, options};
use crate::switch::{Recent, Turn, go};
use crate::switcher::{Switcher, area};
use crate::sys::{self, TabKey};

/// A short press only goes to the last window: nothing flashes by.
const SOON: Duration = Duration::from_millis(110);
/// Whether Alt is still held is looked at so often.
const LOOK: Duration = Duration::from_millis(150);
/// Its window is gone after so long, faded by then.
const FADED: Duration = Duration::from_millis(260);

pub struct Switching {
  /// The last used first.
  pub windows: Vec<isize>,
  pub at: usize,
  /// Where each is, once they are shown.
  places: Vec<Bounds<f32>>,
  shown: Option<WindowHandle<Switcher>>,
  _opening: Task<()>,
  _watching: Task<()>,
}

/// Alt+Tab for our switcher.
pub struct AltTab {
  /// The user wants that.
  on: bool,
  /// The press the keys told of last.
  pub(crate) time: u32,
  key: Option<TabKey>,
  recent: Recent,
  /// The choice under way.
  now: Option<Switching>,
}

impl AltTab {
  #[must_use]
  pub fn new(on: bool) -> Self {
    Self {
      on,
      time: 0,
      key: None,
      recent: Recent::default(),
      now: None,
    }
  }
}

impl State {
  /// Takes Alt+Tab, or leaves it to Windows.
  pub fn take_alt_tab(&mut self, on: bool, cx: &mut Context<Self>) {
    self.tabs.on = on;
    self.tend_tab(cx);
  }

  pub(crate) fn tend_tab(&mut self, cx: &mut Context<Self>) {
    let on = self.tabs.on && self.wanted.1;
    if on && self.tabs.key.is_none() {
      match TabKey::start(self.events.clone()) {
        Ok(key) => self.tabs.key = Some(key),
        Err(e) => {
          let what = "Alt+Tab opens Windows' own switcher";
          self.home.say(what, &e.to_string());
        }
      }
    } else if !on && let Some(key) = self.tabs.key.take() {
      self.end_switch(cx);
      cx.background_spawn(async move { drop(key) }).detach();
    }
    self.ask_tab();
  }

  /// A game has Alt+Tab as it always was.
  pub(crate) fn ask_tab(&self) {
    TabKey::ask(self.tabs.key.is_some() && !self.seen.plays());
  }

  #[must_use]
  pub fn switching(&self) -> Option<&Switching> {
    self.tabs.now.as_ref()
  }

  /// Their places as they are drawn: the arrows go by them.
  pub fn placed_windows(&mut self, places: Vec<Bounds<f32>>) {
    if let Some(s) = &mut self.tabs.now {
      s.places = places;
    }
  }

  pub(crate) fn turn_switch(&mut self, turn: Turn, cx: &mut Context<Self>) {
    TabKey::answer();
    match turn {
      Turn::Next { back } if self.tabs.now.is_none() => self.begin_switch(back, true, cx),
      Turn::Next { back } => self.step_switch((if back { -1 } else { 1 }, 0), cx),
      Turn::Go(x, y) => self.step_switch((x, y), cx),
      Turn::Take => {
        let chosen = self.tabs.now.as_ref();
        let chosen = chosen.and_then(|s| s.windows.get(s.at)).copied();
        match chosen {
          Some(id) => self.switch_to(id, cx),
          None => self.end_switch(cx),
        }
      }
      Turn::Leave => self.end_switch(cx),
      Turn::Shut => {
        let chosen = self.tabs.now.as_ref();
        if let Some(id) = chosen.and_then(|s| s.windows.get(s.at)) {
          self.close_window(*id, cx);
        }
      }
    }
  }

  fn step_switch(&mut self, (x, y): (i32, i32), cx: &mut Context<Self>) {
    let Some(s) = &mut self.tabs.now else { return };
    let many = s.windows.len();
    s.at = if s.places.len() == many {
      go(&s.places, s.at, (x, y))
    } else {
      (s.at as i32 + x).rem_euclid(many as i32) as usize
    };
    cx.notify();
  }

  /// `held`: it ends by itself where Alt came up without our being told.
  fn begin_switch(&mut self, back: bool, held: bool, cx: &mut Context<Self>) {
    let windows = self.tabs.recent.all().to_vec();
    if windows.is_empty() {
      return TabKey::done(self.tabs.time);
    }
    // With none in front, such as on the desktop, the last one is the next.
    let next = usize::from(self.seen.front == windows.first().copied());
    let last = windows.len() - 1;
    let at = if back { last } else { next.min(last) };
    let watching = cx.spawn(async move |this, cx| {
      let mut up = 0;
      while up < 2 {
        cx.background_executor().timer(LOOK).await;
        up = if !held || sys::alt_held() { 0 } else { up + 1 };
      }
      this.update(cx, Self::end_switch).ok();
    });
    self.tabs.now = Some(Switching {
      windows,
      at,
      places: Vec::new(),
      shown: None,
      _opening: Self::show_switch(cx),
      _watching: watching,
    });
    cx.notify();
  }

  /// Opens its window on the screen with the pointer.
  fn show_switch(cx: &Context<Self>) -> Task<()> {
    let asked = Instant::now();
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SOON).await;
      let at = desktop::cursor().unwrap_or_default();
      let mut all = desktop::monitors();
      all.sort_by_key(|m| !m.rect.contains(&at));
      let Some(monitor) = all.into_iter().next() else {
        return;
      };
      let (inside, rect) = (area(&monitor), on_screen(&monitor));
      let made = this.update(cx, |_, cx| {
        let state = cx.entity();
        let origin = monitor.logical().origin + inside.origin.map(gpui::px);
        let place = Bounds::new(origin, inside.size.map(gpui::px));
        let options = options(&monitor, place, cx);
        cx.open_window(options, move |_, cx| {
          cx.new(|cx| Switcher::new(state, monitor, inside.origin, cx))
        })
      });
      let Ok(made) = made else { return };
      let Ok(window) = made.await else { return };
      let id = window.update(cx, |_, w, _| desktop::window_id(w));
      // It may be over by now: then nothing is to be seen of it.
      let kept = this.update(cx, |s, _| {
        s.tabs
          .now
          .as_mut()
          .map(|s| s.shown = Some(window))
          .is_some()
      });
      if !kept.unwrap_or_default() {
        window.update(cx, |_, w, _| w.remove_window()).ok();
        return;
      }
      if let Ok(Some(id)) = id {
        sys::keep_out_of_focus(id);
        // Placed outside any update (`desktop::place_popup`).
        desktop::place_popup(id, rect);
        if lithe::platform::env_flag("TASKBAR_TRACE") {
          eprintln!("switcher after {} ms", asked.elapsed().as_millis());
        }
      }
    })
  }

  /// This one comes to the front, and it is over.
  pub fn switch_to(&mut self, id: isize, cx: &mut Context<Self>) {
    if sys::forward(id) {
      // The next press may come before we are told.
      self.seen.front = Some(id);
      self.tabs.recent.note(&self.seen);
    }
    self.end_switch(cx);
  }

  pub fn close_window(&self, id: isize, cx: &gpui::App) {
    let home = self.home.clone();
    let close = cx.background_spawn(async move {
      if let Err(e) = sys::close(id) {
        home.say("The window is still open", &e);
      }
    });
    close.detach();
  }

  pub(crate) fn end_switch(&mut self, cx: &mut Context<Self>) {
    TabKey::done(self.tabs.time);
    let Some(over) = self.tabs.now.take() else {
      return;
    };
    cx.notify();
    let Some(window) = over.shown else { return };
    cx.spawn(async move |_, cx| {
      window.update(cx, |v, w, cx| v.close(w, cx)).ok();
      cx.background_executor().timer(FADED).await;
      window.update(cx, |_, w, _| w.remove_window()).ok();
    })
    .detach();
  }

  /// Windows may come and go meanwhile.
  pub(crate) fn note_windows(&mut self, cx: &mut Context<Self>) {
    self.tabs.recent.note(&self.seen);
    let Some(s) = &mut self.tabs.now else { return };
    let (seen, at) = (&self.seen.windows, s.at);
    let before = s.windows[..at.min(s.windows.len())].iter();
    let gone = before
      .filter(|id| seen.iter().all(|w| w.id != **id))
      .count();
    s.windows.retain(|id| seen.iter().any(|w| w.id == *id));
    if s.windows.is_empty() {
      return self.end_switch(cx);
    }
    s.at = (at - gone).min(s.windows.len() - 1);
  }

  /// For the demo: `next`, `back`, `right`, `down`, `up`, `shut`, `take`,
  /// `leave`, as if Alt was held.
  pub(crate) fn demo_switch(&mut self, what: &str, cx: &mut Context<Self>) {
    let turn = match what {
      "next" | "back" if self.tabs.now.is_none() => {
        return self.begin_switch(what == "back", false, cx);
      }
      "next" | "back" => Turn::Next {
        back: what == "back",
      },
      "right" => Turn::Go(1, 0),
      "down" => Turn::Go(0, 1),
      "up" => Turn::Go(0, -1),
      "shut" => Turn::Shut,
      "take" => Turn::Take,
      _ => Turn::Leave,
    };
    self.turn_switch(turn, cx);
  }
}

/// [`area`], in physical pixels of all screens.
fn on_screen(monitor: &Monitor) -> Bounds<f32> {
  let (at, scale) = (area(monitor), monitor.scale);
  let side = |v: f32| (v * scale).round();
  let origin = monitor.rect.origin + point(side(at.origin.x), side(at.origin.y));
  Bounds::new(origin, size(side(at.size.width), side(at.size.height)))
}
