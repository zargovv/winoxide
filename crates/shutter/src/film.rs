//! A recording: what the frame shows, from then on, in a video file. While it
//! is made there is a line around what is recorded and a small bar beside it,
//! with how long it is, what is heard, and how to stop. Neither is in the
//! recording. In the end the bar says that it is on the clipboard and leads
//! to it, then folds away.
//!
//! The recording itself is made by a process of its own (`recorder`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
  App, AppContext as _, Bounds, Context, Entity, Pixels, Render, Task, WeakEntity, Window,
  WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
  size,
};
use recorder::{Area, Ask, Heard, Recording, Said, Wish};
use shutter_core::{Rect, roll};

use crate::app::Shutter;
use crate::bar::{self, Bar, Edge};
use crate::platform::{self, Monitor};

/// How long the bar stays once the recording is kept, and once it failed.
const STAY: [u32; 2] = [8, 20];
/// How long it takes to fold away.
const FOLD: Duration = Duration::from_millis(500);
/// How long it is said why the microphone isn't heard.
const SAID: Duration = Duration::from_secs(6);

/// Something is being recorded: what the menu offers depends on it.
static ROLLS: AtomicBool = AtomicBool::new(false);

#[must_use]
pub fn rolls() -> bool {
  ROLLS.load(Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
  /// The process gets ready.
  Begins,
  Rolls,
  Paused,
  /// The file is put together.
  Finishes,
  /// In its file, so many bytes.
  Kept(u64),
  /// Why there is none.
  Failed(String),
}

/// A window of ours beside or around what is recorded.
type Close = Box<dyn FnOnce(&mut App)>;

#[expect(
  clippy::struct_excessive_bools,
  reason = "switches of the user's, and what the bar does"
)]
pub struct Film {
  app: WeakEntity<Shutter>,
  /// None before it begins, and once it is over.
  recording: Option<Recording>,
  pub state: State,
  /// How long it is, in microseconds.
  pub long: i64,
  pub sound: bool,
  pub microphone: bool,
  /// Why the microphone isn't heard, while that is said.
  pub deaf: Option<String>,
  pub path: Option<PathBuf>,
  /// The bar is there, or folds away.
  pub open: bool,
  /// The pointer is on the bar.
  pub held: bool,
  windows: Vec<Close>,
  hears: Option<Task<()>>,
  waits: Option<Task<()>>,
  says: Option<Task<()>>,
}

impl Drop for Film {
  fn drop(&mut self) {
    ROLLS.store(false, Ordering::Relaxed);
  }
}

/// Records `frame`, which is on `monitor`.
pub fn start(app: &mut Shutter, frame: Rect, monitor: &Monitor, cx: &mut Context<Shutter>) {
  if let Some(old) = app.film.take() {
    old.update(cx, Film::leave);
  }
  let screen = area(monitor.rect);
  // What is recorded is a little off where encoders ask for it.
  let part = recorder::plan::part(screen, area(frame));
  let part = Area {
    x: part.x + screen.x,
    y: part.y + screen.y,
    ..part
  };
  let how = app.settings.film;
  let wish = Wish {
    screen,
    part,
    fps: how.fps,
    pointer: how.pointer,
    sound: how.sound,
    microphone: how.microphone,
    to: PathBuf::new(),
    // A scripted run never records what is on the screen.
    made_up: platform::card::on() || platform::dev_run(),
  };
  let me = cx.entity().downgrade();
  let film = cx.new(|_| Film {
    app: me,
    recording: None,
    state: State::Begins,
    long: 0,
    sound: how.sound,
    microphone: how.microphone,
    deaf: None,
    path: None,
    open: true,
    held: false,
    windows: Vec::new(),
    hears: None,
    waits: None,
    says: None,
  });
  ROLLS.store(true, Ordering::Relaxed);
  let dir = app.folder();
  film.update(cx, |f, cx| f.begin(dir, wish, cx));
  show(&film, rect(part), monitor, cx);
  app.film = Some(film);
}

fn area(r: Rect) -> Area {
  Area {
    x: r.x as i32,
    y: r.y as i32,
    w: r.w as i32,
    h: r.h as i32,
  }
}

fn rect(a: Area) -> Rect {
  Rect::new(a.x as f32, a.y as f32, a.w as f32, a.h as f32)
}

impl Film {
  /// It can be stopped.
  #[must_use]
  pub fn is_live(&self) -> bool {
    matches!(self.state, State::Begins | State::Rolls | State::Paused)
  }

  fn begin(&mut self, dir: PathBuf, mut wish: Wish, cx: &mut Context<Self>) {
    let at = platform::now();
    let made = cx.background_spawn(async move { roll::new_path(&dir, at, "mp4") });
    self.hears = Some(cx.spawn(async move |this, cx| {
      let path = match made.await {
        Ok(path) => path,
        Err(why) => {
          let _ = this.update(cx, |f, cx| f.ended(State::Failed(why.to_string()), cx));
          return;
        }
      };
      wish.to.clone_from(&path);
      let (recording, hearing) = Recording::start(wish);
      let begun = this.update(cx, |f, _| {
        f.path = Some(path);
        // Stopped before it began.
        if f.state == State::Finishes {
          recording.ask(Ask::Stop);
        }
        f.recording = Some(recording);
      });
      if begun.is_err() {
        return;
      }
      while let Ok(heard) = hearing.recv().await {
        if this.update(cx, |f, cx| f.heard(heard, cx)).is_err() {
          return;
        }
      }
    }));
  }

  fn heard(&mut self, heard: Heard, cx: &mut Context<Self>) {
    match heard {
      Heard::Said(Said::Began) if self.state == State::Begins => self.state = State::Rolls,
      Heard::Said(Said::Began) | Heard::Gone if self.recording.is_none() => {}
      // It was told to stop, or to wait, before it began.
      Heard::Said(Said::Began) => {}
      Heard::Said(Said::At(long)) => {
        let is_new = long / 1_000_000 != self.long / 1_000_000;
        self.long = long;
        if !is_new {
          // Nothing to see.
          return;
        }
      }
      Heard::Said(Said::Deaf(why)) => {
        self.microphone = false;
        self.say(format!("{}: {why}", crate::i18n::tr().no_microphone), cx);
      }
      Heard::Said(Said::Done { long, bytes }) => {
        self.long = long;
        self.ended(State::Kept(bytes), cx);
      }
      Heard::Said(Said::Failed(why)) => self.ended(State::Failed(why), cx),
      Heard::Gone => {
        let why = crate::i18n::tr().recorder_gone.to_string();
        self.ended(State::Failed(why), cx);
      }
    }
    cx.notify();
  }

  fn say(&mut self, what: String, cx: &mut Context<Self>) {
    self.deaf = Some(what);
    self.says = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SAID).await;
      let _ = this.update(cx, |f, cx| {
        f.deaf = None;
        cx.notify();
      });
    }));
  }

  fn ended(&mut self, state: State, cx: &mut Context<Self>) {
    ROLLS.store(false, Ordering::Relaxed);
    self.recording = None;
    let kept = matches!(state, State::Kept(_));
    if let Some(path) = self.path.clone() {
      cx.background_spawn(async move {
        if !kept {
          // Without its end it can't be played.
          let _ = std::fs::remove_file(path);
        } else if !platform::dev_run()
          && let Err(why) = platform::copy_file(&path)
        {
          eprintln!("shutter: not copied: {why}");
        }
      })
      .detach();
    }
    self.state = state;
    self.waits = Some(cx.spawn(async move |this, cx| {
      let mut left = STAY[usize::from(!kept)];
      while left > 0 {
        cx.background_executor().timer(Duration::from_secs(1)).await;
        let Ok(held) = this.read_with(cx, |f, _| f.held) else {
          return;
        };
        left = if held { left.max(3) } else { left - 1 };
      }
      let _ = this.update(cx, Self::leave);
    }));
    cx.notify();
  }

  fn ask(&self, ask: Ask) {
    if let Some(recording) = &self.recording {
      recording.ask(ask);
    }
  }

  /// Stops for a while, or goes on.
  pub fn pause(&mut self, cx: &mut Context<Self>) {
    self.state = match self.state {
      State::Rolls => State::Paused,
      State::Paused => State::Rolls,
      _ => return,
    };
    self.ask(Ask::Pause(self.state == State::Paused));
    cx.notify();
  }

  pub fn stop(&mut self, cx: &mut Context<Self>) {
    if self.is_live() {
      self.state = State::Finishes;
      self.ask(Ask::Stop);
      cx.notify();
    }
  }

  pub fn turn_sound(&mut self, cx: &mut Context<Self>) {
    self.sound = !self.sound;
    self.ask(Ask::Sound(self.sound));
    self.remember(cx);
  }

  pub fn turn_microphone(&mut self, cx: &mut Context<Self>) {
    self.microphone = !self.microphone;
    self.deaf = None;
    self.ask(Ask::Microphone(self.microphone));
    self.remember(cx);
  }

  /// The next recording begins as this one was left.
  fn remember(&mut self, cx: &mut Context<Self>) {
    let (sound, microphone) = (self.sound, self.microphone);
    let app = self.app.clone();
    // Shutter may be what asked for it.
    cx.defer(move |cx| {
      let _ = app.update(cx, |a, cx| {
        a.settings.film.sound = sound;
        a.settings.film.microphone = microphone;
        a.save_settings(cx);
      });
    });
    cx.notify();
  }

  /// Leads to the recording, and is done.
  pub fn lead(&mut self, to: fn(&Path), cx: &mut Context<Self>) {
    if let Some(path) = &self.path {
      to(path);
    }
    self.leave(cx);
  }

  /// Folds away; the windows are closed after that.
  pub fn leave(&mut self, cx: &mut Context<Self>) {
    if !self.open {
      return;
    }
    self.open = false;
    let windows = std::mem::take(&mut self.windows);
    let me = cx.entity();
    cx.spawn(async move |_, cx| {
      cx.background_executor().timer(FOLD).await;
      cx.update(|cx| {
        for close in windows {
          close(cx);
        }
        let app = me.read(cx).app.clone();
        let _ = app.update(cx, |a, _| {
          a.film.take_if(|f| *f == me);
        });
      });
    })
    .detach();
    cx.notify();
  }

  /// The line around what was recorded isn't needed any more.
  #[must_use]
  pub fn is_edged(&self) -> bool {
    self.open && self.is_live()
  }
}

/// A window that shows only what is drawn in it, not there yet.
fn options(at: Rect, monitor: &Monitor, cx: &App) -> WindowOptions {
  let s = monitor.scale;
  let place: Bounds<Pixels> = Bounds::new(
    point(px(at.x / s), px(at.y / s)),
    size(px(at.w / s), px(at.h / s)),
  );
  WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(place)),
    titlebar: None,
    focus: false,
    show: false,
    kind: WindowKind::PopUp,
    is_movable: false,
    is_resizable: false,
    is_minimizable: false,
    display_id: cx.displays().get(monitor.index).map(|d| d.id()),
    window_background: WindowBackgroundAppearance::Transparent,
    app_id: Some("Shutter".into()),
    inactive_frame_interval: None,
    ..WindowOptions::default()
  }
}

/// The bar beside what is recorded, and the line around it.
fn show(film: &Entity<Film>, part: Rect, monitor: &Monitor, cx: &mut Context<Shutter>) {
  let place = bar::place(part, monitor);
  let of = film.clone();
  let (on, below) = (monitor.clone(), place.below);
  let how = options(place.window, monitor, cx);
  let made = cx.open_window(how, move |_, cx| {
    cx.new(|cx| Bar::new(of, on, place.window, below, cx))
  });
  keep(film, made, place.window, false, cx);
  let around = bar::around(part, monitor);
  if let Some(around) = around {
    let of = film.clone();
    let within = Rect::new(part.x - around.x, part.y - around.y, part.w, part.h);
    let scale = monitor.scale;
    let how = options(around, monitor, cx);
    let made = cx.open_window(how, move |_, cx| {
      cx.new(|cx| Edge::new(of, within, scale, cx))
    });
    keep(film, made, around, true, cx);
  }
}

/// Lays the window over everything once it is there, out of the recording.
fn keep<V: Render>(
  film: &Entity<Film>,
  made: Task<gpui::Result<WindowHandle<V>>>,
  at: Rect,
  through: bool,
  cx: &mut Context<Shutter>,
) {
  let film = film.downgrade();
  cx.spawn(async move |_, cx| {
    let Ok(window) = made.await else { return };
    let close: Close = Box::new(move |cx| {
      let _ = window.update(cx, |_, w: &mut Window, _| w.remove_window());
    });
    let late = film.update(cx, |f, _| {
      if f.open {
        f.windows.push(close);
        None
      } else {
        Some(close)
      }
    });
    if let Ok(Some(close)) = late {
      cx.update(close);
      return;
    }
    let id = window.update(cx, |_, w, _| platform::window_id(w));
    if let Ok(Some(id)) = id {
      platform::keep_out(id, true);
      platform::float(id, at, through);
    }
  })
  .detach();
}
