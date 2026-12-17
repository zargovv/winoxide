//! The controller: settings, the overlay windows (one per monitor, kept
//! between sessions), sessions, and the copy/save pipeline that runs on a
//! background thread while the frame stays editable.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use gpui::{
  App, AppContext, Bounds, ClipboardItem, Context, Entity, SharedString, Subscription,
  WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px,
  size,
};
use resvg::usvg::fontdb::Database;
use shutter_core::Rect;
use shutter_core::export::{self, Art};
use shutter_core::roll;
use shutter_core::settings::{Folder, Format, Keep, Settings};

use crate::assets::FONTS;
use crate::overlay::Overlay;
use crate::panel::{self, Page, Panel};
use crate::platform::{self, Event, Hotkey, Monitor};
use crate::session::{Phase, Session, SessionEvent, Snapshot};
use crate::shot::Shot;

/// How long the leaving flight is drawn before the windows hide.
const LEAVE: Duration = Duration::from_millis(640);
/// Edits are re-copied once the hand rests this long.
const SETTLE: Duration = Duration::from_millis(280);

/// Something waiting for the overlay windows to open.
type Waiter = Box<dyn FnOnce(&mut Shutter, &mut Context<Shutter>)>;

struct OverlayWin {
  monitor: Monitor,
  handle: WindowHandle<Overlay>,
  view: Entity<Overlay>,
}

/// Fonts for the export, loaded once on a background thread.
type Fonts = Arc<OnceLock<Arc<Database>>>;

pub struct Shutter {
  pub settings: Settings,
  overlays: Vec<OverlayWin>,
  session: Option<Entity<Session>>,
  session_subs: Vec<Subscription>,
  next_id: u64,
  font_names: Vec<SharedString>,
  fonts: Fonts,
  /// The newest version written for the current session (older jobs skip).
  written: Arc<Mutex<u64>>,
  settling: bool,
  /// Windows already asked for their parts (UI Automation).
  asked: Vec<u64>,
  pub panel: Option<WindowHandle<Panel>>,
  /// The panel's window is being opened (windows open asynchronously).
  pub panel_opening: bool,
  /// While overlay windows are being opened (`ensure_overlays`): what
  /// waits for them.
  opening: Option<Vec<Waiter>>,
  reduced: bool,
  /// The latest wake-up (or monitor change); a warm-up waits for things to
  /// settle, and only the latest one runs.
  woke: u64,
}

impl Shutter {
  pub fn new(cx: &mut Context<Self>) -> Self {
    let settings = platform::load_settings();
    crate::i18n::set(crate::i18n::Lang::for_setting(settings.language));
    take_shortcuts(&settings);
    let mut names: Vec<SharedString> = cx
      .text_system()
      .all_font_names()
      .into_iter()
      .map(SharedString::from)
      .collect();
    names.sort();
    names.dedup();
    let fonts: Fonts = Arc::new(OnceLock::new());
    let warm = fonts.clone();
    cx.background_spawn(async move {
      warm.get_or_init(load_fonts);
    })
    .detach();
    let me = Shutter {
      settings,
      overlays: Vec::new(),
      session: None,
      session_subs: Vec::new(),
      next_id: 1,
      woke: 0,
      font_names: names,
      fonts,
      written: Arc::new(Mutex::new(0)),
      settling: false,
      asked: Vec::new(),
      panel: None,
      panel_opening: false,
      opening: None,
      reduced: lithe::platform::reduced_motion("SHUTTER_REDUCED_MOTION"),
    };
    me.prune(cx);
    // The windows exist before the first Print Screen.
    cx.spawn(async move |this, cx| {
      this
        .update(cx, |this, cx| {
          if this.overlays.is_empty() && !platform::card::on() {
            this.ensure_overlays(&platform::monitors(), cx, |_, _, _| {});
          }
        })
        .ok();
    })
    .detach();
    if !me.settings.welcomed && !platform::dev_run() {
      let t = crate::i18n::tr();
      platform::notify(t.ready, &crate::i18n::ready_body(&me.frame_keys()));
    }
    me
  }

  /// Something the system said.
  pub fn event(&mut self, ev: &Event, cx: &mut Context<Self>) {
    platform::trace(|| format!("event {ev:?}"));
    if !self.settings.welcomed {
      self.settings.welcomed = true;
      self.save_settings();
    }
    match *ev {
      Event::Key(ref key) => panel::feed_key(self, key, cx),
      Event::Hotkey(Hotkey::Frame) => self.frame_key(cx),
      Event::Hotkey(Hotkey::Screen) => self.instant(None, cx),
      Event::Hotkey(Hotkey::Again) => self.again(cx),
      Event::Woke => self.woke(cx),
    }
  }

  /// The PC woke up or the monitors changed. Once they have settled, make
  /// the overlays for the monitors there are now and take one capture to
  /// throw away, so the first Print Screen after a wake-up doesn't pay for
  /// new windows and a cold screen copy.
  fn woke(&mut self, cx: &mut Context<Self>) {
    self.woke += 1;
    let n = self.woke;
    platform::trace(|| format!("woke ({n})"));
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(Duration::from_secs(2)).await;
      this
        .update(cx, |a, cx| {
          if a.woke != n || a.session.is_some() {
            return;
          }
          let began = Instant::now();
          let monitors = platform::monitors();
          let warm = monitors.clone();
          a.ensure_overlays(&monitors, cx, move |_, made, cx| {
            platform::trace(|| format!("warm: overlays {:?}, made anew: {made}", began.elapsed()));
            cx.background_spawn(async move {
              let began = Instant::now();
              drop(platform::capture(&warm));
              platform::trace(|| format!("warm: capture {:?}", began.elapsed()));
            })
            .detach();
          });
        })
        .ok();
    })
    .detach();
  }

  /// Print Screen: open the overlay, or finish the open one.
  fn frame_key(&mut self, cx: &mut Context<Self>) {
    if let Some(s) = self.session.clone() {
      match s.read(cx).phase {
        Phase::Framing => s.update(cx, Session::confirm),
        Phase::Framed => s.update(cx, |_, cx| cx.emit(SessionEvent::Done)),
        // Leaving: a new Print Screen doesn't wait for the old one to go.
        Phase::Leaving => {
          self.end(cx);
          self.start(cx);
        }
      }
      return;
    }
    self.start(cx);
  }

  /// Open the overlay over a fresh capture of every screen.
  pub fn start(&mut self, cx: &mut Context<Self>) {
    platform::trace(|| format!("start (open: {})", self.session.is_some()));
    if self.session.is_some() {
      return;
    }
    panel::close(self, cx);
    let began = Instant::now();
    let Some(session) = self.capture(cx) else {
      return;
    };
    let captured = began.elapsed();
    let pointer = platform::cursor_pos();
    let monitors = session.read(cx).monitors.clone();
    self.ensure_overlays(&monitors, cx, move |a, made, cx| {
      platform::trace(|| {
        format!(
          "start: capture {captured:?}, overlays {:?}{}",
          began.elapsed().saturating_sub(captured),
          if made { " (made anew)" } else { "" }
        )
      });
      // Ended (or another began) while the windows opened.
      if a.session.as_ref() == Some(&session) {
        a.show(&session, pointer, cx);
      }
    });
    self.ask_elements(cx);
  }

  /// Show `session` in the overlays and place them.
  fn show(&mut self, session: &Entity<Session>, pointer: shutter_core::Pt, cx: &mut Context<Self>) {
    let reduced = self.reduced;
    let mut places = Vec::new();
    for o in &self.overlays {
      let s = session.clone();
      o.view.update(cx, |v, cx| v.attach(Some(s), reduced, cx));
      places.push((o.handle, o.monitor.rect, o.monitor.rect.contains(pointer)));
    }
    // Placed from a task, outside this update (see `platform::place_overlay`).
    let id = session.read(cx).id;
    cx.spawn(async move |this, cx| {
      for (handle, rect, under) in places {
        let current = this
          .read_with(cx, |a, cx| {
            a.session.as_ref().is_some_and(|s| s.read(cx).id == id)
          })
          .unwrap_or(false);
        if !current {
          return;
        }
        let Some(win) = handle
          .update(cx, |_, w, _| platform::window_id(w))
          .ok()
          .flatten()
        else {
          continue;
        };
        platform::place_overlay(win, rect);
        if under {
          handle
            .update(cx, |v, window, cx| {
              platform::focus(window);
              window.focus(&v.focus, cx);
            })
            .ok();
        }
      }
    })
    .detach();
  }

  /// Capture now and make a session of it (not shown yet).
  fn capture(&mut self, cx: &mut Context<Self>) -> Option<Entity<Session>> {
    let mut monitors = platform::monitors();
    if monitors.is_empty() {
      return None;
    }
    let card = platform::card::on();
    if card {
      monitors = vec![platform::card::monitor(monitors.iter().find(|m| m.primary))];
    }
    let (planes, cursor, scene) = if card {
      (
        platform::card::capture(&monitors),
        None,
        platform::card::scene(&monitors),
      )
    } else {
      let planes = {
        let _unseen = platform::unseen();
        platform::capture(&monitors)
      };
      (planes, platform::cursor(), platform::scene(&monitors))
    };
    let id = self.next_id;
    self.next_id += 1;
    let settings = self.settings.clone();
    let session =
      cx.new(|_| Session::new(id, monitors, Shot::new(planes), scene, cursor, settings));
    self.session = Some(session.clone());
    self.asked.clear();
    self.written = Arc::new(Mutex::new(0));
    self.session_subs = vec![
      cx.subscribe(&session, |this, s, ev: &SessionEvent, cx| {
        this.session_event(&s, ev.clone(), cx);
      }),
      cx.observe(&session, |this, _, cx| this.session_changed(cx)),
    ];
    Some(session)
  }

  /// Ctrl+Print Screen (the screen under the pointer) and Shift+Print Screen
  /// (`last`, the last frame): copied and saved without the overlay.
  fn instant(&mut self, last: Option<Rect>, cx: &mut Context<Self>) {
    if self.session.is_some() {
      return;
    }
    let Some(session) = self.capture(cx) else {
      return;
    };
    let pointer = platform::cursor_pos();
    let frame = if let Some(r) = last {
      Some(r)
    } else {
      let s = session.read(cx);
      s.monitor_at(pointer)
        .or_else(|| s.monitors.first())
        .map(|m| m.rect)
    };
    let Some(frame) = frame else {
      self.end(cx);
      return;
    };
    session.update(cx, |s, cx| s.take_now(frame, cx));
    // `Taken` exports; then the session is over at once.
    if let Some(snap) = session.read(cx).snapshot() {
      let job = self.job(snap, &session, cx);
      let done = run(job, cx);
      cx.spawn(async move |_, _| {
        if let Ok(path) = done.await {
          let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
          platform::notify(crate::i18n::tr().copied, &name);
        }
      })
      .detach();
    }
    self.settings.last_frame = Some(frame);
    self.save_settings();
    self.session = None;
    self.session_subs.clear();
  }

  fn session_event(&mut self, s: &Entity<Session>, ev: SessionEvent, cx: &mut Context<Self>) {
    platform::trace(|| format!("session event {ev:?}"));
    if self.session.as_ref() != Some(s) {
      return;
    }
    match ev {
      SessionEvent::Taken { close } => {
        if self
          .overlays
          .iter()
          .all(|o| o.view.read(cx).session.is_none())
        {
          return; // an instant capture: it exports itself
        }
        self.export_now(cx);
        if close {
          self.leave(cx);
        }
      }
      SessionEvent::Done | SessionEvent::Cancel => self.leave(cx),
      SessionEvent::SaveAs => self.save_as(cx),
      SessionEvent::SettingsChanged => {
        self.settings = s.read(cx).settings.clone();
        self.save_settings();
      }
      SessionEvent::CopyText(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
    }
  }

  /// The session changed: re-copy once the hand rests, ask for the parts
  /// of the window under the pointer.
  fn session_changed(&mut self, cx: &mut Context<Self>) {
    self.ask_elements(cx);
    let Some(s) = &self.session else { return };
    let r = s.read(cx);
    if r.phase != Phase::Framed || r.drag.is_some() || r.version == r.copied || self.settling {
      return;
    }
    self.settling = true;
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(SETTLE).await;
      this
        .update(cx, |this, cx| {
          this.settling = false;
          let Some(s) = &this.session else { return };
          let r = s.read(cx);
          if r.phase == Phase::Framed && r.drag.is_none() && r.version != r.copied {
            this.export_now(cx);
          } else if r.phase == Phase::Framed && r.version != r.copied {
            // Still dragging: look again later.
            this.session_changed(cx);
          }
        })
        .ok();
    })
    .detach();
  }

  /// Parts of the window under the pointer, found by UI Automation in the
  /// background (it can take a moment on a big window).
  fn ask_elements(&mut self, cx: &mut Context<Self>) {
    let Some(s) = self.session.clone() else {
      return;
    };
    let r = s.read(cx);
    if r.phase != Phase::Framing || platform::card::on() {
      return;
    }
    let Some(win) = r.scene.window_at(r.pointer) else {
      return;
    };
    let id = win.id;
    if self.asked.contains(&id) {
      return;
    }
    self.asked.push(id);
    // On a thread of its own: a window that hangs may hold it up, and the
    // background threads are shared with Winoxide's apps.
    let (tell, told) = async_channel::bounded(1);
    let asking = std::thread::Builder::new().name("shutter-parts".into());
    let asking = asking.spawn(move || tell.try_send(platform::find_elements(id)));
    if asking.is_err() {
      return;
    }
    cx.spawn(async move |_, cx| {
      let rects = told.recv().await.unwrap_or_default();
      s.update(cx, |s, cx| s.add_elements(id, rects, cx));
    })
    .detach();
  }

  /// Copy and save what the frame shows now.
  fn export_now(&mut self, cx: &mut Context<Self>) {
    let Some(s) = self.session.clone() else {
      return;
    };
    let Some(snap) = s.read(cx).snapshot() else {
      return;
    };
    let job = self.job(snap, &s, cx);
    let done = run(job, cx);
    cx.spawn(async move |this, cx| {
      let r = done.await;
      platform::trace(|| format!("export {r:?}"));
      if let Err(e) = r {
        this
          .update(cx, |_, _| platform::notify(crate::i18n::tr().not_kept, &e))
          .ok();
      }
    })
    .detach();
  }

  fn job(&mut self, snap: Snapshot, s: &Entity<Session>, cx: &mut Context<Self>) -> Job {
    let format = self.settings.format;
    let path = s.update(cx, |s, _| {
      s.copied = snap.version;
      if s.saved.is_none() {
        let dir = folder(&s.settings.folder);
        let _ = std::fs::create_dir_all(&dir);
        s.saved = Some(roll::new_path(&dir, platform::now(), format.ext()));
      }
      s.saved.clone()
    });
    Job {
      snap,
      format,
      path,
      fonts: self.fonts.clone(),
      written: self.written.clone(),
    }
  }

  /// Done: the final copy, the picture flies to the tray, the overlay lifts.
  fn leave(&mut self, cx: &mut Context<Self>) {
    let Some(s) = self.session.clone() else {
      return;
    };
    let (stale, frame) = {
      let r = s.read(cx);
      (r.version != r.copied || r.saved.is_none(), r.frame)
    };
    if s.read(cx).phase == Phase::Leaving {
      return;
    }
    // No frame (cancelled): nothing flies, the veil just lifts.
    if frame.is_some() && stale {
      self.export_now(cx);
    }
    platform::trace(|| "leave".into());
    s.update(cx, |s, cx| {
      s.phase = Phase::Leaving;
      s.editing = None;
      s.panel = None;
      s.drag = None;
      cx.notify();
    });
    if frame.is_some() {
      self.settings.last_frame = frame;
      self.save_settings();
    }
    // The screen is the user's again at once: the overlays stop showing the
    // frozen picture (the live screen shows through), play their closing
    // motion on top, and let every input through to what is underneath.
    let handles: Vec<_> = self.overlays.iter().map(|o| o.handle).collect();
    cx.spawn(async move |_, cx| {
      let ids: Vec<isize> = handles
        .iter()
        .filter_map(|h| {
          h.update(cx, |_, w, _| platform::window_id(w))
            .ok()
            .flatten()
        })
        .collect();
      platform::let_through(&ids);
    })
    .detach();
    let id = s.read(cx).id;
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(LEAVE).await;
      this
        .update(cx, |this, cx| {
          if this.session.as_ref().is_some_and(|s| s.read(cx).id == id) {
            this.end(cx);
          }
        })
        .ok();
    })
    .detach();
  }

  /// Over: draw nothing, hide the windows a frame later, free the images.
  fn end(&mut self, cx: &mut Context<Self>) {
    platform::trace(|| "end".into());
    let Some(s) = self.session.take() else { return };
    self.session_subs.clear();
    for o in &self.overlays {
      o.view.update(cx, |v, cx| v.attach(None, false, cx));
    }
    let next = self.next_id;
    cx.spawn(async move |this, cx| {
      cx.background_executor()
        .timer(Duration::from_millis(50))
        .await;
      this
        .update(cx, |this, cx| {
          // A new session may already be showing in these windows.
          if this.session.is_some() || this.next_id != next {
            return;
          }
          for o in &this.overlays {
            o.handle
              .update(cx, |_, window, _| platform::hide(window))
              .ok();
          }
        })
        .ok();
      let images: Vec<_> = s.read_with(cx, |s, _| {
        let mut v: Vec<_> = s.shot.planes.iter().map(|p| p.image.clone()).collect();
        v.extend(s.looks.values().map(|l| l.image.clone()));
        v.extend(s.patches.borrow().values().map(|p| p.image.clone()));
        v
      });
      cx.update(|cx| {
        for i in images {
          cx.drop_image(i, None);
        }
      });
    })
    .detach();
  }

  fn save_as(&mut self, cx: &mut Context<Self>) {
    let Some(s) = self.session.clone() else {
      return;
    };
    let Some(snap) = s.read(cx).snapshot() else {
      return;
    };
    let dir = folder(&self.settings.folder);
    let name = roll::file_name(platform::now(), self.settings.format.ext(), 0);
    let pick = cx.prompt_for_new_path(&dir, Some(&name));
    let fonts = self.fonts.clone();
    cx.spawn(async move |_, cx| {
      let Ok(Ok(Some(path))) = pick.await else {
        return;
      };
      let format = if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
      {
        Format::Jpeg
      } else {
        Format::Png
      };
      let job = Job {
        snap,
        format,
        path: Some(path),
        fonts,
        written: Arc::new(Mutex::new(0)),
      };
      let r = cx.background_spawn(async move { job.run() }).await;
      if let Err(e) = r {
        platform::notify(crate::i18n::tr().not_saved, &e);
      }
    })
    .detach();
  }

  /// One window per monitor, made once and kept (made again when the
  /// monitors change).
  /// One overlay window per monitor, made anew when the monitors changed.
  /// Windows open asynchronously: `then` runs once they are there (at once
  /// when they were), told whether they were made anew.
  fn ensure_overlays(
    &mut self,
    monitors: &[Monitor],
    cx: &mut Context<Self>,
    then: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
  ) {
    if let Some(waiting) = &mut self.opening {
      // Asked again once these are open.
      let monitors = monitors.to_vec();
      waiting.push(Box::new(move |a, cx| {
        a.ensure_overlays(&monitors, cx, then);
      }));
      return;
    }
    let same = self.overlays.len() == monitors.len()
      && self
        .overlays
        .iter()
        .zip(monitors)
        .all(|(o, m)| o.monitor.rect == m.rect && (o.monitor.scale - m.scale).abs() < 0.001);
    if same {
      then(self, false, cx);
      return;
    }
    for o in self.overlays.drain(..) {
      o.handle
        .update(cx, |_, window, _| window.remove_window())
        .ok();
    }
    let displays = cx.displays();
    let mut opening = Vec::new();
    for m in monitors {
      let bounds = Bounds::new(
        point(px(m.rect.x / m.scale), px(m.rect.y / m.scale)),
        size(px(m.rect.w / m.scale), px(m.rect.h / m.scale)),
      );
      let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: displays.get(m.index).map(|d| d.id()),
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("Shutter".into()),
        // Its motion runs at full rate while it isn't the active window
        // too (closing while the screen is the user's again).
        inactive_frame_interval: None,
        ..WindowOptions::default()
      };
      let names = self.font_names.clone();
      let monitor = m.clone();
      let made = cx.open_window(options, move |_, cx| {
        cx.new(|cx| Overlay::new(monitor, names, cx))
      });
      opening.push((m.clone(), made));
    }
    self.opening = Some(Vec::new());
    cx.spawn(async move |this, cx| {
      let mut made = Vec::new();
      for (monitor, task) in opening {
        if let Ok(handle) = task.await {
          made.push((monitor, handle));
        }
      }
      this
        .update(cx, |this, cx| {
          for (monitor, handle) in made {
            if let Ok(view) = handle.update(cx, |_, _, cx| cx.entity()) {
              this.overlays.push(OverlayWin {
                monitor,
                handle,
                view,
              });
            }
          }
          let waiting = this.opening.take().unwrap_or_default();
          then(this, true, cx);
          for f in waiting {
            f(this, cx);
          }
        })
        .ok();
    })
    .detach();
  }

  pub fn save_settings(&self) {
    let saved = platform::settings_path().map(|p| self.settings.save(&p));
    if let Some(Err(e)) = saved {
      eprintln!("shutter: settings not saved: {e}");
    }
  }

  /// The keys that frame something, as Shutter names them (`Ctrl+PrtSc`;
  /// empty: none).
  #[must_use]
  pub fn frame_keys(&self) -> String {
    keys::text(&lithe::Shortcut::parse(&self.settings.shortcuts.frame))
  }

  /// The shortcuts were chosen outside its own settings, and are kept.
  pub fn take_keys(&mut self, now: shutter_core::settings::Shortcuts) {
    self.settings.shortcuts = now;
    take_shortcuts(&self.settings);
  }

  /// Settings changed in the panel.
  pub fn settings_changed(&mut self, cx: &mut Context<Self>) {
    let lang = crate::i18n::Lang::for_setting(self.settings.language);
    crate::i18n::set(lang);
    take_shortcuts(&self.settings);
    self.save_settings();
    self.prune(cx);
  }

  /// Forget old pictures (only Shutter's own files in its folder).
  fn prune(&self, cx: &mut Context<Self>) {
    let days = match self.settings.keep {
      Keep::Forever => return,
      Keep::Days(d) => d,
    };
    let dir = folder(&self.settings.folder);
    cx.background_spawn(async move {
      let _gone = roll::prune(&dir, days, SystemTime::now());
    })
    .detach();
  }

  /// Capture in a few seconds (from the menu).
  pub fn start_in(secs: u64, cx: &mut Context<Self>) {
    cx.spawn(async move |this, cx| {
      cx.background_executor()
        .timer(Duration::from_secs(secs))
        .await;
      this.update(cx, Shutter::start).ok();
    })
    .detach();
  }

  /// The same area again (from the menu).
  pub fn again(&mut self, cx: &mut Context<Self>) {
    let last = self.settings.last_frame;
    // Nothing taken yet: the screen under the pointer.
    self.instant(last, cx);
  }

  #[must_use]
  pub fn folder(&self) -> PathBuf {
    folder(&self.settings.folder)
  }
}

fn run(job: Job, cx: &mut Context<Shutter>) -> gpui::Task<Result<PathBuf, String>> {
  cx.background_spawn(async move { job.run() })
}

impl Shutter {
  /// One step of a development script (`SHUTTER_DEMO="1:frame; 2:take"`):
  /// the same calls input makes.
  pub fn demo_step(&mut self, action: &str, cx: &mut Context<Self>) {
    let (verb, arg) = action.split_once(' ').unwrap_or((action, ""));
    let session = self.session.clone();
    let on = |cx: &mut Context<Self>, f: &dyn Fn(&mut Session, &mut Context<Session>)| {
      if let Some(s) = &session {
        s.update(cx, |s, cx| f(s, cx));
      }
    };
    match verb {
      "frame" => self.start(cx),
      // Print Screen itself: while the overlay lifts, it starts anew.
      "key" => self.frame_key(cx),
      // `instant x,y,w,h`: that part of the desktop, without the overlay.
      "instant" => {
        let n: Vec<f32> = arg
          .split(',')
          .filter_map(|v| v.trim().parse().ok())
          .collect();
        if let [x, y, w, h] = n[..] {
          self.instant(Some(Rect::new(x, y, w, h)), cx);
        }
      }
      // What a monitor reconnecting does: the overlays are made anew.
      "woke" => self.woke(cx),
      "forget-overlays" => {
        for o in &mut self.overlays {
          o.monitor.scale = 0.0;
        }
      }
      "take" => on(cx, &|s, cx| s.confirm(cx)),
      "tool" => {
        let tool = shutter_core::doc::Tool::ALL
          .iter()
          .copied()
          .find(|t| t.icon() == arg);
        on(cx, &|s, cx| s.set_tool(tool, cx));
      }
      "style" => {
        if let Some(tool) = shutter_core::doc::Tool::ALL
          .iter()
          .copied()
          .find(|t| t.icon() == arg)
        {
          on(cx, &|s, cx| s.toggle_style(tool, cx));
        }
      }
      "draw" => {
        let n: Vec<f32> = arg
          .split(',')
          .filter_map(|v| v.trim().parse().ok())
          .collect();
        if let [x0, y0, x1, y1] = n[..] {
          let mods = shutter_core::constrain::Mods::default();
          on(cx, &|s, cx| {
            let (a, b) = (
              // On the primary screen (the one the capture tools look at).
              s.monitor_at(shutter_core::Pt::new(1.0, 1.0))
                .or(s.monitors.first())
                .map_or(shutter_core::Pt::default(), |m| {
                  shutter_core::Pt::new(m.rect.x, m.rect.y)
                }),
              s.unit,
            );
            let p0 = shutter_core::Pt::new(a.x + x0, a.y + y0);
            let p1 = shutter_core::Pt::new(a.x + x1, a.y + y1);
            s.press(p0, 1, b, mods, cx);
            s.pointer_moved(p1, b, mods, cx);
            s.release(p1, cx);
          });
        }
      }
      "esc" => on(cx, &|s, cx| s.back(cx)),
      "done" => on(cx, &|_, cx| cx.emit(SessionEvent::Done)),
      // `panel settings 900,700`: opened there (physical px); without a
      // place, at the pointer.
      "panel" => {
        let (page, at) = arg.split_once(' ').unwrap_or((arg, ""));
        let at = at.split_once(',').and_then(|(x, y)| {
          Some(shutter_core::Pt::new(
            x.trim().parse().ok()?,
            y.trim().parse().ok()?,
          ))
        });
        let page = if page == "settings" {
          Page::Settings
        } else {
          Page::Pictures
        };
        panel::toggle(self, page, at.unwrap_or_else(platform::cursor_pos), cx);
      }
      // `shortcut 1`: the second shortcut field listens; `shortcut 1
      // ctrl-x`: those keys pressed into it.
      "shortcut" => {
        if let Some(h) = self.panel {
          let arg = arg.to_string();
          h.update(cx, |p, _, cx| p.demo_shortcut(&arg, cx)).ok();
        }
      }
      _ => {}
    }
  }
}

/// Where pictures go.
#[must_use]
pub fn folder(f: &Folder) -> PathBuf {
  // A scripted run leaves the user's pictures alone.
  if platform::dev_run() {
    return std::env::temp_dir().join("Shutter dev");
  }
  match f {
    Folder::Pictures => platform::pictures_dir(),
    Folder::Temporary => std::env::temp_dir().join("Shutter"),
    Folder::Custom(p) => p.clone(),
  }
}

fn load_fonts() -> Arc<Database> {
  let mut db = Database::new();
  for f in FONTS {
    db.load_font_data(f.to_vec());
  }
  db.load_system_fonts();
  db.set_sans_serif_family("Inter");
  db.set_monospace_family("Geist Mono");
  Arc::new(db)
}

/// Render, copy and write one version of a picture.
struct Job {
  snap: Snapshot,
  format: Format,
  path: Option<PathBuf>,
  fonts: Fonts,
  written: Arc<Mutex<u64>>,
}

impl Job {
  fn run(self) -> Result<PathBuf, String> {
    let fonts = self.fonts.get_or_init(load_fonts).clone();
    let snap = &self.snap;
    let look = |l| snap.look(l);
    let art = Art {
      fonts,
      measure: snap,
      cursor: &look,
    };
    let img = export::render(&*snap.shot, snap.frame, &snap.doc, &art);
    let png = export::png(&img).map_err(|e| e.to_string())?;
    let bytes = match self.format {
      Format::Png => None,
      Format::Jpeg => Some(export::jpeg(&img).map_err(|e| e.to_string())?),
    };
    let path = self.path.ok_or(crate::i18n::tr().nowhere_to_save)?;
    // Newer versions win: an older job finishing late changes nothing.
    let mut written = self
      .written
      .lock()
      .map_err(|_| crate::i18n::tr().failed_earlier)?;
    if *written > snap.version {
      return Ok(path);
    }
    // A development run leaves the clipboard alone.
    if !platform::dev_run() {
      platform::copy_image(&img, &png)?;
    }
    write(&path, bytes.as_deref().unwrap_or(&png)).map_err(|e| e.to_string())?;
    *written = snap.version;
    Ok(path)
  }
}

/// Write a file whole (a temporary file, then renamed over it).
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
  if let Some(dir) = path.parent() {
    std::fs::create_dir_all(dir)?;
  }
  let tmp = path.with_extension("part");
  std::fs::write(&tmp, bytes)?;
  std::fs::rename(&tmp, path)
}

/// Hears what the platform's threads send, for as long as it is kept.
pub fn pump(app: &Entity<Shutter>, cx: &mut App) -> gpui::Task<()> {
  let (tx, rx) = async_channel::unbounded::<Event>();
  platform::set_sink(Some(tx));
  let app = app.downgrade();
  cx.spawn(async move |cx| {
    while let Ok(ev) = rx.recv().await {
      if app.update(cx, |a, cx| a.event(&ev, cx)).is_err() {
        break;
      }
    }
  })
}

/// Take the shortcuts the settings name, from anywhere.
fn take_shortcuts(settings: &shutter_core::settings::Settings) {
  let s = &settings.shortcuts;
  let all = [
    (Hotkey::Frame, lithe::Shortcut::parse(&s.frame)),
    (Hotkey::Screen, lithe::Shortcut::parse(&s.screen)),
    (Hotkey::Again, lithe::Shortcut::parse(&s.again)),
  ];
  let tx = crate::i18n::tr();
  let names = [tx.frame_something, tx.take_screen, tx.same_area];
  let claimed = all.iter().zip(names);
  keys::claim(
    crate::ID,
    claimed.map(|((_, s), name)| (s.clone(), name.into())),
  );
  platform::set_shortcuts(&all);
}
