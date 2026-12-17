//! What is being picked, for all the screens' windows.

use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use gpui::{
  AppContext as _, Bounds, ClipboardItem, Context, SharedString, Task, WindowBackgroundAppearance,
  WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px, size,
};
use screen::Monitor;
use shutter_core::Pt;

use crate::color::Color;
use crate::format::{Choices, Format};
use crate::frozen::Frozen;
use crate::overlay::Overlay;

/// How large a pixel is drawn, step by step. At first, there is no box.
pub const LEVELS: [f32; 8] = [0.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];
const USUAL_LEVEL: usize = 3;
/// How long what was copied is said.
const SAID: Duration = Duration::from_millis(1100);
/// How long the card takes to go.
const GOES: Duration = Duration::from_millis(260);
/// After this long without a color, everything is given back.
const IDLE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
  /// The windows are hidden, or there are none.
  Gone,
  Picking,
  /// The list of formats is open, and the card stays.
  Formats,
  /// The screen is the user's again; the card says what was copied.
  Copied,
  Leaving,
}

type Making = Task<gpui::Result<WindowHandle<Overlay>>>;

struct Laid {
  monitor: Monitor,
  window: WindowHandle<Overlay>,
}

pub struct Picker {
  pub choices: Choices,
  pub phase: Phase,
  pub frozen: Option<Frozen>,
  /// The pixel pointed at.
  pub at: Pt,
  pub color: Color,
  /// What was copied, until the card is gone.
  pub said: Option<SharedString>,
  /// Which of [`LEVELS`].
  pub level: usize,
  /// Of wheels that turn in small steps: what isn't a whole one yet.
  turned: f32,
  laid: Vec<Laid>,
  /// Counts what was picked, for what comes late.
  pub count: u32,
  task: Option<Task<()>>,
  /// Writes the choices, one after the other.
  saving: Option<Task<()>>,
  idle: (Sender<()>, Receiver<()>),
}

impl Picker {
  pub fn new(choices: Choices) -> Self {
    Self {
      choices,
      phase: Phase::Gone,
      frozen: None,
      at: Pt::default(),
      color: Color::default(),
      said: None,
      level: USUAL_LEVEL,
      turned: 0.0,
      laid: Vec::new(),
      count: 0,
      task: None,
      saving: None,
      idle: async_channel::bounded(1),
    }
  }

  /// Hears when nobody has picked a color for a while.
  pub fn idle(&self) -> Receiver<()> {
    self.idle.1.clone()
  }

  fn is_open(&self) -> bool {
    matches!(self.phase, Phase::Picking | Phase::Formats)
  }

  /// The shortcut: it opens, and closes again.
  pub fn press(&mut self, cx: &mut Context<Self>) {
    if self.is_open() {
      self.leave(cx);
    } else {
      self.start(Frozen::take(), cx);
    }
  }

  pub fn start(&mut self, frozen: Frozen, cx: &mut Context<Self>) {
    self.forget(cx);
    let _ = self.idle.1.try_recv();
    self.count += 1;
    self.turned = 0.0;
    self.said = None;
    self.phase = Phase::Picking;
    self.at = frozen.pointer;
    self.color = frozen.color(self.at).unwrap_or_default();
    let monitors: Vec<_> = frozen.sheets.iter().map(|s| s.monitor.clone()).collect();
    self.frozen = Some(frozen);
    if monitors.is_empty() {
      // Nothing could be taken, as on the lock screen.
      self.end(cx);
      return;
    }
    self.task = Some(cx.spawn(async move |this, cx| {
      let making = this.update(cx, |p, cx| {
        (!p.fits(&monitors, cx)).then(|| Self::making(&monitors, cx))
      });
      if let Ok(Some(making)) = making {
        let mut laid = Vec::new();
        for (monitor, window) in making {
          if let Ok(window) = window.await {
            laid.push(Laid { monitor, window });
          }
        }
        let _ = this.update(cx, |p, _| p.laid = laid);
      }
      Self::place(&this, cx);
    }));
    cx.notify();
  }

  /// Whether the windows there are fit the screens; if not, they are closed.
  fn fits(&mut self, monitors: &[Monitor], cx: &mut Context<Self>) -> bool {
    let same = |(laid, m): (&Laid, &Monitor)| {
      laid.monitor.rect == m.rect && (laid.monitor.scale - m.scale).abs() < 0.001
    };
    if self.laid.len() == monitors.len() && self.laid.iter().zip(monitors).all(same) {
      return true;
    }
    for laid in self.laid.drain(..) {
      let _ = laid
        .window
        .update(cx, |_, window, _| window.remove_window());
    }
    false
  }

  /// A window for each screen, hidden for now.
  fn making(monitors: &[Monitor], cx: &mut Context<Self>) -> Vec<(Monitor, Making)> {
    let displays = cx.displays();
    let picker = cx.entity();
    let each = monitors.iter().map(|m| {
      let (rect, scale) = (m.rect, m.scale);
      let bounds = Bounds::new(
        point(px(rect.x / scale), px(rect.y / scale)),
        size(px(rect.w / scale), px(rect.h / scale)),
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
        // It still moves once the screen is the user's again.
        inactive_frame_interval: None,
        ..WindowOptions::default()
      };
      let (picker, monitor) = (picker.clone(), m.clone());
      let window = cx.open_window(options, move |_, cx| {
        cx.new(|cx| Overlay::new(picker, monitor, cx))
      });
      (m.clone(), window)
    });
    each.collect()
  }

  /// Lays the windows over the screens. Not within an update: they are told of
  /// their new size meanwhile.
  fn place(this: &gpui::WeakEntity<Self>, cx: &mut gpui::AsyncApp) {
    let Ok((laid, at)) = this.read_with(cx, |p, _| {
      let each = p.laid.iter().map(|l| (l.window, l.monitor.rect));
      (each.collect::<Vec<_>>(), p.at)
    }) else {
      return;
    };
    for (window, rect) in laid {
      let id = window.update(cx, |_, w, _| screen::window_id(w));
      if let Ok(Some(id)) = id {
        screen::place_overlay(id, rect);
      }
      if rect.contains(at) {
        let _ = window.update(cx, |view, window, cx| {
          screen::focus(window);
          window.focus(&view.focus, cx);
        });
      }
    }
  }

  /// The pointer is at a place, in pixels of all the screens.
  pub fn point(&mut self, at: Pt, cx: &mut Context<Self>) {
    if self.phase != Phase::Picking {
      return;
    }
    let at = Pt::new(at.x.floor(), at.y.floor());
    let Some(color) = self.frozen.as_ref().and_then(|f| f.color(at)) else {
      return;
    };
    if at != self.at {
      (self.at, self.color) = (at, color);
      cx.notify();
    }
  }

  /// By so many pixels, with the keys.
  pub fn step(&mut self, right: f32, down: f32, cx: &mut Context<Self>) {
    let to = Pt::new(self.at.x + right, self.at.y + down);
    self.point(to, cx);
    if self.at == to && crate::script().is_none() {
      screen::put_cursor(to);
    }
  }

  /// The wheel turned by so many steps; up brings it closer.
  pub fn turn(&mut self, by: f32, cx: &mut Context<Self>) {
    if self.phase != Phase::Picking {
      return;
    }
    self.turned += by;
    let whole = self.turned.trunc();
    self.turned -= whole;
    let last = LEVELS.len() as i32 - 1;
    let level = (self.level as i32 + whole as i32).clamp(0, last) as usize;
    if level != self.level {
      self.level = level;
      cx.notify();
    }
  }

  /// Opens the list of formats, or goes on picking.
  pub fn toggle_formats(&mut self, cx: &mut Context<Self>) {
    self.phase = match self.phase {
      Phase::Picking => Phase::Formats,
      Phase::Formats => Phase::Picking,
      _ => return,
    };
    if !self.choices.known {
      self.choose(|c| c.known = true, cx);
    }
    cx.notify();
  }

  /// Changes what the user wants to see and to have copied, and remembers it.
  pub fn choose(&mut self, change: impl FnOnce(&mut Choices), cx: &mut Context<Self>) {
    change(&mut self.choices);
    let choices = self.choices.clone();
    let before = self.saving.take();
    self.saving = Some(cx.background_spawn(async move {
      if let Some(before) = before {
        before.await;
      }
      if let Err(e) = choices.save() {
        eprintln!("picker: not remembered: {e}");
      }
    }));
    cx.notify();
  }

  /// Copies the color, and gives the screen back.
  pub fn copy(&mut self, format: Format, cx: &mut Context<Self>) {
    if !self.is_open() {
      return;
    }
    let text = self.choices.write(format, self.color);
    if crate::script().is_some() {
      eprintln!("picker: copied {text}");
    } else {
      cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    }
    self.said = Some(text.into());
    self.give_back(Phase::Copied, SAID, cx);
  }

  pub fn leave(&mut self, cx: &mut Context<Self>) {
    if self.is_open() {
      self.give_back(Phase::Leaving, Duration::ZERO, cx);
    }
  }

  /// The screen is the user's at once; the card goes a little later.
  fn give_back(&mut self, phase: Phase, after: Duration, cx: &mut Context<Self>) {
    self.phase = phase;
    self.melt(cx);
    let windows: Vec<_> = self.laid.iter().map(|l| l.window).collect();
    self.task = Some(cx.spawn(async move |this, cx| {
      let ids = windows.iter().filter_map(|w| {
        let id = w.update(cx, |_, window, _| screen::window_id(window));
        id.ok().flatten()
      });
      let ids: Vec<_> = ids.collect();
      screen::let_through(&ids);
      cx.background_executor().timer(after).await;
      let _ = this.update(cx, |p, cx| {
        p.phase = Phase::Leaving;
        cx.notify();
      });
      cx.background_executor().timer(GOES).await;
      let _ = this.update(cx, Self::end);
      let idle = if crate::script().is_some() {
        IDLE / 30
      } else {
        IDLE
      };
      cx.background_executor().timer(idle).await;
      let _ = this.update(cx, |p, _| p.idle.0.try_send(()));
    }));
    cx.notify();
  }

  /// Lets go of the frozen screens.
  fn melt(&mut self, cx: &mut Context<Self>) {
    if let Some(frozen) = self.frozen.take() {
      for sheet in frozen.sheets {
        cx.drop_image(sheet.image, None);
      }
    }
  }

  /// Nothing of the last one is left.
  fn forget(&mut self, cx: &mut Context<Self>) {
    self.task = None;
    self.melt(cx);
  }

  fn end(&mut self, cx: &mut Context<Self>) {
    self.phase = Phase::Gone;
    self.melt(cx);
    for laid in &self.laid {
      let _ = laid.window.update(cx, |_, window, _| screen::hide(window));
    }
    cx.notify();
  }

  /// One step of a script (`PICKER_DEMO="1:pick; 2:at=300,200; 3:copy"`): the
  /// same calls input makes.
  pub fn demo_step(&mut self, action: &str, cx: &mut Context<Self>) {
    let (verb, arg) = action.split_once('=').unwrap_or((action, ""));
    let format = Format::ALL
      .into_iter()
      .find(|f| f.label().eq_ignore_ascii_case(arg));
    match (verb, format) {
      ("pick", _) => self.press(cx),
      ("at" | "step", _) => {
        let mut to = arg.split(',').filter_map(|v| v.parse().ok());
        if let (Some(x), Some(y)) = (to.next(), to.next()) {
          if verb == "at" {
            self.point(Pt::new(x, y), cx);
          } else {
            self.step(x, y, cx);
          }
        }
      }
      ("zoom", _) => self.turn(arg.parse().unwrap_or(1.0), cx),
      ("formats", _) => self.toggle_formats(cx),
      ("show", Some(f)) => self.choose(|c| c.show(f, !c.shows(f)), cx),
      ("style", Some(f)) => self.choose(|c| c.next_style(f), cx),
      ("click", Some(f)) => self.choose(|c| c.copied = f, cx),
      ("copy", f) => self.copy(f.unwrap_or(self.choices.copied), cx),
      ("esc", _) => self.back(cx),
      _ => eprintln!("unknown step: {action}"),
    }
  }

  /// One step back: out of the list, then out of it all.
  pub fn back(&mut self, cx: &mut Context<Self>) {
    if self.phase == Phase::Formats {
      self.toggle_formats(cx);
    } else {
      self.leave(cx);
    }
  }

  /// Says how long it took until it was seen.
  pub fn drawn(&self) {
    if let Some(frozen) = &self.frozen
      && std::env::var_os("PICKER_TRACE").is_some()
    {
      let took = Instant::now().duration_since(frozen.since);
      eprintln!("picker: there after {} ms", took.as_millis());
    }
  }
}
