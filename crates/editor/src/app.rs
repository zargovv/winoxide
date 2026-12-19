//! The window's state: the project, what is known of its files, and what the
//! user does with it. Reading and writing media happens in a process of its
//! own: nothing here waits for a disk or a codec.

use std::cell::Cell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use editor_core::loudness;
use editor_core::media::{Heard, Media};
use editor_core::wire::{Said, Tell};
use editor_core::{Clip, Facts, History, Lane, Project, SECOND, Us};
use gpui::{
  Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
  Render, SharedString, Styled as _, Subscription, Task, VideoFrame, Window, div, px,
};
use lithe::{Host, Motion, Pointer};
use look::{FONT, Menus, Theme};
use plugin::Home;

use crate::export::Choice;
use crate::menu::Do;
use crate::timeline::Grab;
use crate::view::View;

/// How long something said stays.
const NOTICE: Duration = Duration::from_secs(4);
/// Thumbnails are this high, in the screen's pixels.
pub const THUMB: u32 = 96;

/// One track of a file's sound, as it was measured.
#[derive(Default)]
pub struct Voice {
  /// Small: the lowest and highest of each hundredth of a second.
  pub wave: Option<Arc<Vec<(i8, i8)>>>,
  /// Its loudness, a tenth of a second at a time, and its peaks.
  pub steps: Vec<f32>,
  pub peaks: Vec<f32>,
}

/// What is known of a file beyond its facts.
#[derive(Default)]
pub struct Known {
  /// Each of its tracks of sound, by number.
  pub voices: Vec<Voice>,
  /// Small pictures, by when they are, and the times asked for.
  pub thumbs: BTreeMap<Us, Arc<VideoFrame>>,
  pub asked: HashSet<Us>,
}

/// A file being looked into, and where it goes once it is known.
struct Coming {
  path: PathBuf,
  at: Option<Us>,
  track: Option<u32>,
}

/// An export under way, or how the last one went.
#[derive(Clone, Debug, PartialEq)]
pub enum Exporting {
  Idle,
  Busy(f32),
  Done(PathBuf),
}

pub struct Editor {
  pub theme: Theme,
  pub m: Motion,
  ptr: Pointer,
  pub focus: FocusHandle,
  pub menus: Menus<Do>,
  pub home: Arc<dyn Home>,
  media: Media,
  /// The media process was restarted: it is told the project again first.
  fresh: bool,

  pub project: Project,
  pub history: History,
  pub known: HashMap<u32, Known>,
  coming: HashMap<u32, Coming>,
  n: u32,
  pub selected: Vec<u32>,

  /// The playhead.
  pub at: Us,
  pub playing: bool,
  pub frame: Option<Arc<VideoFrame>>,
  /// The room for the picture, in the screen's pixels, and what was told.
  pub room: (u32, u32),
  told_room: (u32, u32),

  /// The time along the timeline as shown this frame, on its way to `goal`.
  pub view: View,
  pub goal: View,
  /// What a zoom held in place, pixels from the left.
  pub anchor: f32,
  /// How far down the tracks are scrolled.
  pub down: f32,
  /// The same, as shown this frame.
  pub scrolled: f32,
  pub grab: Option<Grab>,
  /// Where the timeline was drawn last, and the export button.
  pub lanes_cell: Rc<Cell<Bounds<Pixels>>>,
  pub export_cell: Rc<Cell<Bounds<Pixels>>>,
  pub snapping: bool,
  /// What the control under the hand does, said in the strip at the top.
  pub hint: Option<&'static str>,

  pub choice: Choice,
  pub exporting: Exporting,
  /// Where the project is saved.
  pub kept: crate::project::Kept,
  /// The project's name in the window's title, as last set.
  titled: String,
  /// Where its name was drawn, the way to the project's menu.
  pub name_cell: Rc<Cell<Bounds<Pixels>>>,
  pub notice: Option<(SharedString, Instant)>,
  _news: Task<()>,
  _subs: Vec<Subscription>,
}

impl Host for Editor {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Editor {
  pub fn new(
    files: Vec<PathBuf>,
    home: Arc<dyn Home>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    let (media, news) = Media::new();
    let hearing = cx.spawn(async move |this, cx| {
      while let Ok(first) = news.recv().await {
        let more: Vec<Heard> = std::iter::from_fn(|| news.try_recv().ok()).collect();
        let heard = this.update(cx, |this, cx| {
          for heard in std::iter::once(first).chain(more) {
            this.heard(heard, cx);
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
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION"));
    let mut new = Self {
      theme: Theme::of(window.appearance()),
      m,
      ptr: Pointer::default(),
      focus,
      menus: Menus::default(),
      home,
      media,
      fresh: false,
      project: Project::new(),
      history: History::default(),
      known: HashMap::new(),
      coming: HashMap::new(),
      n: 0,
      selected: Vec::new(),
      at: 0,
      playing: false,
      frame: None,
      room: (0, 0),
      told_room: (0, 0),
      view: View::default(),
      goal: View::default(),
      anchor: 0.0,
      down: 0.0,
      scrolled: 0.0,
      grab: None,
      lanes_cell: Rc::default(),
      export_cell: Rc::default(),
      snapping: true,
      hint: None,
      choice: Choice::default(),
      exporting: Exporting::Idle,
      kept: crate::project::Kept::default(),
      titled: String::new(),
      name_cell: Rc::default(),
      notice: None,
      _news: hearing,
      _subs: vec![dressed],
    };
    Self::remember(cx);
    new.add(files, None, None, cx);
    new
  }

  pub fn tell(&mut self, tell: Tell) {
    if std::mem::take(&mut self.fresh) {
      self.media.tell(Tell::Project(self.project.clone()));
    }
    self.media.tell(tell);
  }

  pub fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
    self.notice = Some((text.into(), Instant::now() + NOTICE));
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(NOTICE).await;
      let _ = this.update(cx, |_, cx| cx.notify());
    })
    .detach();
    cx.notify();
  }

  /// Files to put on the timeline: at a time and on a track, or after the
  /// rest. They are looked into first.
  pub fn add(
    &mut self,
    files: Vec<PathBuf>,
    at: Option<Us>,
    track: Option<u32>,
    cx: &mut Context<Self>,
  ) {
    let (projects, files): (Vec<PathBuf>, Vec<PathBuf>) =
      files.into_iter().partition(|f| editor_core::is_project(f));
    for file in projects {
      self.open_project(file, cx);
    }
    for (i, path) in files.into_iter().enumerate() {
      if path.is_dir() {
        continue;
      }
      self.n += 1;
      // The second and later go after the first, wherever it went.
      let at = if i == 0 { at } else { None };
      let path: PathBuf = path.components().collect();
      self.tell(Tell::Probe {
        n: self.n,
        path: path.clone(),
      });
      self.coming.insert(self.n, Coming { path, at, track });
    }
    cx.notify();
  }

  fn heard(&mut self, heard: Heard, cx: &mut Context<Self>) {
    let said = match heard {
      Heard::Said(said) => said,
      Heard::Stopped => {
        self.fresh = true;
        self.playing = false;
        if let Exporting::Busy(_) = self.exporting {
          self.exporting = Exporting::Idle;
          self.say("Exporting stopped: what writes media stopped working", cx);
        }
        return;
      }
    };
    match said {
      Said::Facts { n, facts } => self.arrived(n, facts, cx),
      Said::Failed { n, why } => {
        if let Some(c) = self.coming.remove(&n) {
          let name = file_name(&c.path);
          self.say(format!("{name} can't be added: {why}"), cx);
        }
      }
      Said::Overview {
        n,
        stream,
        wave,
        steps,
        peaks,
      } => {
        let voices = &mut self.known.entry(n).or_default().voices;
        let at = usize::from(stream);
        if voices.len() <= at {
          voices.resize_with(at + 1, Voice::default);
        }
        voices[at] = Voice {
          wave: Some(Arc::new(wave)),
          steps,
          peaks,
        };
      }
      Said::Thumb { n, at, size, nv12 } => {
        if let Some(frame) = video_frame(size, &nv12) {
          self.known.entry(n).or_default().thumbs.insert(at, frame);
        }
      }
      Said::Frame { at: _, size, nv12 } => self.frame = video_frame(size, &nv12),
      Said::Clock(at) => {
        if self.playing {
          self.at = at;
          let width = f32::from(self.lanes_cell.get().size.width);
          self.move_view(None, |v| v.follow(at, width));
        }
      }
      Said::Ended => self.playing = false,
      Said::Progress(share) => self.exporting = Exporting::Busy(share),
      Said::Exported(path) => {
        self.say(format!("Exported {}", file_name(&path)), cx);
        self.exporting = Exporting::Done(path);
      }
      Said::NotExported(why) => {
        self.exporting = Exporting::Idle;
        self.say(why, cx);
      }
    }
  }

  /// A file was looked into: it goes on the timeline.
  fn arrived(&mut self, n: u32, facts: Facts, cx: &mut Context<Self>) {
    let Some(coming) = self.coming.remove(&n) else {
      return;
    };
    let was = self.project.clone();
    let source = self.project.add_source(coming.path.clone(), facts);
    let at = coming.at.unwrap_or_else(|| self.project.length());
    let made = self.project.place(source, at, coming.track);
    if made.is_empty() {
      self.project = was;
      return;
    }
    self.history.keep(&was);
    self.look_into(source);
    self.selected = made;
    let first = was.tracks.iter().all(|t| t.clips.is_empty());
    if first {
      let width = f32::from(self.lanes_cell.get().size.width).max(400.0);
      let length = self.project.length();
      self.move_view(Some(0.0), |v| v.fit(length, width));
    }
    self.changed(cx);
  }

  /// Changes the project, so it can be undone.
  pub fn change(&mut self, how: impl FnOnce(&mut Project), cx: &mut Context<Self>) {
    let was = self.project.clone();
    how(&mut self.project);
    self.project.tidy();
    if self.project == was {
      return;
    }
    self.history.keep(&was);
    self.changed(cx);
  }

  /// The process hears of the change, and the picture is drawn again.
  pub fn changed(&mut self, cx: &mut Context<Self>) {
    self.selected.retain(|id| self.project.clip(*id).is_some());
    self.at = self.at.clamp(0, self.project.length());
    self.tell(Tell::Project(self.project.clone()));
    if !self.playing {
      self.show();
    }
    cx.notify();
  }

  pub fn undo(&mut self, back: bool, cx: &mut Context<Self>) {
    let done = if back {
      self.history.undo(&mut self.project)
    } else {
      self.history.redo(&mut self.project)
    };
    if done {
      self.changed(cx);
    }
  }

  /// Asks for the picture at the playhead.
  pub fn show(&mut self) {
    self.tell(Tell::Show {
      at: self.at,
      room: self.told_room,
    });
  }

  /// The room for the picture changed: pictures are made for it, once it
  /// stays.
  pub fn room_is(&mut self, room: (u32, u32)) {
    self.room = room;
    // Pictures are made a little larger only in steps, so a drag of the
    // window doesn't ask again and again.
    let step = |v: u32| v.div_ceil(64) * 64;
    let wanted = (step(room.0), step(room.1));
    if wanted != self.told_room && room.0 > 0 && room.1 > 0 {
      self.told_room = wanted;
      self.show();
    }
  }

  pub fn seek(&mut self, at: Us, cx: &mut Context<Self>) {
    self.at = at.clamp(0, self.project.length());
    if self.playing {
      self.tell(Tell::Play(Some(self.at)));
    } else {
      self.show();
    }
    cx.notify();
  }

  pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
    if self.playing {
      self.playing = false;
      self.tell(Tell::Play(None));
    } else if self.project.length() > 0 {
      if self.at >= self.project.length() {
        self.at = 0;
      }
      self.playing = true;
      self.tell(Tell::Play(Some(self.at)));
    }
    cx.notify();
  }

  /// The clips something is done to: those chosen, or those under the
  /// playhead.
  pub fn targets(&self) -> Vec<u32> {
    if !self.selected.is_empty() {
      return self.selected.clone();
    }
    let under = self.project.tracks.iter().flat_map(|t| &t.clips);
    under
      .filter(|c| c.start <= self.at && self.at < c.end())
      .map(|c| c.id)
      .collect()
  }

  /// Cuts at the playhead: the chosen clips there, or every clip there when
  /// none of them is chosen.
  pub fn split(&mut self, cx: &mut Context<Self>) {
    let at = self.at;
    let under = |c: &&Clip| c.start < at && at < c.end();
    let only: Vec<u32> = self
      .project
      .tracks
      .iter()
      .flat_map(|t| &t.clips)
      .filter(under)
      .map(|c| c.id)
      .filter(|id| self.selected.contains(id))
      .collect();
    self.change(|p| drop(p.split(at, &only)), cx);
  }

  pub fn remove(&mut self, ripple: bool, cx: &mut Context<Self>) {
    let ids = self.selected.clone();
    if ids.is_empty() {
      return;
    }
    self.change(|p| p.remove(&ids, ripple), cx);
    self.selected.clear();
  }

  /// Brings each chosen clip to the usual loudness, by what was measured of
  /// its file.
  pub fn normalize(&mut self, cx: &mut Context<Self>) {
    let ids = self.project.with_links(&self.targets());
    let mut gains = Vec::new();
    for id in &ids {
      let Some((_, clip)) = self.project.clip(*id) else {
        continue;
      };
      if let Some(gain) = self.loudness_gain(clip) {
        gains.push((*id, gain));
      }
    }
    if gains.is_empty() {
      self.say("There's no sound measured to set by yet", cx);
      return;
    }
    self.change(
      |p| {
        for (id, gain) in gains {
          p.change(&[id], |c| c.gain = gain);
        }
      },
      cx,
    );
    self.say("Brought to the usual loudness", cx);
  }

  /// Asks for what is shown of a file's sound, once.
  pub fn look_into(&mut self, source: u32) {
    let Some(s) = self.project.source(source).cloned() else {
      return;
    };
    if let Entry::Vacant(slot) = self.known.entry(source) {
      slot.insert(Known::default());
      let sounds = if s.facts.audio.is_some() {
        s.facts.sounds.max(1)
      } else {
        0
      };
      for stream in 0..sounds {
        self.tell(Tell::Overview {
          n: source,
          path: s.path.clone(),
          stream,
        });
      }
    }
  }

  /// How many tracks of sound have something on them and are heard.
  pub fn sound_tracks(&self) -> usize {
    let heard = |t: &&editor_core::Track| t.lane == Lane::Audio && !t.muted && !t.clips.is_empty();
    self.project.tracks.iter().filter(heard).count()
  }

  /// One track of a file's sound, if it was measured.
  pub fn voice(&self, source: u32, stream: u8) -> Option<&Voice> {
    self.known.get(&source)?.voices.get(usize::from(stream))
  }

  fn loudness_gain(&self, clip: &Clip) -> Option<f32> {
    let known = self.voice(clip.source, clip.stream)?;
    let step = SECOND / 10;
    let from = usize::try_from(clip.from / step).ok()?;
    let to = usize::try_from((clip.from + clip.len + step - 1) / step).ok()?;
    let steps = known.steps.get(from..to.min(known.steps.len()))?;
    let peak = known
      .peaks
      .get(from..to.min(known.peaks.len()))?
      .iter()
      .fold(0f32, |m, p| m.max(*p));
    let loud = loudness::integrated(steps)?;
    Some(loudness::gain_to(loudness::GOAL, loud, peak).clamp(-30.0, 30.0))
  }

  pub fn is_busy(&self) -> bool {
    matches!(self.exporting, Exporting::Busy(_))
  }

  pub fn notice(&self) -> Option<SharedString> {
    let (text, until) = self.notice.as_ref()?;
    (*until > Instant::now()).then(|| text.clone())
  }

  /// Asks for small pictures of a file at these times.
  pub fn want_thumbs(&mut self, source: u32, times: Vec<Us>) {
    let Some(path) = self.project.source(source).map(|s| s.path.clone()) else {
      return;
    };
    let known = self.known.entry(source).or_default();
    let times: Vec<Us> = times
      .into_iter()
      .filter(|t| known.asked.insert(*t))
      .collect();
    if !times.is_empty() {
      self.tell(Tell::Thumbs {
        n: source,
        path,
        times,
        height: THUMB,
      });
    }
  }
}

pub fn file_name(path: &Path) -> String {
  path.file_name().map_or_else(
    || path.display().to_string(),
    |n| n.to_string_lossy().into_owned(),
  )
}

/// A picture from the media process, for the screen.
fn video_frame(size: (u32, u32), nv12: &[u8]) -> Option<Arc<VideoFrame>> {
  let (y, u, v) = editor_core::plan::planes(nv12, size)?;
  VideoFrame::new(size.0, size.1, y, u, v).map(Arc::new)
}

impl Render for Editor {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    self.glide();
    // The project's name, for Alt+Tab and the taskbar's list.
    let name = self.project_name();
    if self.titled != name {
      window.set_window_title(&format!("{name} - {}", crate::TITLE));
      self.titled = name;
    }
    let t = self.theme;
    let (base, _) = t.over_mica();
    self.hint = None;
    let transport = self.transport(cx);
    let head = self.head(window, cx);
    let stage = self.stage(window, cx);
    let timeline = self.timeline(window, cx);
    let menus = look::menus(self, &t, window, cx);
    let grabbing = self.grab.is_some();
    let root = div()
      .id("root")
      .relative()
      .size_full()
      .flex()
      .flex_col()
      .bg(base)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(cx.listener(Self::key))
      .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
        let files = paths.paths().to_vec();
        this.add(files, None, None, cx);
      }))
      .child(lithe::any_press(cx, |this, e, cx| {
        if !this.menus.contains(e.position) && this.menus.shut() {
          cx.notify();
        }
      }))
      .child(lithe::press_guard(cx))
      .child(lithe::captured(
        cx,
        grabbing,
        |this, e, cx| this.dragged(e.position, e.modifiers.shift, cx),
        |this, _, cx| this.let_go(cx),
      ))
      .child(div().size_0().track_focus(&self.focus))
      .child(head)
      .child(stage)
      .child(transport)
      .child(timeline)
      .children(menus);
    self.m.end_frame(window);
    root
  }
}

impl Editor {
  /// What a demo script can do, as the hand and the keys would.
  pub fn demo(&mut self, action: &str, cx: &mut Context<Self>) {
    let (name, arg) = action.split_once('=').unwrap_or((action, ""));
    let n = arg.parse::<f64>().unwrap_or(0.0);
    let secs = crate::view::us(n);
    match name {
      "add" => self.add(vec![PathBuf::from(arg)], None, None, cx),
      "play" => self.toggle_play(cx),
      "seek" => self.seek(secs, cx),
      "split" => self.split(cx),
      "pick" => {
        let all: Vec<u32> = self
          .project
          .tracks
          .iter()
          .flat_map(|t| &t.clips)
          .map(|c| c.id)
          .collect();
        self.selected = all.get(n as usize).copied().into_iter().collect();
        cx.notify();
      }
      "delete" => self.remove(false, cx),
      "ripple" => self.remove(true, cx),
      "undo" => self.undo(true, cx),
      "redo" => self.undo(false, cx),
      "zoom" => self.zoom_by(n as f32, cx),
      "fit" => {
        let width = f32::from(self.lanes_cell.get().size.width).max(100.0);
        let length = self.project.length();
        self.move_view(Some(0.0), |v| v.fit(length, width));
        cx.notify();
      }
      "normalize" => self.normalize(cx),
      "gain" => {
        let ids = self.targets();
        self.change(|p| p.change(&ids, |c| c.gain = n as f32), cx);
      }
      "fade" => {
        let ids = self.targets();
        self.change(
          |p| {
            p.change(&ids, |c| {
              c.fade_in = secs.min(c.len / 2);
              c.fade_out = secs.min(c.len / 2);
            });
          },
          cx,
        );
      }
      "move" => {
        let ids = self.targets();
        self.change(|p| crate::timeline::move_clips(p, &ids, secs, 0), cx);
      }
      "up" => {
        let ids = self.targets();
        self.change(|p| crate::timeline::move_clips(p, &ids, 0, n as isize), cx);
      }
      "export" => {
        let to = PathBuf::from(arg);
        let named =
          |f: &editor_core::wire::Format| to.extension().is_some_and(|e| e == f.extension());
        let format = if named(&self.choice.format) {
          self.choice.format
        } else {
          editor_core::wire::Format::ALL
            .into_iter()
            .find(named)
            .unwrap_or_default()
        };
        let choice = crate::export::Choice {
          format,
          ..self.choice
        };
        self.write(to, choice, cx);
      }
      "clipmenu" => self.clip_menu(gpui::point(px(300.0), px(500.0)), cx),
      "exportmenu" => self.export_menu(cx),
      "hevc" => self.choice.format = editor_core::wire::Format::Hevc,
      "limit" => self.choice.most = n as u64,
      "height" => self.choice.height = n as u32,
      "loudness" => self.choice.normalize = true,
      "light" => self.theme = Theme::of(gpui::WindowAppearance::Light),
      "say" => eprintln!(
        "editor: at {} playing {} length {} clips {:?} exporting {:?} said {:?}",
        self.at,
        self.playing,
        self.project.length(),
        self
          .project
          .tracks
          .iter()
          .map(|t| t
            .clips
            .iter()
            .map(|c| (c.id, c.start, c.len, c.gain))
            .collect::<Vec<_>>())
          .collect::<Vec<_>>(),
        self.exporting,
        self.notice.as_ref().map(|(n, _)| n)
      ),
      _ => self.demo_more(name, arg, n, cx),
    }
  }

  /// Steps of a demo for projects, tracks of sound, and the view.
  fn demo_more(&mut self, name: &str, arg: &str, n: f64, cx: &mut Context<Self>) {
    match name {
      "apart" => self.choice.apart = true,
      "save" => self.save_to_demo(PathBuf::from(arg), cx),
      "open" => self.open_project(PathBuf::from(arg), cx),
      "projectmenu" => self.project_menu(cx),
      "ask" => self.pick(cx),
      "asksave" => self.save(true, cx),
      "mute" => {
        let at = n as usize;
        self.change(
          |p| {
            if let Some(t) = p.tracks.get_mut(at) {
              t.muted = !t.muted;
            }
          },
          cx,
        );
      }
      "altwheel" => {
        let x = 300.0;
        self.move_view(Some(x), |v| v.zoom(1.002f32.powf(n as f32), x));
        cx.notify();
      }
      "scroll" => {
        self.down += n as f32;
        cx.notify();
      }
      _ => eprintln!("editor: nothing is called {name}"),
    }
  }
}
