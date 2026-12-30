//! The bar of one screen.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
  AppContext as _, Bounds, Context, Entity, FocusHandle, Pixels, Point, RenderImage, ScrollHandle,
  SharedString, Subscription, Task, Window, point, px,
};
use lithe::platform::InputRegion;
use lithe::platform::desktop::{self, Monitor};
use lithe::platform::elsewhere::Elsewhere;
use lithe::{Anchors, Host, Line, Motion, Pointer, Scrollbars, Sliders};
use look::{Contents, Mark, MenuHost, MenuItem, Menus, Pressed};
use plugin::PartOfScreen;

use crate::LEND;
use crate::brought::Files;
use crate::drag::{Grab, Held, Spots, Track};
use crate::draw::{Ghost, Tip};
use crate::jump::{Group, Jump, Kind};
use crate::model::{Click, Entry, Seen, Shown, click, covered, focused, follow, press, swung};
use crate::notes::Listed;
use crate::notice::Press;
use crate::panel::BUTTONS;
use crate::peek::Peeks;
use crate::pinned::Pinned;
use crate::plan::PAD;
use crate::sky::Places;
use crate::start::Search;
use crate::state::{State, When};
use crate::strip::Said;
use crate::sys;

/// The window takes input where the bar is, and a little around it, where its
/// shadow is.
pub const ROOM: f32 = 8.0;
/// How long a bar that was called stays once the pointer has left.
const LINGER: Duration = Duration::from_millis(450);
/// And once it has slipped through to the screen below: it comes back.
const SLIPPED: Duration = Duration::from_millis(900);
/// How long a menu waits for what the app has to add.
const PATIENCE: Duration = Duration::from_millis(150);
/// Between the bar and what opens above it.
pub const GAP: f32 = 4.0;
/// What Start's button goes by.
pub const START: &str = "start";
/// Room for a window's name in a menu.
const TITLE: usize = 34;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
  Forward(isize),
  Close(Vec<isize>),
  Launch(String),
  Pin(String, bool),
  Tasks,
  Menu,
  /// Windows' own bar, for a while.
  Lend,
  /// A row the app itself has, and its program.
  Jump(Jump, String),
  /// Start an app from Windows' list, also with all rights.
  Start(String),
  Admin(String),
  /// It is in our Start, or no longer.
  Starter(String, bool),
  /// Open a folder in Start, also to name it.
  Folder(u64, bool),
  /// Its apps are beside each other again.
  Scatter(u64),
  /// An app goes into that folder, or comes out of its own.
  Into(String, Option<u64>),
  /// An app and its program are on the bar, or no longer.
  PinApp(String, String, bool),
  /// Type with this layout.
  Type(isize),
  /// The bar's space on its screen is kept free, though others are tucked.
  Keep(bool),
}

#[expect(
  clippy::struct_excessive_bools,
  reason = "each is about something else"
)]
pub struct View {
  pub(crate) state: Entity<State>,
  pub(crate) monitor: Monitor,
  /// Where the window starts on the screen, in physical pixels.
  origin: Point<f32>,
  pub(crate) m: Motion,
  pub(crate) ptr: Pointer,
  pub(crate) anchors: Anchors,
  pub(crate) region: InputRegion,
  pub(crate) menus: Menus<Do>,
  pub(crate) focus: FocusHandle,
  pub(crate) shown: Vec<Shown>,
  /// The pictures on apps' icons, also while they go.
  pub(crate) badges: HashMap<String, Arc<RenderImage>>,
  /// The windows as they were last time, to see which went down or came up.
  seen: Seen,
  /// The pointer is on the bar, or was a moment ago.
  near: bool,
  leaving: Option<Task<()>>,
  /// A window was put over the bar. The pointer that did it may still be
  /// there, and doesn't call it back while it goes.
  yields: bool,
  /// Its window is no menu: it belongs in pictures of the screen.
  pub(crate) part: Option<PartOfScreen>,
  /// It is out, not tucked away.
  pub(crate) out: bool,
  /// The button whose menu was opened last.
  pub(crate) asked: Option<String>,
  /// Tells of presses outside the bar, while the popup is open.
  pub(crate) elsewhere: Option<Elsewhere>,
  /// Where the bar is when it is out, and where it is now.
  pub(crate) rest: Vec<Bounds<Pixels>>,
  pub(crate) now: Vec<Bounds<Pixels>>,
  /// What is named: it stays while it fades.
  pub(crate) tip: Tip,
  /// The popup with the tray's icons is open.
  pub(crate) pop: bool,
  /// The button whose panel is open, and where that is.
  pub(crate) panel: Option<&'static str>,
  pub(crate) panel_at: Option<Bounds<Pixels>>,
  /// The month shown, counted from this one, and which way it was turned.
  pub(crate) month: i32,
  pub(crate) turned: f32,
  pub(crate) rolled: f32,
  /// How far the wheel is to the next that plays, and which way it went.
  pub(crate) wheel: f32,
  pub(crate) spun: f32,
  pub(crate) strips: ScrollHandle,
  /// The Bluetooth devices are shown in place of the tiles.
  pub(crate) devices: bool,
  pub(crate) around: ScrollHandle,
  pub(crate) search: Search,
  pub(crate) listed: ScrollHandle,
  pub(crate) pins: Pinned,
  /// The power button has become the ways to leave.
  pub(crate) ending: bool,
  /// What an app offers is being asked for.
  asking: Task<()>,
  /// The apps whose notifications are all shown.
  pub(crate) opened: HashSet<String>,
  pub(crate) places: Places,
  pub(crate) noted: ScrollHandle,
  pub(crate) listed_notes: Listed,
  pub(crate) sliders: Sliders,
  pub(crate) voices: ScrollHandle,
  pub(crate) rails: Scrollbars,
  pub(crate) shutting: Task<()>,
  /// The press closed the menu of what it is on: its click doesn't open it.
  pub(crate) again: bool,
  /// The glyph on Start: it stays while it fades.
  pub(crate) signed: &'static str,
  /// The layouts' names, the latest last: one stays while it fades.
  pub(crate) typed: Vec<String>,
  /// What is dragged, and whether a drag has just ended: the click that
  /// comes with that is none.
  pub(crate) grab: Option<Grab>,
  pub(crate) files: Files,
  pub(crate) landed: bool,
  pub(crate) tracks: Track,
  pub(crate) spots: Spots,
  pub(crate) ghosts: Vec<Ghost>,
  /// How far the apps are scrolled, and the one that is to be seen.
  pub(crate) scroll: f32,
  pub(crate) reveal: Option<String>,
  /// A drag at the end of them scrolls.
  pub(crate) rolls: bool,
  pub(crate) rolling: Task<()>,
  /// What plays, where it is drawn, and how wide each widget is.
  pub(crate) said: Said,
  pub(crate) full: HashMap<&'static str, f32>,
  /// Windows shown small above their app.
  pub(crate) peeks: Peeks,
  /// The tray icon that was last told of the pointer.
  pub(crate) told: Option<SharedString>,
  _kept: [Subscription; 2],
}

impl Host for View {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl MenuHost for View {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn turned_away(&mut self, cx: &mut Context<Self>) {
    self.pop = self.pop && self.grab.is_some();
    self.set_panel(None, cx);
    self.menus.shut();
    if self.peeks.held().is_some() {
      self.peeks.shut(None);
    }
    cx.notify();
  }

  fn chose(&mut self, act: Do, window: &mut Window, cx: &mut Context<Self>) -> bool {
    let state = self.state.clone();
    match act {
      Do::Forward(id) => Self::aside(cx, move || _ = sys::forward(id)),
      Do::Close(ids) => {
        self.give_back(cx);
        let home = state.read(cx).home.clone();
        Self::aside(cx, move || {
          for id in ids {
            if let Err(why) = sys::close(id) {
              home.say("A window was not closed", &why);
            }
          }
        });
      }
      Do::Launch(app) => state.update(cx, |s, cx| s.launch(&app, cx)),
      Do::Pin(app, on) => {
        self.give_back(cx);
        state.update(cx, |s, cx| s.pin(&app, on, cx));
      }
      Do::Jump(jump, program) => {
        self.set_panel(None, cx);
        let home = state.read(cx).home.clone();
        Self::aside(cx, move || {
          if let Err(why) = sys::jump_to(&jump, &program) {
            home.say("It did not open", &why);
          }
        });
      }
      Do::Start(id) => {
        self.set_panel(None, cx);
        state.update(cx, |s, cx| s.start(&id, cx));
      }
      Do::Admin(id) => {
        self.set_panel(None, cx);
        let home = state.read(cx).home.clone();
        Self::aside(cx, move || {
          if let Err(why) = sys::launch_as_admin(&id) {
            home.say("It did not start", &why);
          }
        });
      }
      Do::Starter(id, on) => {
        self.search_again(window, cx);
        state.update(cx, |s, cx| s.keep_in_start(&id, on, cx));
      }
      Do::Folder(id, rename) => self.open_folder(id, rename, window, cx),
      Do::Scatter(id) => {
        self.search_again(window, cx);
        state.update(cx, |s, cx| {
          s.change_board(|b| b.scatter(id), cx);
          s.keep_board(cx);
        });
      }
      Do::Into(app, folder) => {
        self.search_again(window, cx);
        state.update(cx, |s, cx| s.move_in_start(&app, folder, cx));
      }
      Do::PinApp(app, program, on) => {
        self.search_again(window, cx);
        state.update(cx, |s, cx| s.pin_app(&app, &program, on, cx));
      }
      Do::Tasks => state.read(cx).home.open("tasks", false),
      Do::Menu => self.open_winoxide(cx),
      Do::Lend => state.read(cx).lend(),
      Do::Type(layout) => {
        let s = state.read(cx);
        if let Some(front) = s.seen.front {
          let home = s.home.clone();
          Self::aside(cx, move || {
            sys::forward(front);
            if let Err(why) = sys::type_with(front, layout) {
              home.say("The keyboard's layout was not changed", &why);
            }
          });
        }
      }
      Do::Keep(on) => {
        self.give_back(cx);
        let monitor = self.monitor.clone();
        state.update(cx, |s, cx| s.keep_free(&monitor, on, cx));
      }
    }
    false
  }
}

impl View {
  pub fn new(
    state: Entity<State>,
    monitor: Monitor,
    origin: Point<f32>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let kept = [
      cx.observe(&state, |this: &mut Self, _, cx| this.take(cx)),
      cx.observe_window_activation(window, |this: &mut Self, window, cx| {
        if !window.is_window_active() {
          this.turned_away(cx);
        }
      }),
    ];
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    let mut this = Self {
      state,
      monitor,
      origin,
      m,
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      region: InputRegion::default(),
      menus: Menus::default(),
      focus: cx.focus_handle(),
      shown: Vec::new(),
      badges: HashMap::new(),
      seen: Seen::default(),
      near: false,
      leaving: None,
      yields: false,
      out: true,
      asked: None,
      elsewhere: None,
      rest: Vec::new(),
      now: Vec::new(),
      tip: Tip::default(),
      pop: false,
      panel: None,
      panel_at: None,
      month: 0,
      turned: 0.0,
      rolled: 0.0,
      wheel: 0.0,
      spun: 0.0,
      strips: ScrollHandle::new(),
      devices: false,
      around: ScrollHandle::new(),
      search: Search::new(window, cx),
      listed: ScrollHandle::new(),
      pins: Pinned::new(window, cx),
      ending: false,
      asking: Task::ready(()),
      opened: HashSet::new(),
      places: Places::new(window, cx),
      noted: ScrollHandle::new(),
      listed_notes: Listed::default(),
      sliders: Sliders::default(),
      voices: ScrollHandle::new(),
      rails: Scrollbars::default(),
      shutting: Task::ready(()),
      again: false,
      signed: "lock",
      typed: Vec::new(),
      grab: None,
      files: Files::default(),
      landed: false,
      tracks: Track::default(),
      spots: Spots::default(),
      ghosts: Vec::new(),
      scroll: 0.0,
      reveal: None,
      part: None,
      rolls: false,
      rolling: Task::ready(()),
      said: Said::default(),
      full: HashMap::new(),
      peeks: Peeks::default(),
      told: None,
      _kept: kept,
    };
    this.take(cx);
    this
  }

  /// Takes over what there is now.
  fn take(&mut self, cx: &mut Context<Self>) {
    let state = self.state.read(cx);
    let (now, seen) = (state.entries(self.monitor.index), state.seen.clone());
    let turned = swung(&self.seen, &seen);
    let (came, left) = focused(&self.seen, &seen);
    if seen.moving || self.seen.moving {
      // The pointer is busy with that window, also where the bar is.
      self.near = false;
      self.leaving = None;
      self.yields = true;
    }
    if self.seen.ours && !seen.ours && self.asked.as_deref() == Some(START) {
      self.asked = None;
    }
    self.seen = seen;
    let front = |all: &[Shown]| {
      let front = all.iter().find(|s| s.entry.front);
      front.map(|s| s.entry.app.clone())
    };
    let was = front(&self.shown);
    let calls = |all: &[Shown]| -> Vec<String> {
      let calls = all.iter().filter(|s| s.entry.wants);
      calls.map(|s| s.entry.app.clone()).collect()
    };
    let called = calls(&self.shown);
    follow(&mut self.shown, now);
    let is = front(&self.shown);
    if is.is_some() && is != was {
      self.reveal = is;
    }
    for app in calls(&self.shown) {
      if !called.contains(&app) {
        self.push(&app, false);
      }
    }
    // Only where the window belongs: elsewhere the icon is just a pin.
    for (id, app, down) in turned {
      if self.shown.iter().any(|s| s.entry.here.contains(&id)) {
        self.push(&app, down);
      }
    }
    for (of, forward) in [(came, true), (left, false)] {
      let here = |id: &isize| self.shown.iter().any(|s| s.entry.here.contains(id));
      if let Some((_, app)) = of.filter(|(id, _)| here(id)) {
        self.nod(&app, forward);
      }
    }
    cx.notify();
  }

  /// Something that may wait for another program.
  pub(crate) fn aside(cx: &Context<Self>, what: impl FnOnce() + Send + 'static) {
    cx.background_spawn(async move { what() }).detach();
  }

  /// A menu takes the focus. Closed without anything else getting it, it goes
  /// back to where it was.
  pub(crate) fn give_back(&self, cx: &Context<Self>) {
    if let Some(front) = self.state.read(cx).seen.front {
      Self::aside(cx, move || _ = sys::forward(front));
    }
  }

  /// Winoxide's menu, over Start, which stays lit under it.
  pub(crate) fn open_winoxide(&mut self, cx: &mut Context<Self>) {
    let at = self.anchors.get(START).map_or_else(
      || desktop::cursor().unwrap_or(self.origin),
      |b| self.on_screen(point(b.center().x, b.top() - px(PAD + GAP))),
    );
    self.menus.shut();
    self.set_panel(None, cx);
    self.asked = Some(START.into());
    self.state.read(cx).home.menu(at);
    cx.notify();
  }

  /// How tall the window is.
  pub(crate) fn tall(&self) -> f32 {
    (self.monitor.rect.bottom() - self.origin.y) / self.monitor.scale
  }

  fn on_screen(&self, at: Point<Pixels>) -> Point<f32> {
    let on = |v: Pixels| f32::from(v) * self.monitor.scale;
    self.origin + point(on(at.x), on(at.y))
  }

  pub(crate) fn physical(&self, b: Bounds<Pixels>) -> Bounds<f32> {
    Bounds::from_corners(self.on_screen(b.origin), self.on_screen(b.bottom_right()))
  }

  pub(crate) fn clicked(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
    if self.menus.shut() {
      cx.notify();
    }
    let held = self.peeks.held() == Some(&entry.app);
    self.peeks.shut(Some(&entry.app));
    let again = std::mem::take(&mut self.again);
    let does = click(entry, &self.state.read(cx).seen);
    match does {
      Click::Start => self.state.update(cx, |s, cx| s.launch(&entry.app, cx)),
      Click::Forward(id) => Self::aside(cx, move || _ = sys::forward(id)),
      Click::Minimize(id) => sys::minimize(id),
      Click::Ask if held => self.give_back(cx),
      Click::Ask if again => {}
      // The same as resting on it shows, if that isn't too many.
      Click::Ask if self.fits(entry, window, cx) => {
        self.pop = false;
        self.set_panel(None, cx);
        self.peeks.hold(&entry.app);
        self.listen(window, cx);
      }
      Click::Ask => {
        let rows = self.windows(entry, cx);
        self.open_menu(&key_of(entry), rows, window, cx);
      }
    }
  }

  /// The Windows key with its number: its next window, or `another` one.
  pub(crate) fn press_app(&mut self, at: usize, another: bool, cx: &mut Context<Self>) {
    let mut there = self.shown.iter().filter(|s| !s.gone);
    let Some(entry) = there.nth(at).map(|s| s.entry.clone()) else {
      return;
    };
    self.peeks.shut(None);
    let does = press(&entry, &self.state.read(cx).seen);
    match does {
      Click::Forward(id) if !another => Self::aside(cx, move || _ = sys::forward(id)),
      Click::Minimize(id) if !another => sys::minimize(id),
      _ => self.state.update(cx, |s, cx| s.launch(&entry.app, cx)),
    }
  }

  /// A row for each window of an app here.
  fn windows(&self, entry: &Entry, cx: &Context<Self>) -> Vec<MenuItem<Do>> {
    let seen = &self.state.read(cx).seen;
    let row = |id: &isize| {
      let w = seen.windows.iter().find(|w| w.id == *id)?;
      let hint = if w.minimized { "Minimized" } else { "" };
      Some(MenuItem::new("window", cut(&w.title), Do::Forward(*id)).hint(hint))
    };
    entry.here.iter().filter_map(row).collect()
  }

  /// Does it once it is known what rows an app has, or after a moment without.
  pub(crate) fn with_jumps(
    &mut self,
    app: String,
    program: String,
    window: &mut Window,
    cx: &mut Context<Self>,
    then: impl FnOnce(&mut Self, Vec<Group>, &mut Window, &mut Context<Self>) + 'static,
  ) {
    let work = cx.background_spawn(async move { sys::jumps(&app, &program) });
    let late = cx.background_executor().timer(PATIENCE);
    self.asking = cx.spawn_in(window, async move |this, cx| {
      let late = async {
        late.await;
        Vec::new()
      };
      let jumps = crate::first(work, late).await;
      this
        .update_in(cx, |v, window, cx| then(v, jumps, window, cx))
        .ok();
    });
  }

  /// What an app offers: its lists lead to more rows, and what it can do is
  /// there at once.
  pub(crate) fn jump_rows(
    &self,
    app: &str,
    jumps: Vec<Group>,
    cx: &Context<Self>,
  ) -> Vec<MenuItem<Do>> {
    let s = self.state.read(cx);
    let program = s.program_of(app);
    let (mut lists, mut tasks) = (Vec::new(), Vec::new());
    for Group { kind, rows } in jumps {
      let rows = rows.into_iter().map(|(label, jump)| MenuItem {
        mark: Mark::None,
        ..MenuItem::new("", cut(&label), Do::Jump(jump, program.clone()))
      });
      let name = match kind {
        Kind::Tasks => {
          tasks.extend(rows);
          continue;
        }
        Kind::Recent => "Recent".to_string(),
        Kind::Frequent => "Frequent".to_string(),
        Kind::Named(name) => cut(&name),
      };
      lists.push(MenuItem::leading(name, rows.collect()));
    }
    lists.extend(tasks);
    lists
  }

  pub(crate) fn app_menu(&mut self, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
    let entry = entry.clone();
    let (app, program) = (entry.app.clone(), entry.program.clone());
    self.with_jumps(app, program, window, cx, move |v, jumps, window, cx| {
      v.entry_menu(&entry, jumps, window, cx);
    });
  }

  fn entry_menu(
    &mut self,
    entry: &Entry,
    jumps: Vec<Group>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let mut rows = self.windows(entry, cx);
    let some = !rows.is_empty();
    let mut jumps = self.jump_rows(&entry.app, jumps, cx);
    if let Some(first) = jumps.first_mut().filter(|_| some) {
      first.apart = true;
    }
    let before = some || !jumps.is_empty();
    rows.append(&mut jumps);
    let name = self.name(entry, cx);
    let open = if some {
      "New window".into()
    } else {
      format!("Open {name}")
    };
    let open = MenuItem::new("newwindow", open, Do::Launch(entry.app.clone()));
    rows.push(if before { open.apart() } else { open });
    let (glyph, label) = if entry.pinned {
      ("unpin", "Unpin")
    } else {
      ("pin", "Pin")
    };
    let pin = Do::Pin(entry.app.clone(), !entry.pinned);
    rows.push(MenuItem::new(glyph, label, pin));
    if some {
      let label = match entry.here.len() {
        1 => "Close window".into(),
        n => format!("Close all {n} windows"),
      };
      rows.push(MenuItem::new("close", label, Do::Close(entry.here.clone())).apart());
    }
    self.open_menu(&key_of(entry), rows, window, cx);
  }

  /// The keyboard's layouts, over the one in use. A second click closes it.
  pub(crate) fn layout_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if std::mem::take(&mut self.again) {
      return;
    }
    let layouts = &self.state.read(cx).layouts;
    let rows = layouts.all.iter().enumerate().map(|(i, l)| MenuItem {
      mark: Mark::Tick(i == layouts.at),
      ..MenuItem::new("", l.name.clone(), Do::Type(l.id)).hint(l.short.clone())
    });
    let rows = rows.collect();
    self.open_menu("typing", rows, window, cx);
  }

  /// Over the button that goes by `key`.
  fn open_menu(
    &mut self,
    key: &str,
    rows: Vec<MenuItem<Do>>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let contents = Contents {
      strip: Vec::new(),
      rows,
    };
    if let Some(mut control) = self.anchors.get(key) {
      // Clear of the bar, not only of the button.
      let lift = px(PAD + GAP);
      control.origin.y -= lift;
      control.size.height += lift;
      self.asked = Some(key.into());
      self.menus.open_beside(control, Line::Center, contents);
      self.listen(window, cx);
    }
  }

  /// A menu is open: keys and a click elsewhere are for it.
  pub(crate) fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    let id = desktop::window_id(window);
    cx.spawn(async move |this, cx| {
      if id.is_some() {
        // Outside any update: Windows calls back.
        let handle = this.update(cx, |_, cx| {
          let me = cx.entity();
          cx.windows().into_iter().find_map(|w| {
            let w = w.downcast::<Self>()?;
            (w.entity(cx).ok()? == me).then_some(w)
          })
        });
        if let Ok(Some(handle)) = handle {
          handle.update(cx, |_, w, _| desktop::activate(w)).ok();
        }
      }
    })
    .detach();
    cx.notify();
  }

  pub(crate) fn key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
    if key == "escape" && !self.menus.is_open() && self.shut_folder(cx) {
      self.search_again(window, cx);
      return;
    }
    let held = self.peeks.held().is_some();
    if key == "escape" && !self.menus.is_open() && (self.pop || self.panel.is_some() || held) {
      self.pop = false;
      if held {
        self.peeks.shut(None);
      }
      self.set_panel(None, cx);
      self.give_back(cx);
    }
    let was = self.menus.is_open();
    if let Pressed::Chose(act) = self.menus.key(key) {
      look::choose(self, act, window, cx);
    } else if was && !self.menus.is_open() && !self.search_again(window, cx) {
      self.give_back(cx);
    }
    cx.notify();
  }

  pub(crate) fn name(&self, entry: &Entry, cx: &Context<Self>) -> SharedString {
    let known = self.state.read(cx).known.get(&entry.app);
    known.map(|k| k.name.clone()).unwrap_or_default()
  }

  /// Something of the bar is open or held.
  fn busy(&self) -> bool {
    let open =
      self.menus.is_open() || self.pop || self.panel.is_some() || self.peeks.open().is_some();
    open || self.grab.is_some()
  }

  /// Whether the bar is to step aside, and whether altogether.
  pub(crate) fn steps_aside(&self, cx: &Context<Self>) -> (bool, bool) {
    let s = self.state.read(cx);
    // Over what fills the screen it comes out with its Start, and only then.
    let filled = s.seen.filled.has(self.monitor.index) && !self.starts();
    let away = s.lent || filled;
    // Under a menu of ours, Winoxide's too, it stays as it is.
    let wanted = self.near || self.busy() || s.seen.start || s.seen.ours && self.out;
    let over = || {
      let mut parts = self.rest.iter();
      parts.any(|b| covered(&s.seen, self.physical(*b)))
    };
    (
      s.when_on(&self.monitor) == When::Tuck && !wanted && over(),
      away,
    )
  }

  /// Opens the popup with the tray's icons, or closes it.
  pub(crate) fn toggle_pop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if !self.state.read(cx).has_tray() {
      return self.state.read(cx).lend();
    }
    self.shutting = Task::ready(());
    self.pop = !self.pop;
    if self.pop {
      self.menus.shut();
      self.set_panel(None, cx);
      self.listen(window, cx);
    } else {
      self.give_back(cx);
    }
    cx.notify();
  }

  /// Whether a place on the screen is on the bar, out or tucked, or close by.
  fn around(&self, at: Point<f32>) -> bool {
    let room = ROOM * self.monitor.scale;
    let on = |b: &Bounds<Pixels>| self.physical(*b).dilate(room).contains(&at);
    self.rest.iter().chain(&self.now).any(on)
  }

  /// Whether a place is right under the bar, on the screen below.
  fn slipped(&self, at: Point<f32>) -> bool {
    let screen = self.monitor.rect;
    let on = |b: &Bounds<Pixels>| {
      let b = self.physical(*b);
      b.left() <= at.x && at.x <= b.right()
    };
    at.y >= screen.bottom()
      && at.y < screen.bottom() + screen.size.height
      && self.rest.iter().any(on)
  }

  /// The pointer is on the bar. It is asked where it went, as leaving a
  /// window this small isn't always told.
  pub(crate) fn called(&mut self, cx: &mut Context<Self>) {
    // What lies there may have changed, and not the pointer have come. Then
    // the bar came out for nobody, went back, and that called it again.
    let here = desktop::cursor().is_none_or(|at| self.around(at));
    if self.near || !here || self.state.read(cx).seen.moving {
      return;
    }
    if self.yields && !self.out && !self.m.is_settled("tucked") {
      return;
    }
    self.yields = false;
    self.near = true;
    cx.notify();
    self.leaving = Some(cx.spawn(async move |this, cx| {
      let mut last = Instant::now();
      loop {
        cx.background_executor()
          .timer(Duration::from_millis(120))
          .await;
        let at = desktop::cursor();
        let left = this.update(cx, |v, cx| {
          if at.is_some_and(|at| v.around(at)) || v.busy() {
            last = Instant::now();
          }
          let slipped = at.is_some_and(|at| v.slipped(at));
          let left = last.elapsed() > if slipped { SLIPPED } else { LINGER };
          if left {
            v.near = false;
            cx.notify();
          }
          left
        });
        if left.unwrap_or(true) {
          return;
        }
      }
    }));
  }

  /// The bar's own menu, over the first piece of it.
  fn demo_press(&self, which: &str, cx: &Context<Self>) {
    let (which, how) = which.split_once(' ').unwrap_or((which, "left"));
    let (bar, popup) = self.state.read(cx).icons();
    let mut all = bar.into_iter().chain(popup);
    let how = match how {
      "right" => Press::Right,
      "twice" => Press::Double,
      "over" => Press::Over,
      _ => Press::Left,
    };
    if let Some(n) = which.parse().ok().and_then(|i| all.nth(i))
      && let Some(place) = self.anchors.get(&format!("tray:{}", n.key))
    {
      self.state.read(cx).press(n.id, how, self.physical(place));
    }
  }

  /// The first of the apps' own buttons is called `key`.
  fn demo_name(&self, which: &str, cx: &Context<Self>) -> String {
    let buttons = &self.state.read(cx).buttons;
    match buttons.iter().next() {
      Some((window, all)) if which == "key" && !all.is_empty() => {
        format!("key:{window}:{}", all[0].0.id)
      }
      _ => which.into(),
    }
  }

  fn demo_start(&mut self, name: &str, which: &str, window: &mut Window, cx: &mut Context<Self>) {
    match name {
      "find" => {
        let typed = which.to_string();
        self.search.field.update(cx, |f, cx| {
          f.set_text(&typed, cx);
          cx.emit(lithe::text_field::TextFieldEvent::Changed);
        });
      }
      "place" => self.places.field().clone().update(cx, |f, cx| {
        f.set_text(which, cx);
        cx.emit(lithe::text_field::TextFieldEvent::Changed);
      }),
      "take" => self.take_place(which.parse().unwrap_or(0), window, cx),
      "pins" => self.demo_pins(which, window, cx),
      // As if the windows of an app asked for the user, or not any more.
      "calls" => {
        let nth = which.parse().ok().and_then(|i: usize| self.shown.get(i));
        let app = nth.map(|s| s.entry.app.clone());
        self.state.update(cx, |s, cx| {
          for w in &mut s.seen.windows {
            w.wants = Some(&w.app) == app.as_ref();
          }
          cx.notify();
        });
      }
      "devices" => self.devices = which == "on",
      "ending" => self.ending = which == "on",
      // The menu of the app that is found first.
      _ => {
        let s = self.state.read(cx);
        let first = crate::apps::found(&s.apps, which).first().copied().cloned();
        if let (Some(app), Some(at)) = (first, self.panel_at) {
          self.start_menu(&app, at.center(), window, cx);
        }
      }
    }
  }

  fn demo_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if let Some(b) = self.rest.first() {
      let at = point(b.left() + px(3.0), b.center().y);
      self.bar_menu(at, window, cx);
    }
  }

  pub fn demo(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
    let (name, which) = step.split_once(' ').unwrap_or((step, "0"));
    let entry = which
      .parse::<usize>()
      .ok()
      .and_then(|i| self.shown.get(i))
      .map(|s| s.entry.clone());
    cx.notify();
    match (name, entry.clone()) {
      ("click", Some(entry)) => self.clicked(&entry, window, cx),
      ("menu", _) if which == START => self.open_winoxide(cx),
      ("menu", _) if which == "bar" => self.demo_menu(window, cx),
      ("free", _) => look::choose(self, Do::Keep(which == "on"), window, cx),
      ("menu", Some(entry)) => self.app_menu(&entry, window, cx),
      ("over", _) => {
        self.near = true;
        self.leaving = None;
        cx.notify();
      }
      ("out", _) => {
        self.near = false;
        cx.notify();
      }
      ("name", _) => {
        let what = entry.map_or_else(|| self.demo_name(which, cx), |e| format!("app:{}", e.app));
        self.ptr.hovered = (what != "none").then(|| what.into());
        cx.notify();
      }
      ("peek", Some(entry)) => self.peeks.fix(Some(entry.app)),
      // As it is where there are no live pictures.
      ("hold", Some(entry)) => self.peeks.hold(&entry.app),
      ("unpeek", _) => self.peeks.shut(None),
      ("pop", _) => self.toggle_pop(window, cx),
      ("panel", _) if which == START => self.toggle_start(window, cx),
      ("panel", _) if which == "weather" => self.toggle_weather(window, cx),
      ("place" | "take" | "find" | "pins" | "devices" | "ending" | "right" | "calls", _) => {
        self.demo_start(name, which, window, cx);
      }
      ("panel", _) => {
        if let Some(button) = BUTTONS.into_iter().find(|b| *b == which) {
          self.toggle_panel(button, window, cx);
        }
      }
      ("turn", _) => {
        let by: i32 = which.parse().unwrap_or(1);
        self.spun = by as f32;
        self.state.update(cx, |s, cx| s.turn_media(by, cx));
      }
      ("month", _) => self.turn_month(which.parse().unwrap_or_default(), cx),
      // As if its window got the focus, or lost it.
      ("focus" | "unfocus", Some(entry)) => {
        self.nod(&entry.app, name == "focus");
        cx.notify();
      }
      ("grab", _) => {
        let (kind, which) = which.split_once(' ').unwrap_or((which, "0"));
        let which = which.parse().unwrap_or(0);
        let held = if kind == "app" {
          self
            .shown
            .get(which)
            .map(|s| Held::App(s.entry.app.clone()))
        } else {
          let (bar, popup) = self.state.read(cx).icons();
          let mut all = bar.into_iter().chain(popup);
          all.nth(which).map(|n| Held::Icon(n.key))
        };
        if let Some(held) = held {
          let from = self.tracks.at(&held.key()).unwrap_or_default();
          self.take_hold(held, from.map(px) + point(px(3.), px(-4.)));
        }
      }
      ("pull", _) => {
        let way = which.split_once(',');
        let way = way.and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
        if let (Some((x, y)), Some(g)) = (way, &self.grab) {
          let to = g.from + point(px(x), px(y));
          self.pull(to, cx);
        }
      }
      ("drop", _) => self.let_go(cx),
      ("scroll", _) => {
        self.scroll = which.parse().unwrap_or_default();
        cx.notify();
      }
      ("press", _) => self.demo_press(which, cx),
      ("front", Some(entry)) => {
        self.state.update(cx, |s, cx| {
          s.seen.front = entry.here.first().copied();
          cx.notify();
        });
      }
      ("types", _) => self.layout_menu(window, cx),
      ("key", _) => self.key(which, window, cx),
      ("shut", _) => {
        self.menus.shut();
        cx.notify();
      }
      _ => eprintln!("no such step: {step}"),
    }
  }
}

/// What an app's button goes by.
fn key_of(entry: &Entry) -> String {
  Held::App(entry.app.clone()).key()
}

pub fn cut(title: &str) -> String {
  if title.is_empty() {
    return "Untitled".into();
  }
  if title.chars().count() <= TITLE {
    return title.into();
  }
  let start: String = title.chars().take(TITLE - 1).collect();
  format!("{}…", start.trim_end())
}

impl View {
  /// The bar's own menu, where none of its buttons is.
  pub(crate) fn bar_menu(
    &mut self,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) {
    let on_app = self
      .ptr
      .hovered
      .as_ref()
      .is_some_and(|k| k == START || k.starts_with("app:") || k.starts_with("tray:"));
    if on_app || self.menus.contains(at) {
      return;
    }
    let mut rows = vec![
      MenuItem::new("performance", "Task Manager", Do::Tasks),
      MenuItem::new("program", "Winoxide", Do::Menu),
      MenuItem::new("tray", LEND, Do::Lend).apart(),
    ];
    // Only where the screens may differ.
    let s = self.state.read(cx);
    if s.when == When::Tuck && s.bars.len() > 1 {
      let on = s.when_on(&self.monitor) == When::Keep;
      rows.push(MenuItem {
        mark: Mark::Tick(on),
        ..MenuItem::new("tray", "Keep its space free on this screen", Do::Keep(!on)).apart()
      });
    }
    let contents = Contents {
      strip: Vec::new(),
      rows,
    };
    self.asked = None;
    self.menus.open(at, contents, 0);
    self.listen(window, cx);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_long_title_is_cut() {
    assert_eq!(cut(""), "Untitled");
    assert_eq!(cut("Notes"), "Notes");
    let long = cut(&"word ".repeat(20));
    assert!(
      long.chars().count() <= TITLE && long.ends_with('…'),
      "{long}"
    );
  }
}
