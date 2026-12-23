//! Alt+Tab, from the first press until Alt comes up: what is chosen, and the
//! window that shows it.

use std::time::{Duration, Instant};

use gpui::{
  AppContext as _, AsyncApp, Bounds, Context, Task, WeakEntity, WindowHandle, point, size,
};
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
/// A game that has the screen to itself is given so long to let go of it,
/// looked at so often, and the screen so long to settle.
const LETS_GO: Duration = Duration::from_millis(3000);
const ASKS: Duration = Duration::from_millis(40);
const SETTLES: Duration = Duration::from_millis(120);

pub struct Switching {
  /// Which it is, of all there were.
  number: u32,
  /// The last used first.
  pub windows: Vec<isize>,
  pub at: usize,
  /// Where each is, once they are shown.
  places: Vec<Bounds<f32>>,
  shown: Option<WindowHandle<Switcher>>,
  /// The game that has the screen to itself. Losing the keyboard to our
  /// window makes it let go of that; it has it back if nothing is chosen.
  game: Option<isize>,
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
  /// The choice under way, and how many there were.
  now: Option<Switching>,
  count: u32,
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
      count: 0,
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

  pub(crate) fn ask_tab(&self) {
    TabKey::ask(self.tabs.key.is_some(), self.seen.filled.front.is_some());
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
    let game = self.seen.front.filter(|_| self.seen.filled.front.is_some());
    let watching = cx.spawn(async move |this, cx| {
      let mut up = 0;
      while up < 2 {
        cx.background_executor().timer(LOOK).await;
        up = if !held || sys::alt_held() { 0 } else { up + 1 };
      }
      this.update(cx, Self::end_switch).ok();
    });
    self.tabs.count = self.tabs.count.wrapping_add(1);
    let number = self.tabs.count;
    self.tabs.now = Some(Switching {
      number,
      windows,
      at,
      places: Vec::new(),
      shown: None,
      game,
      _opening: Self::show_switch(number, game.is_some(), cx),
      _watching: watching,
    });
    cx.notify();
  }

  /// Opens its window on the screen with the pointer. Over what may be a `game`
  /// and has the screen to itself it takes the keyboard, which makes the game let go.
  fn show_switch(number: u32, game: bool, cx: &Context<Self>) -> Task<()> {
    let asked = Instant::now();
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SOON).await;
      // Asked now: a game may take the screen long after its window came up.
      let mut game = game && cx.background_spawn(async { desktop::exclusive() }).await;
      if !game {
        let none = |s: &mut Self, _: &mut Context<Self>| {
          if let Some(now) = &mut s.tabs.now {
            now.game = None;
          }
        };
        this.update(cx, none).ok();
      }
      loop {
        let Some(monitor) = pointed() else { return };
        let opened = Self::open_switch(&this, number, monitor.clone(), cx).await;
        let Some((window, id)) = opened else { return };
        if lithe::platform::env_flag("TASKBAR_TRACE") {
          eprintln!("switcher after {} ms", asked.elapsed().as_millis());
        }
        if !std::mem::take(&mut game) {
          return;
        }
        let since = Instant::now();
        loop {
          let ours = sys::forward(id);
          cx.background_executor().timer(ASKS).await;
          let holds = cx.background_spawn(async { desktop::exclusive() }).await;
          if !holds || since.elapsed() > LETS_GO {
            if lithe::platform::env_flag("TASKBAR_TRACE") {
              let ms = since.elapsed().as_millis();
              eprintln!("game: ours in front {ours}, still holds {holds}, {ms} ms");
            }
            break;
          }
        }
        cx.background_executor().timer(SETTLES).await;
        // The game may have had the screen at another size.
        if pointed().is_none_or(|now| now == monitor) {
          return;
        }
        window.update(cx, |_, w, _| w.remove_window()).ok();
      }
    })
  }

  /// Its window on a screen, or nothing where the choice is over by now.
  async fn open_switch(
    this: &WeakEntity<Self>,
    number: u32,
    monitor: Monitor,
    cx: &mut AsyncApp,
  ) -> Option<(WindowHandle<Switcher>, isize)> {
    let (inside, rect) = (area(&monitor), on_screen(&monitor));
    let made = this.update(cx, |_, cx| {
      let state = cx.entity();
      let origin = monitor.logical().origin + inside.origin.map(gpui::px);
      let place = Bounds::new(origin, inside.size.map(gpui::px));
      let options = options(&monitor, place, cx);
      cx.open_window(options, move |window, cx| {
        // Told right here: this may be given up while it waits, and nobody
        // would know of the window.
        let shown = window.window_handle().downcast::<Switcher>();
        let kept = state.update(cx, |s, _| {
          let now = s.tabs.now.as_mut().filter(|now| now.number == number);
          now.map(|now| now.shown = shown).is_some()
        });
        if !kept {
          // It is over by now: nothing is to be seen of it.
          window.defer(cx, |window, _| window.remove_window());
        }
        cx.new(|cx| Switcher::new(state, monitor, inside.origin, cx))
      })
    });
    let window = made.ok()?.await.ok()?;
    let id = window.update(cx, |_, w, _| desktop::window_id(w)).ok()??;
    sys::keep_out_of_focus(id);
    // Placed outside any update (`desktop::place_popup`).
    desktop::place_popup(id, rect);
    Some((window, id))
  }

  /// This one comes to the front, and it is over.
  pub fn switch_to(&mut self, id: isize, cx: &mut Context<Self>) {
    if sys::forward(id) {
      // The next press may come before we are told.
      self.seen.front = Some(id);
      self.tabs.recent.note(&self.seen);
      if let Some(now) = &mut self.tabs.now {
        now.game = None;
      }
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
    // Nothing was chosen: the game goes on.
    if let Some(game) = over.game {
      let back = sys::forward(game);
      if lithe::platform::env_flag("TASKBAR_TRACE") {
        eprintln!("game: in front again {back}");
      }
    }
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

/// The screen with the pointer.
fn pointed() -> Option<Monitor> {
  let at = desktop::cursor().unwrap_or_default();
  let mut all = desktop::monitors();
  all.sort_by_key(|m| !m.rect.contains(&at));
  all.into_iter().next()
}

/// [`area`], in physical pixels of all screens.
fn on_screen(monitor: &Monitor) -> Bounds<f32> {
  let (at, scale) = (area(monitor), monitor.scale);
  let side = |v: f32| (v * scale).round();
  let origin = monitor.rect.origin + point(side(at.origin.x), side(at.origin.y));
  Bounds::new(origin, size(side(at.size.width), side(at.size.height)))
}
