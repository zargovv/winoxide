//! The window's state: which file, how much of it is there, and what the user
//! does with it. Nothing here waits for a disk or a codec.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use files_core::helper::Helpers;
use files_core::job::{Job, Word};
use gpui::{
  Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
  ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, VideoFrame, Window,
  div, px,
};
use lithe::slider::Sliders;
use lithe::{Flight, FullScreen, Host, Motion, Pointer};
use look::{FONT, Menus, Pressed, Theme};
use plugin::{At, Home};
use settings::Settings;
use viewer_core::{Facts, Kind, News, Player, Sound, Tell};

use crate::folder::Folder;
use crate::menu::Do;
use crate::readout::{Readout, What};
use crate::wheel::Wheel;
use crate::zoom::{Pair, STEP, Zoom};

static SETTINGS: Settings = Settings::new("viewer.txt");
const VOLUME: &str = "volume";
const MUTED: &str = "muted";
const REPEAT: &str = "repeat";

/// What doesn't say anything for so long never will.
const PATIENCE: Duration = Duration::from_secs(20);
/// In full screen, what is over the picture goes when the hand rests.
const RESTS: Duration = Duration::from_millis(2200);
/// A size isn't asked for while the window is still being dragged.
const SETTLES: Duration = Duration::from_millis(160);
const NOTICE: Duration = Duration::from_secs(5);
/// What an arrow key does to the time, and to the sound.
const SKIP: f64 = 5.0;
pub const LOUDER: f32 = 0.05;

/// A file as far as it is there.
pub struct Sheet {
  pub n: u32,
  /// Where it came from in the folder: before, after, or neither.
  pub side: f32,
  pub facts: Facts,
  /// What it is with the next picture: turned, for one.
  next: Option<Facts>,
  pub frame: Option<Arc<VideoFrame>>,
  /// The photo as large as it is.
  pub whole: Option<Arc<VideoFrame>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
  Nothing,
  Opening(Instant),
  Shown,
  Failed(SharedString),
}

/// A video's time.
#[derive(Clone, Copy, Default)]
pub struct Clock {
  pub at: f64,
  pub playing: bool,
}

/// Says what is measured, for checks.
static TRACE: LazyLock<bool> = LazyLock::new(|| std::env::var_os("VIEWER_TRACE").is_some());

pub struct Viewer {
  pub theme: Theme,
  pub m: Motion,
  ptr: Pointer,
  focus: FocusHandle,
  pub sliders: Sliders,
  pub home: Arc<dyn Home>,
  pub player: Player,
  pub menus: Menus<Do>,
  pub readout: Readout,
  helpers: Helpers,

  pub path: Option<PathBuf>,
  pub folder: Folder,
  pub n: u32,
  side: f32,
  pub state: State,
  /// The one that is shown last, and one that is on its way out.
  pub sheets: Vec<Sheet>,
  pub clock: Clock,
  pub sound: Sound,
  pub repeat: bool,
  /// The tracks of sound of the video shown, if it has more than one.
  pub voices: crate::menu::Voices,
  /// Where the user drags the time to.
  pub dragged: Option<f64>,

  pub zoom: Zoom,
  /// All of it was seen, the last time it was drawn.
  pub fitted: bool,
  pub quarters: u8,
  /// Dragging the picture, from where.
  pub grabbed: Option<gpui::Point<gpui::Pixels>>,
  whole_asked: bool,
  /// The room for the picture, in the screen's pixels, and what was told of it.
  pub room: Pair,
  told_room: (u32, u32),

  pub wheel: Wheel,
  pub screen: FullScreen,
  /// Where the window is on its way to full screen, in this frame.
  pub flight: Flight,
  pub moved: Instant,
  pub notice: Option<(SharedString, Instant)>,
  /// Goes once the next file is shown: then nothing reads it any more.
  doomed: Option<PathBuf>,
  titled: Option<PathBuf>,
  settling: Option<Task<()>>,
  following: Option<Task<()>>,
  keeping: Option<Task<()>>,
  _news: Task<()>,
  _subs: Vec<Subscription>,
}

impl Host for Viewer {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Viewer {
  pub fn new(
    file: Option<PathBuf>,
    home: Arc<dyn Home>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    let (player, news) = Player::new();
    let hearing = cx.spawn(async move |this, cx| {
      while let Ok(first) = news.recv().await {
        let more: Vec<News> = std::iter::from_fn(|| news.try_recv().ok()).collect();
        let heard = this.update(cx, |this, cx| {
          for news in std::iter::once(first).chain(more) {
            this.heard(news, cx);
          }
          cx.notify();
        });
        if heard.is_err() {
          return;
        }
      }
    });
    let dressed = cx.observe_window_appearance(window, |this, window, cx| {
      this.theme = Theme::of(window.appearance());
      cx.notify();
    });
    // One the user deleted goes, also if the next never came to show.
    let closed = cx.on_release(|this: &mut Self, _| {
      if let Some(path) = this.doomed.take() {
        this.player.give_up();
        let _ = this.helpers.start(Job::Recycle(vec![path]));
      }
    });
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    let mut new = Self {
      theme: Theme::of(window.appearance()),
      m,
      ptr: Pointer::default(),
      focus,
      sliders: Sliders::default(),
      home,
      player,
      menus: Menus::default(),
      readout: Readout::default(),
      helpers: Helpers::default(),
      path: None,
      folder: Folder::default(),
      n: 0,
      side: 0.0,
      state: State::Nothing,
      sheets: Vec::new(),
      clock: Clock::default(),
      sound: Sound {
        volume: 0.8,
        muted: false,
      },
      repeat: false,
      voices: crate::menu::Voices::default(),
      dragged: None,
      zoom: Zoom::default(),
      fitted: true,
      quarters: 0,
      grabbed: None,
      whole_asked: false,
      room: (1.0, 1.0),
      told_room: (0, 0),
      wheel: Wheel::default(),
      screen: FullScreen::new(lithe::platform::mica()),
      flight: Flight {
        share: 0.0,
        frame: Bounds::default(),
        flying: false,
        cover: 0.0,
      },
      moved: Instant::now(),
      notice: None,
      doomed: None,
      titled: None,
      settling: None,
      following: None,
      keeping: None,
      _news: hearing,
      _subs: vec![dressed, closed],
    };
    new.remember(file, cx);
    new
  }

  /// Opens the first file once it is known how loud it may be.
  fn remember(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
    if file.is_some() {
      self.state = State::Opening(Instant::now());
    }
    let read = cx.background_executor().spawn(async {
      let volume = SETTINGS.get(VOLUME).and_then(|v| v.parse().ok());
      (volume, SETTINGS.is_on(MUTED), SETTINGS.is_on(REPEAT))
    });
    cx.spawn(async move |this, cx| {
      let (volume, muted, repeat): (Option<f32>, _, _) = read.await;
      let _ = this.update(cx, |this, cx| {
        let volume = volume.filter(|v| v.is_finite()).unwrap_or(0.8);
        this.sound = Sound {
          volume: volume.clamp(0.0, 1.0),
          muted,
        };
        this.repeat = repeat;
        if let Some(file) = file {
          this.open(&file, 0, cx);
        }
      });
    })
    .detach();
  }

  /// Shows a file. `side` says from where in the folder it comes.
  pub fn open(&mut self, path: &Path, side: i8, cx: &mut Context<Self>) {
    // One way to write it: folders are compared.
    let path: PathBuf = path.components().collect();
    let known = path.parent() == Some(self.folder.path.as_path()) && self.path.is_some();
    if !known {
      let (folder, news) = Folder::around(&path);
      self.folder = folder;
      self.following = Some(cx.spawn(async move |this, cx| {
        while let Ok(news) = news.recv().await {
          let heard = this.update(cx, |this, cx| {
            if let Some(shown) = this.path.clone() {
              this.folder.take(news, &shown);
              this.tell_soon();
              cx.notify();
            }
          });
          if heard.is_err() {
            return;
          }
        }
      }));
    }
    self.n += 1;
    self.side = f32::from(side);
    self.state = State::Opening(Instant::now());
    self.clock = Clock::default();
    self.dragged = None;
    self.zoom = Zoom::whole(viewer_core::is_video(&path));
    self.quarters = 0;
    self.whole_asked = false;
    self.grabbed = None;
    // It is about the file before.
    self.menus.shut();
    self.player.tell(Tell::Show {
      n: self.n,
      path: path.clone(),
      room: self.told_room,
      sound: self.sound,
      repeat: self.repeat,
    });
    self.path = Some(path);
    self.tell_soon();
    let n = self.n;
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PATIENCE).await;
      let _ = this.update(cx, |this, cx| {
        if this.n == n && matches!(this.state, State::Opening(_)) {
          this.player.give_up();
          this.fail("This file takes too long to open".into(), cx);
        }
      });
    })
    .detach();
    cx.notify();
  }

  fn tell_soon(&self) {
    let Some(path) = &self.path else { return };
    // Where the user goes, and back.
    let order = if self.side < 0.0 { [-1, 1] } else { [1, -1] };
    let all = order
      .into_iter()
      .filter_map(|by| self.folder.beside(path, by));
    self.player.tell(Tell::Soon(all.cloned().collect()));
  }

  pub fn go(&mut self, by: isize, cx: &mut Context<Self>) {
    let path = self.path.as_ref();
    let next = path.and_then(|p| self.folder.beside(p, by)).cloned();
    if let Some(next) = next {
      self.open(&next, by.signum() as i8, cx);
    }
  }

  pub fn can_go(&self, by: isize) -> bool {
    let path = self.path.as_ref();
    path.is_some_and(|p| self.folder.beside(p, by).is_some())
  }

  fn fail(&mut self, why: SharedString, cx: &mut Context<Self>) {
    self.state = State::Failed(why);
    self.clock = Clock::default();
    self.recycle_doomed(cx);
    cx.notify();
  }

  fn heard(&mut self, news: News, cx: &mut Context<Self>) {
    match news {
      News::Is(n, facts) if n == self.n => {
        if let Some(sheet) = self.sheets.iter_mut().find(|s| s.n == n) {
          sheet.next = Some(facts);
        } else {
          self.sheets.push(Sheet {
            n,
            side: self.side,
            facts,
            next: None,
            frame: None,
            whole: None,
          });
        }
        self.clock.playing = facts.kind == Kind::Video;
        if self.zoom.is_fit() {
          self.zoom = Zoom::whole(self.clock.playing);
        }
        self.recycle_doomed(cx);
      }
      News::Frame(n, frame, whole) if n == self.n => {
        let Some(sheet) = self.sheets.iter_mut().find(|s| s.n == n) else {
          return;
        };
        if whole {
          sheet.whole = Some(frame);
        } else {
          // Turned, the large one is the old way around.
          if sheet.facts.kind == Kind::Photo {
            sheet.whole = None;
            self.whole_asked = false;
          }
          if let Some(next) = sheet.next.take() {
            sheet.facts = next;
          }
          if sheet.frame.is_none()
            && *TRACE
            && let State::Opening(since) = self.state
          {
            eprintln!("viewer: a picture after {} ms", since.elapsed().as_millis());
          }
          sheet.frame = Some(frame);
        }
        self.state = State::Shown;
      }
      News::Time { n, at, playing } if n == self.n => {
        self.clock = Clock { at, playing };
      }
      // Nothing was to be shown yet, or it is a photo that is there already.
      News::Failed(n, why) if n == self.n || n == 0 => {
        let photo = self.shown().is_some_and(|s| s.facts.kind == Kind::Photo);
        if !(photo && self.state == State::Shown) {
          self.fail(why.into(), cx);
        }
      }
      News::Copied => {
        let what = if self.is_video() { "Frame" } else { "Picture" };
        self.tell(format!("{what} copied").into(), cx);
      }
      News::Saved(path) => {
        let place = path.parent().filter(|p| *p != self.folder.path);
        let place = place.map_or(String::new(), |p| format!(" in {}", p.display()));
        self.tell(format!("Saved as {}{place}", file_name(&path)).into(), cx);
      }
      News::Lost(why) => self.tell(why.into(), cx),
      News::Voices(n, names) if n == self.n => {
        self.voices = crate::menu::Voices { n, names, on: 1 };
        cx.notify();
      }
      _ => {}
    }
  }

  /// The file that is there, once it is.
  pub fn shown(&self) -> Option<&Sheet> {
    let last = self.sheets.last()?;
    (last.n == self.n).then_some(last)
  }

  /// Whether it is a video, or will be once it is there.
  pub fn is_video(&self) -> bool {
    if matches!(self.state, State::Failed(_)) {
      return false;
    }
    let shown = self.shown().map(|s| s.facts.kind == Kind::Video);
    shown.unwrap_or_else(|| self.path.as_deref().is_some_and(viewer_core::is_video))
  }

  pub fn length(&self) -> f64 {
    self.shown().map_or(0.0, |s| s.facts.length)
  }

  pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
    if self.is_video() {
      let on = !self.clock.playing;
      self.clock.playing = on;
      self.player.tell(Tell::Play(on));
      cx.notify();
    }
  }

  /// `exact` once the hand lets go.
  pub fn seek(&mut self, to: f64, exact: bool, cx: &mut Context<Self>) {
    let to = to.clamp(0.0, self.length());
    self.clock.at = to;
    self.player.tell(Tell::Seek(to, exact));
    cx.notify();
  }

  pub fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
    self.sound = Sound {
      volume: volume.clamp(0.0, 1.0),
      muted: false,
    };
    self.tell_sound(cx);
  }

  pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
    self.sound.muted = !self.sound.muted;
    self.tell_sound(cx);
  }

  fn tell_sound(&mut self, cx: &mut Context<Self>) {
    self.player.tell(Tell::Sound(self.sound));
    self.keep(cx);
  }

  pub fn toggle_repeat(&mut self, cx: &mut Context<Self>) {
    self.repeat = !self.repeat;
    self.player.tell(Tell::Repeat(self.repeat));
    self.keep(cx);
  }

  /// Remembers how loud it is, once that rests.
  fn keep(&mut self, cx: &mut Context<Self>) {
    let (sound, repeat) = (self.sound, self.repeat);
    self.keeping = Some(cx.spawn(async move |_, cx| {
      cx.background_executor().timer(NOTICE / 10).await;
      let on = |on: bool| if on { "on" } else { "off" };
      let kept = cx.background_executor().spawn(async move {
        SETTINGS.put(VOLUME, &format!("{:.2}", sound.volume))?;
        SETTINGS.put(MUTED, on(sound.muted))?;
        SETTINGS.put(REPEAT, on(repeat))
      });
      if let Err(e) = kept.await {
        eprintln!("viewer: not remembered: {e}");
      }
    }));
    cx.notify();
  }

  pub fn rotate(&mut self, cx: &mut Context<Self>) {
    if self.shown().is_some_and(|s| s.facts.kind == Kind::Photo) {
      self.quarters = (self.quarters + 1) % 4;
      self.zoom = Zoom::default();
      self.player.tell(Tell::Turn(self.quarters));
      cx.notify();
    }
  }

  /// The picture's size, if it can be looked at closely.
  pub fn full(&self) -> Option<Pair> {
    let sheet = self.shown()?;
    let (wide, tall) = sheet.facts.size;
    Some((wide as f32, tall as f32))
  }

  pub fn can_zoom(&self) -> bool {
    self.state == State::Shown && self.full().is_some()
  }

  /// Closer or farther; `about` is measured from the room's middle.
  pub fn zoom_by(&mut self, factor: f32, about: Pair, cx: &mut Context<Self>) {
    if let Some(full) = self.full().filter(|_| self.can_zoom()) {
      self.zoom = self.zoom.by(factor, about, full, self.room);
      self.look_closely(cx);
    }
  }

  /// Between the whole picture and each of its pixels on one of the screen's.
  pub fn zoom_toggle(&mut self, cx: &mut Context<Self>) {
    if let Some(full) = self.full().filter(|_| self.can_zoom()) {
      self.zoom = self.zoom.toggled(full, self.room);
      self.look_closely(cx);
    }
  }

  pub fn drag_by(&mut self, by: Pair, cx: &mut Context<Self>) {
    if let Some(full) = self.full() {
      self.zoom = self.zoom.moved(by, full, self.room);
      cx.notify();
    }
  }

  /// Has it read as large as it is, once that shows.
  fn look_closely(&mut self, cx: &mut Context<Self>) {
    if self.is_video() {
      let close = !self.zoom.is_fit();
      if std::mem::replace(&mut self.whole_asked, close) != close {
        self.tell_room();
      }
    }
    let photo = self.shown().filter(|s| s.facts.kind == Kind::Photo);
    if photo.is_some() && !self.zoom.is_fit() && !self.whole_asked {
      self.whole_asked = true;
      self.player.tell(Tell::Whole);
    }
    cx.notify();
  }

  pub fn reveal(&mut self) {
    if let Some(at) = self.path.as_deref().and_then(At::file) {
      self.home.show(at);
    }
  }

  pub fn open_with(&mut self, cx: &mut Context<Self>) {
    if let Some(path) = self.path.clone() {
      self.job(Job::OpenWith(path), None, cx);
    }
  }

  /// Into the recycle bin, and on to the next.
  pub fn recycle(&mut self, cx: &mut Context<Self>) {
    let Some(path) = self.path.clone() else {
      return;
    };
    // One after the other, or the first would be forgotten.
    if self.doomed.is_some() {
      return;
    }
    self.doomed = Some(path.clone());
    let by = if self.can_go(1) { 1 } else { -1 };
    if self.can_go(by) {
      self.go(by, cx);
      self.folder.files.retain(|f| *f != path);
    } else {
      self.n += 1;
      self.path = None;
      self.state = State::Nothing;
      self.following = None;
      self.player.give_up();
      self.recycle_doomed(cx);
    }
    cx.notify();
  }

  fn recycle_doomed(&mut self, cx: &mut Context<Self>) {
    if let Some(path) = self.doomed.take() {
      let words = self.helpers.start(Job::Recycle(vec![path.clone()])).1;
      cx.spawn(async move |this, cx| {
        let mut why = None;
        while let Ok(word) = words.recv().await {
          match word {
            Word::Failed(said) => why = Some(said),
            Word::Done => why = None,
            _ => {}
          }
        }
        let _ = this.update(cx, |this, cx| this.recycled(path, why, cx));
      })
      .detach();
    }
  }

  /// Says how it went. What is still there is shown again.
  fn recycled(&mut self, path: PathBuf, why: Option<String>, cx: &mut Context<Self>) {
    let name = file_name(&path);
    let Some(why) = why else {
      self.tell(format!("{name} is in the Recycle Bin").into(), cx);
      return;
    };
    if self.path.is_none() {
      self.open(&path, 0, cx);
    } else {
      self.folder.put_back(path);
    }
    self.tell(format!("{name} is still there: {why}").into(), cx);
  }

  /// Once more, after it failed.
  pub fn again(&mut self, cx: &mut Context<Self>) {
    if let Some(path) = self.path.clone() {
      self.open(&path, 0, cx);
    }
  }

  /// `said` once it is done.
  pub fn job(&mut self, job: Job, said: Option<&'static str>, cx: &mut Context<Self>) {
    let (_, words) = self.helpers.start(job);
    cx.spawn(async move |this, cx| {
      while let Ok(word) = words.recv().await {
        let text = match word {
          Word::Failed(why) => Some(why.into()),
          Word::Done => said.map(SharedString::from),
          _ => None,
        };
        if let Some(text) = text {
          let _ = this.update(cx, |this, cx| this.tell(text, cx));
        }
      }
    })
    .detach();
  }

  pub fn tell(&mut self, text: SharedString, cx: &mut Context<Self>) {
    self.readout.note = text.clone();
    self.read_out(What::Note, cx);
    self.notice = Some((text, Instant::now() + NOTICE));
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(NOTICE).await;
      let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
    cx.notify();
  }

  /// Whether what is over the picture is seen.
  pub fn is_awake(&self, full: bool) -> bool {
    !full
      || self.moved.elapsed() < RESTS
      || self.sliders.is_held()
      || self.menus.is_open()
      || !matches!(self.state, State::Shown)
      || (self.is_video() && !self.clock.playing)
  }

  pub fn pointer_moved(&mut self, cx: &mut Context<Self>) {
    let full = self.screen.is_on();
    let slept = !self.is_awake(full);
    self.moved = Instant::now();
    if slept {
      cx.notify();
    }
    if full {
      self.settling_hand(cx);
    }
  }

  fn settling_hand(&mut self, cx: &mut Context<Self>) {
    let from = self.moved;
    cx.spawn(async move |this, cx| {
      cx.background_executor()
        .timer(RESTS + Duration::from_millis(20))
        .await;
      let _ = this.update(cx, |this, cx| {
        if this.moved == from && this.screen.is_on() && !this.is_awake(true) {
          cx.hide_cursor_until_mouse_moves();
          cx.notify();
        }
      });
    })
    .detach();
  }

  pub fn toggle_full(&mut self, cx: &mut Context<Self>) {
    self.screen.toggle();
    self.moved = Instant::now();
    self.settling_hand(cx);
    cx.notify();
  }

  fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let keys = &e.keystroke;
    let held = keys.modifiers;
    if held.alt || held.platform {
      return;
    }
    match self.menus.key(&keys.key) {
      Pressed::Ignored => {}
      Pressed::Taken => {
        cx.stop_propagation();
        return cx.notify();
      }
      Pressed::Chose(act) => {
        cx.stop_propagation();
        return look::choose(self, act, window, cx);
      }
    }
    let video = self.is_video();
    if held.control && !e.is_held {
      let act = match keys.key.as_str() {
        "c" if held.shift => Some(Do::CopyPath),
        "c" => Some(Do::Copy),
        "s" => Some(Do::Save),
        _ => None,
      };
      if let Some(act) = act {
        self.act(act, cx);
        cx.stop_propagation();
        return;
      }
    }
    match keys.key.as_str() {
      "menu" => self.ask_here(window, cx),
      "f10" if held.shift => self.ask_here(window, cx),
      "space" if video => self.act(Do::Play, cx),
      "f5" => self.again(cx),
      "space" if matches!(self.state, State::Failed(_)) => self.again(cx),
      "left" if video => self.skip(-SKIP, cx),
      "right" if video => self.skip(SKIP, cx),
      "left" | "pageup" => self.go(-1, cx),
      "right" | "pagedown" | "space" => self.go(1, cx),
      "up" if video => self.louder(LOUDER, cx),
      "down" if video => self.louder(-LOUDER, cx),
      "home" if video => {
        self.seek(0.0, true, cx);
        self.read_skip(0.0, cx);
      }
      "m" if video => {
        self.toggle_mute(cx);
        self.read_out(What::Sound, cx);
      }
      "l" if video => self.act(Do::Repeat, cx),
      "a" if video => self.next_voice(cx),
      "r" => self.rotate(cx),
      "+" | "=" => self.closer(STEP, cx),
      "-" => self.closer(1.0 / STEP, cx),
      "0" | "1" => self.act(Do::Closer, cx),
      "o" if !e.is_held => self.act(Do::OpenWith, cx),
      "e" if !e.is_held => self.act(Do::Reveal, cx),
      "f" | "f11" | "enter" if !e.is_held => self.toggle_full(cx),
      "escape" if self.screen.is_on() => self.toggle_full(cx),
      "escape" => window.remove_window(),
      "delete" if !e.is_held => self.recycle(cx),
      _ => return,
    }
    cx.stop_propagation();
  }

  /// The menu, asked for with a key.
  fn ask_here(&mut self, window: &Window, cx: &mut Context<Self>) {
    let room = window.viewport_size();
    self.ask(gpui::point(room.width / 2.0, room.height / 2.0), cx);
  }

  fn skip(&mut self, by: f64, cx: &mut Context<Self>) {
    self.seek(self.clock.at + by, true, cx);
    self.read_skip(by, cx);
  }

  fn louder(&mut self, by: f32, cx: &mut Context<Self>) {
    self.set_volume(self.sound.volume + by, cx);
    self.read_out(What::Sound, cx);
  }

  fn closer(&mut self, factor: f32, cx: &mut Context<Self>) {
    self.zoom_by(factor, (0.0, 0.0), cx);
    self.read_out(What::Zoom, cx);
  }

  /// Takes note of the room there is, and has the file read for it once the
  /// window rests.
  pub fn note_room(&mut self, room: Pair, cx: &mut Context<Self>) {
    self.room = room;
    if let Some(full) = self.full() {
      self.zoom = self.zoom.within(full, room);
    }
    let pixels = (room.0.max(1.0) as u32, room.1.max(1.0) as u32);
    if pixels == self.told_room {
      return;
    }
    let first = self.told_room == (0, 0);
    self.told_room = pixels;
    if first {
      self.tell_room();
      return;
    }
    self.settling = Some(cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SETTLES).await;
      let _ = this.update(cx, |this, _| this.tell_room());
    }));
  }

  /// How large it is worth to be read. Of a video all of it, while it is
  /// looked at closely.
  fn tell_room(&self) {
    let full = self.shown().map(|s| s.facts.size);
    let close = self.is_video() && !self.zoom.is_fit();
    let (wide, tall) = full.filter(|_| close).unwrap_or(self.told_room);
    self.player.tell(Tell::Room(wide, tall));
  }

  /// For checks on a desktop nobody sees.
  pub fn demo(&mut self, action: &str, cx: &mut Context<Self>) {
    let (name, arg) = action.split_once('=').unwrap_or((action, ""));
    let n = arg.parse::<f32>().unwrap_or(0.0);
    match name {
      "open" => self.open(Path::new(arg), 0, cx),
      "next" => self.go(1, cx),
      "previous" => self.go(-1, cx),
      "play" => self.toggle_play(cx),
      "seek" => self.seek(f64::from(n), true, cx),
      "volume" => self.set_volume(n, cx),
      "mute" => self.toggle_mute(cx),
      "zoom" => self.zoom_by(n, (0.0, 0.0), cx),
      "zoomtoggle" => self.zoom_toggle(cx),
      "pan" => self.drag_by((n, n), cx),
      "rotate" => self.rotate(cx),
      "light" => self.theme = Theme::of(gpui::WindowAppearance::Light),
      "recycle" => self.recycle(cx),
      "full" => self.toggle_full(cx),
      "menu" => self.ask(gpui::point(px(n), px(n * 0.6)), cx),
      // Notches away from the user (more than 0) zoom in, as the wheel does.
      "wheel" => self.zoom_by(1.2_f32.powf(n), (0.0, 0.0), cx),
      "voice" => self.act(Do::Voice(n as u8), cx),
      "nextvoice" => self.next_voice(cx),
      "voices" => eprintln!(
        "viewer: tracks {:?} on {:b}",
        self.voices.names, self.voices.on
      ),
      "copy" => self.act(Do::Copy, cx),
      "saveframe" => self.act(Do::Save, cx),
      "louder" => self.louder(n, cx),
      "skip" => self.skip(f64::from(n), cx),
      "closer" => self.closer(n, cx),
      "say" => eprintln!(
        "viewer: {:?} at {:.2} playing {} of {:?}",
        self.state,
        self.clock.at,
        self.clock.playing,
        self.shown().map(|s| s.facts)
      ),
      _ => eprintln!("viewer: nothing is called {name}"),
    }
  }
}

pub fn file_name(path: &Path) -> String {
  let name = path.file_name().unwrap_or(path.as_os_str());
  name.to_string_lossy().into_owned()
}

impl Render for Viewer {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    if self.titled != self.path {
      let name = self.path.as_deref().map(file_name);
      let title = name.map_or(crate::TITLE.into(), |n| format!("{n} - {}", crate::TITLE));
      window.set_window_title(&title);
      self.titled.clone_from(&self.path);
    }
    if !self.sliders.is_held()
      && let Some(to) = self.dragged.take()
    {
      self.seek(to, true, cx);
    }
    self.m.begin_frame();
    let t = self.theme;
    self.flight = self.screen.step(&mut self.m, window);
    let flight = self.flight;
    if *TRACE && flight.flying {
      eprintln!("viewer: full screen {:.3} {:?}", flight.share, flight.frame);
    }
    let (base, _) = t.over_mica();
    let back = if flight.flying {
      gpui::transparent_black()
    } else if flight.share > 0.5 {
      gpui::black()
    } else {
      base
    };
    let stage = self.stage(window, cx);
    let head = self.head(window, cx);
    let bar = self.bar(cx);
    let readouts = self.readouts();
    let ink = self.ink();
    let menus = look::menus(self, &ink, window, cx);
    let root = div()
      .id("root")
      .relative()
      .size_full()
      .bg(back)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(cx.listener(Self::key))
      .on_mouse_move(cx.listener(|this, _, _, cx| this.pointer_moved(cx)))
      .child(lithe::any_press(cx, |this, e, cx| {
        if !this.menus.contains(e.position) && this.menus.shut() {
          cx.notify();
        }
      }))
      .child(lithe::press_guard(cx))
      .children(flight.body(t.base, gpui::black()))
      .child(div().size_0().track_focus(&self.focus))
      .child(stage)
      .child(head)
      .child(bar)
      .children(readouts)
      .children(menus);
    self.m.end_frame(window);
    root
  }
}
