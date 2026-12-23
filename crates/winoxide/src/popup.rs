//! The menu at the tray. Its window is there only while the menu is.

use std::time::Instant;

use gpui::{
  AppContext as _, Bounds, ClipboardItem, Context, FocusHandle, InteractiveElement as _,
  IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render, Styled as _, Subscription,
  WeakEntity, Window, div, px,
};
use lithe::platform::{InputRegion, desktop};
use lithe::{Host, Line, Motion, Pointer};
use look::{Contents, FONT, Mark, MenuHost, MenuItem, Menus, Pressed, Theme, picture};

use plugin::{Control, Kind, PartOfScreen, Value, What};

use crate::apps::{App, Change, Found};
use crate::shell::Shell;
use crate::{crash, sys};

/// Room for the shadow: the window is cut to what is drawn.
pub const SHADOW: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
  Open(App),
  Another(App),
  Change(Change),
  /// What a tool is for.
  Use(App, &'static str, Value),
  Shortcuts,
  Startup(bool),
  CopyVersion,
  /// Shows where the settings are, with the notes about crashes if there are
  /// any.
  Kept,
  Restart,
  Quit,
}

pub struct Popup {
  m: Motion,
  ptr: Pointer,
  region: InputRegion,
  pub focus: FocusHandle,
  menus: Menus<Do>,
  found: Vec<Found>,
  shell: WeakEntity<Shell>,
  /// The menu was shown: once it has folded away, the window goes.
  shown: bool,
  /// How many panels there were.
  panels: usize,
  /// While it is open, it belongs in pictures of the screen. Not while it
  /// folds away: a picture may have been what was chosen.
  pub part: Option<PartOfScreen>,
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

  fn turned_away(&mut self, cx: &mut Context<Self>) {
    self.dismiss(cx);
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    match act {
      Do::Open(app) => self.tell(cx, move |s, cx| s.launch(app, None, false, cx)),
      Do::Another(app) => self.tell(cx, move |s, cx| s.launch(app, None, true, cx)),
      Do::Restart => self.tell(cx, |_, cx| Shell::restart(cx)),
      Do::Quit => self.tell(cx, |_, cx| Shell::quit(cx)),
      Do::Change(change) => {
        self.tell(cx, move |s, _| s.change(change));
        return self.mark(change);
      }
      Do::Use(app, control, value) => {
        let change = Change::Set(app, control, value);
        self.tell(cx, move |s, _| s.apply(change));
        return self.mark(change);
      }
      Do::Shortcuts => self.tell(cx, Shell::show_shortcuts),
      Do::CopyVersion => {
        let version = format!("Winoxide {}", crash::VERSION);
        cx.write_to_clipboard(ClipboardItem::new_string(version));
      }
      Do::Kept => self.tell(cx, |_, cx| Shell::show_kept(cx)),
      Do::Startup(on) => {
        self.switch_startup(on, cx);
        return true;
      }
    }
    self.part = None;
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
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    Self {
      m,
      ptr: Pointer::default(),
      region: InputRegion::default(),
      focus: cx.focus_handle(),
      menus: Menus::default(),
      found: Vec::new(),
      shell,
      shown: false,
      panels: 0,
      part: None,
      _active: active,
    }
  }

  /// Opens the menu at `at`, in the window: at the pointer, or beside
  /// something there that stays as it is.
  pub fn show(
    &mut self,
    (at, beside): (Point<Pixels>, bool),
    found: Vec<Found>,
    startup: bool,
    cx: &mut Context<Self>,
  ) {
    self.shown = true;
    let contents = contents(&found, startup);
    if beside {
      let there = Bounds::new(at, gpui::Size::default());
      self.menus.open_beside(there, Line::Center, contents);
    } else {
      self.menus.open(at, contents, 0);
    }
    self.found = found;
    cx.notify();
  }

  /// Shows a change at once, without waiting for the plugin. False if it was
  /// something to do, which is done with the menu closed.
  fn mark(&mut self, change: Change) -> bool {
    let Some(found) = self.found.iter_mut().find(|f| f.app == change.app()) else {
      return false;
    };
    match change {
      Change::Set(_, _, Value::Done) => return false,
      Change::Set(_, id, value) => {
        // A tool that had stopped is started by being used.
        found.at_work |= found.tool.is_some();
        if let Some(touched) = found.controls.iter_mut().find(|c| c.id == id) {
          touched.take(value);
        }
      }
      Change::Switch(_, on) => found.at_work = on,
    }
    self.redraw_rows();
    true
  }

  /// A change went wrong: this is how things are.
  pub fn correct(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
    self.found = found;
    self.redraw_rows();
    cx.notify();
  }

  /// These have been silent for too long.
  pub fn mark_stuck(&mut self, stuck: &[App], cx: &mut Context<Self>) {
    let offered = self.found.iter().any(|f| f.stuck);
    for found in &mut self.found {
      found.stuck = found.stuck || stuck.contains(&found.app);
    }
    self.redraw_rows();
    if !offered {
      self.menus.add(vec![restart_row()]);
    }
    cx.notify();
  }

  /// Each plugin's row as it is now, in its place: rows never move under the
  /// pointer.
  fn redraw_rows(&mut self) {
    let Some(contents) = self.menus.contents() else {
      return;
    };
    contents.strip = self.found.iter().filter_map(tool).collect();
    for found in self.found.iter().filter(|f| f.tool.is_none()) {
      let row = contents.rows.iter_mut().find(|r| match r.act {
        Some(Do::Open(app) | Do::Change(Change::Switch(app, _))) => app == found.app,
        _ => false,
      });
      if let Some(row) = row {
        let new = plugin_row(found);
        *row = MenuItem {
          apart: row.apart,
          ..new
        };
      }
    }
  }

  pub fn dismiss(&mut self, cx: &mut Context<Self>) {
    self.part = None;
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
    if std::env::var_os("WINOXIDE_DEMO").is_some() {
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
    ..MenuItem::new("", "Start with Windows", Do::Startup(!on))
  }
}

fn about_row() -> MenuItem<Do> {
  let version = MenuItem::new(
    "copy",
    format!("Version {}", crash::VERSION),
    Do::CopyVersion,
  );
  let kept = MenuItem::new("folder", "Settings and crash notes", Do::Kept);
  MenuItem {
    mark: Mark::Glyph("info"),
    ..MenuItem::leading("About", vec![version.hint("Copy"), kept])
  }
}

fn restart_row() -> MenuItem<Do> {
  MenuItem::new("restart", "Restart Winoxide", Do::Restart)
}

/// An app is opened by its row, what runs in the background is switched by
/// it. Beside it is what else it can be told.
fn plugin_row(f: &Found) -> MenuItem<Do> {
  let mark = match f.kind {
    Kind::Background => Mark::Tick(f.at_work),
    Kind::App => {
      let icon = f.icon.clone().and_then(picture);
      icon.map_or(Mark::Glyph("program"), Mark::Picture)
    }
  };
  let act = match f.kind {
    Kind::Background => Do::Change(Change::Switch(f.app, !f.at_work)),
    Kind::App => Do::Open(f.app),
  };
  let hint = match f.kind {
    _ if f.stuck => "Not responding",
    Kind::App if f.at_work => "Running",
    _ => "",
  };
  let more = f.controls.iter().map(|c| {
    let row = control_row(f.app, c);
    // Nobody would hear it.
    let off = f.kind == Kind::Background && !f.at_work && c.live;
    let row = row.hint(c.hint.clone()).enabled(c.enabled && !off);
    if c.apart { row.apart() } else { row }
  });
  MenuItem {
    mark,
    ..MenuItem::new("", f.app.label(), act)
      .hint(hint)
      .more(more.collect())
  }
}

/// A tool's button at the top: an app is opened there, and anything else does
/// what it is for.
fn tool(f: &Found) -> Option<MenuItem<Do>> {
  let glyph = f.tool?;
  let button = |act| MenuItem::new(glyph, f.app.label(), act);
  if f.kind == Kind::App {
    return Some(button(Do::Open(f.app)));
  }
  let control = f.controls.first()?;
  let (on, value) = match control.what {
    What::Switch(on) => (on, Value::On(!on)),
    _ => (false, Value::Done),
  };
  Some(MenuItem {
    on: on && f.at_work,
    ..button(Do::Use(f.app, control.id, value)).enabled(control.enabled)
  })
}

fn control_row(app: App, control: &Control) -> MenuItem<Do> {
  let set = |value| Do::Change(Change::Set(app, control.id, value));
  match &control.what {
    What::Act(glyph) => MenuItem::new(glyph, control.label, set(Value::Done)),
    What::Switch(on) => MenuItem {
      mark: Mark::Tick(*on),
      ..MenuItem::new("", control.label, set(Value::On(!on)))
    },
    What::Choice(of, at) => {
      let each = of.iter().enumerate().map(|(i, name)| MenuItem {
        mark: Mark::Tick(i == *at),
        ..MenuItem::new("", *name, set(Value::At(i)))
      });
      MenuItem::leading(control.label, each.collect())
    }
  }
}

fn contents(found: &[Found], startup: bool) -> Contents<Do> {
  let mut rows = Vec::new();
  // They are ours: they go with us.
  let closes = found.iter().any(|f| f.kind == Kind::App && f.at_work);
  let plain: Vec<&Found> = found.iter().filter(|f| f.tool.is_none()).collect();
  for (i, f) in plain.iter().enumerate() {
    let row = plugin_row(f);
    // What is opened and what is switched are two groups.
    let other = i > 0 && plain[i - 1].kind != f.kind;
    rows.push(if other { row.apart() } else { row });
    if let Some(another) = f.another.filter(|_| f.at_work) {
      rows.push(MenuItem::new("newwindow", another, Do::Another(f.app)).under());
    }
  }
  if found.iter().any(|f| f.stuck) {
    rows.push(restart_row().apart());
  }
  // What is about all of them.
  rows.push(MenuItem::new("keys", "Shortcuts\u{2026}", Do::Shortcuts).apart());
  rows.push(startup_row(startup));
  rows.push(about_row());
  let quit = MenuItem::new("close", "Quit", Do::Quit).apart();
  rows.push(quit.hint(if closes { "Closes the apps" } else { "" }));
  Contents {
    strip: found.iter().filter_map(tool).collect(),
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
    // A bar that was switched on from here, or anything else on top that came
    // later, would cover the panel that just opened.
    let before = std::mem::replace(&mut self.panels, visible.len());
    if visible.len() > before
      && let Some(id) = desktop::window_id(window)
    {
      cx.spawn(async move |_, _| desktop::raise(id)).detach();
    }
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

  fn found(app: App, at_work: bool) -> Found {
    Found {
      app,
      kind: Kind::App,
      tool: None,
      another: (app == App::Explorer).then_some("New Explorer window"),
      at_work,
      stuck: false,
      icon: None,
      controls: Vec::new(),
    }
  }

  fn acts(rows: &[MenuItem<Do>]) -> Vec<Do> {
    rows
      .iter()
      .filter(|r| r.enabled)
      .filter_map(|r| r.act)
      .collect()
  }

  #[test]
  fn a_new_window_is_offered_only_beside_an_open_explorer() {
    let apps = [App::Explorer, App::Tasks];
    let both = |open| contents(&apps.map(|a| found(a, open)), false).rows;
    let (open, another) = (Do::Open, Do::Another(App::Explorer));
    let [explorer, tasks] = apps.map(open);
    let rest = [Do::Shortcuts, Do::Startup(true), Do::Quit];
    assert_eq!(
      acts(&both(false)),
      [vec![explorer, tasks], rest.into()].concat()
    );
    assert_eq!(
      acts(&both(true)),
      [vec![explorer, another, tasks], rest.into()].concat()
    );
  }

  #[test]
  fn quitting_says_when_it_closes_windows() {
    let hint = |f: Found| contents(&[f], true).rows.last().map(|r| r.hint.to_string());
    assert_eq!(hint(found(App::Tasks, false)), Some(String::new()));
    let closes = Some("Closes the apps".to_string());
    assert_eq!(hint(found(App::Tasks, true)), closes);
    let background = Found {
      kind: Kind::Background,
      ..found(App::Tasks, true)
    };
    assert_eq!(hint(background), Some(String::new()), "it has no windows");
  }

  #[test]
  fn controls_are_beside_their_plugin() {
    let set = |id, value| Do::Change(Change::Set(App::Tasks, id, value));
    let row = plugin_row(&Found {
      kind: Kind::Background,
      controls: vec![
        Control::act("now", "play", "Now").hint("Ctrl+N".into()),
        Control::act("again", "play", "Again").enabled(false),
        Control::switch("loud", "Loud", true),
        Control::choice("keep", "Keep", &["Forever", "A week"], 1),
      ],
      ..found(App::Tasks, true)
    });
    let resting = plugin_row(&Found {
      kind: Kind::Background,
      controls: vec![Control::act("now", "play", "Now")],
      ..found(App::Tasks, false)
    });
    assert!(!resting.more[0].enabled, "nobody would hear it");
    let off = Do::Change(Change::Switch(App::Tasks, false));
    assert_eq!(row.act, Some(off), "its own row turns it off");
    assert_eq!(
      acts(&row.more),
      [set("now", Value::Done), set("loud", Value::On(false))]
    );
    assert_eq!(row.more[0].hint, "Ctrl+N");
    let choice = &row.more[3].more;
    assert_eq!(
      acts(choice),
      [set("keep", Value::At(0)), set("keep", Value::At(1))]
    );
    let ticked = |r: &MenuItem<Do>| matches!(r.mark, Mark::Tick(true));
    assert_eq!(choice.iter().map(ticked).collect::<Vec<_>>(), [false, true]);
  }

  #[test]
  fn tools_are_buttons_at_the_top_and_nowhere_else() {
    let cursor = |at_work, kept| Found {
      kind: Kind::Background,
      tool: Some("kept"),
      controls: vec![Control::switch("keep", "Keep", kept).live()],
      ..found(App::Cursor, at_work)
    };
    let tasks = Found {
      tool: Some("performance"),
      ..found(App::Tasks, false)
    };
    let menu = contents(&[tasks, cursor(true, false)], false);
    let keep = |on| Do::Use(App::Cursor, "keep", Value::On(on));
    assert_eq!(acts(&menu.strip), [Do::Open(App::Tasks), keep(true)]);
    assert!(!menu.strip[1].on);
    let rest = [Do::Shortcuts, Do::Startup(true), Do::Quit];
    assert_eq!(acts(&menu.rows), rest);
    let kept = contents(&[cursor(true, true)], false);
    assert_eq!(kept.strip[0].act, Some(keep(false)));
    assert!(kept.strip[0].on);
    // It stopped by itself: its button starts it again.
    let gone = contents(&[cursor(false, false)], false);
    assert_eq!(acts(&gone.strip), [keep(true)]);
  }

  #[test]
  fn the_version_can_be_copied() {
    let about = about_row();
    assert_eq!(about.act, None);
    assert!(about.more[0].label.contains(crash::VERSION));
    assert_eq!(acts(&about.more), [Do::CopyVersion, Do::Kept]);
  }

  #[test]
  fn a_restart_is_offered_only_when_something_is_stuck() {
    let mut f = found(App::Tasks, true);
    let offered = |f: &Found| acts(&contents(std::slice::from_ref(f), false).rows);
    assert!(!offered(&f).contains(&Do::Restart));
    f.stuck = true;
    assert!(offered(&f).contains(&Do::Restart));
    assert_eq!(plugin_row(&f).hint, "Not responding");
  }
}
