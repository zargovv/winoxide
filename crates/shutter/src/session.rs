//! One capture: the frozen screen, what can be taken, the frame, the
//! annotations and every interaction on them, in capture space. The overlay
//! windows (one per monitor) turn input into calls here and draw from it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Add, Sub};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext, Context, EventEmitter, RenderImage};
use image::RgbaImage;
use shutter_core::constrain::{Guide, Mods, Snapper, drag_box, drag_grip, drag_line};
use shutter_core::doc::{
  Color, CursorLook, Doc, Handle, History, Item, Measure, Shape, Style, Tool, handles, step_radius,
};
use shutter_core::edges::{Rays, TOLERANCE, rays};
use shutter_core::effects::{Effect, patch};
use shutter_core::export::LINE;
use shutter_core::pixels::{Pixels, hex, pixel_of};
use shutter_core::settings::{After, Settings};
use shutter_core::targets::{Scene, Target};
use shutter_core::{Grip, Pt, Rect};

use crate::platform::{CursorShot, Monitor};
use crate::shot::{Shot, render_image};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
  /// Pointing: the brackets follow what is under the pointer.
  Framing,
  /// A frame is taken; drawing and adjusting.
  Framed,
  /// Done: the picture flies to the tray and the overlay lifts.
  Leaving,
}

/// Reading the text in the frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reading {
  #[default]
  No,
  Busy,
  /// Where its lines are, and how many words there are. All of it is in the
  /// clipboard.
  Copied(Vec<Rect>, usize),
  /// Why there is none.
  None(String),
}

/// What something is framed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
  Picture,
  /// To be recorded: no picture is taken of it.
  Film,
}

/// What the session asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
  /// A frame was taken (copy and save it); close afterwards if asked.
  Taken { close: bool },
  /// Finished with a frame: copy the final picture, save it, leave.
  Done,
  /// The same, but the picture is wanted, whatever was copied since.
  Copy,
  /// Copy the text in the frame.
  Read,
  /// Record what the frame shows from now on.
  Record,
  /// Finished without a frame.
  Cancel,
  /// Save the picture somewhere chosen.
  SaveAs,
  /// The user changed a tool's style or a preset (persist settings).
  SettingsChanged,
  /// Copy this text (a colour).
  CopyText(String),
}

/// A press that hasn't moved far enough to be a drag yet.
#[derive(Clone, Copy, Debug)]
struct Press {
  at: Pt,
}

#[derive(Clone, Debug)]
pub enum Drag {
  /// Drawing a new frame from `anchor`.
  NewFrame { anchor: Pt },
  /// Moving or resizing the frame.
  Frame { grip: Grip, start: Rect, from: Pt },
  /// Drawing a new item with a tool (created once the pointer moves).
  Draw {
    tool: Tool,
    anchor: Pt,
    id: Option<u64>,
  },
  /// Moving the selected items.
  Items { from: Pt, start: Vec<(u64, Shape)> },
  /// Reshaping an item by one of its handles.
  Handle {
    id: u64,
    handle: Handle,
    start: Item,
    from: Pt,
  },
  /// Pulling a step's tail out as it is placed.
  Tail { id: u64 },
}

/// A cursor look ready to draw and export.
#[derive(Clone)]
pub struct Look {
  pub image: Arc<RenderImage>,
  pub rgba: Arc<RgbaImage>,
  pub hot: Pt,
}

/// Measured sizes of text (the text system lives in the windows).
#[derive(Default, Clone)]
pub struct Sizes(HashMap<(String, u32, String), (f32, f32)>);

impl Sizes {
  fn key(text: &str, style: &Style) -> (String, u32, String) {
    (
      text.to_string(),
      style.font_size.to_bits(),
      style.font_family.clone(),
    )
  }

  pub fn get(&self, text: &str, style: &Style) -> Option<(f32, f32)> {
    self.0.get(&Self::key(text, style)).copied()
  }

  pub fn put(&mut self, text: &str, style: &Style, size: (f32, f32)) {
    self.0.insert(Self::key(text, style), size);
  }
}

/// What an effect patch shows: its box, amount, corner radius and effect.
pub type PatchKey = (Rect, u32, u32, Effect);

/// A blur, pixelate or erase patch, cached by what it shows.
pub struct Patch {
  pub key: PatchKey,
  pub image: Arc<RenderImage>,
}

/// What to draw for an effect item now. Patches are computed off the UI
/// thread; until the current one is ready, the last one (stretched to the
/// box) stands in, and a smart erase shows the colour around it.
#[derive(Clone)]
pub struct PatchView {
  pub image: Option<Arc<RenderImage>>,
  /// The image is the current shape's.
  pub fresh: bool,
  /// A smart erase's stand-in: the colour around its box (straight RGBA).
  pub tint: Option<[u8; 4]>,
}

/// A patch to compute: the item, what it shows, and how.
struct Wanted {
  id: u64,
  key: PatchKey,
  rect: Rect,
  effect: Effect,
  amount: f32,
  radius: f32,
}

pub struct Session {
  pub id: u64,
  pub monitors: Vec<Monitor>,
  pub shot: Arc<Shot>,
  pub scene: Scene,
  pub looks: HashMap<CursorLook, Look>,
  /// Where the cursor was when captured (its hot spot).
  pub cursor_at: Option<Pt>,
  pub settings: Settings,
  pub purpose: Purpose,
  pub phase: Phase,
  pub pointer: Pt,
  /// Capture px per logical px of the window under the pointer (for reach).
  pub unit: f32,
  pub chain: Vec<Target>,
  pub depth: usize,
  pub frame: Option<Rect>,
  pub doc: Doc,
  pub history: History,
  pub tool: Option<Tool>,
  pub selected: Vec<u64>,
  pub drag: Option<Drag>,
  press: Option<Press>,
  before: Option<Doc>,
  last: Pt,
  pub mods: Mods,
  pub guides: Vec<Guide>,
  /// The text item being typed into.
  pub editing: Option<u64>,
  /// The tool whose style panel is open.
  pub panel: Option<Tool>,
  /// The next click picks an ink from the screen.
  pub picking: bool,
  /// Times a frame was taken (each one plays the iris).
  pub taken: u32,
  /// Bumped on every change of the picture; the app copies when it settles.
  pub version: u64,
  pub copied: u64,
  pub rays: Option<Rays>,
  pub sizes: RefCell<Sizes>,
  pub patches: RefCell<HashMap<u64, Patch>>,
  /// Patches being computed (one per item at a time: the latest shape wins).
  jobs: RefCell<HashMap<u64, PatchKey>>,
  /// Patches asked for while drawing, started by `run_patches`.
  wanted: RefCell<Vec<Wanted>>,
  pub reading: Reading,
  /// The clipboard has the text of the picture as it is now.
  pub texted: bool,
  /// It is on its way to the clipboard and the disk, or there.
  pub kept: bool,
  /// The picture as it was when the text being typed into was opened, until
  /// that changes.
  untyped: Option<Doc>,
  /// The items whose style changed last, and when: a slider dragged is one
  /// step to undo.
  styled: Option<(Vec<u64>, Instant)>,
}

impl EventEmitter<SessionEvent> for Session {}

/// Reach of grips and hits, in logical px.
const REACH: f32 = 7.0;
/// A press becomes a drag past this many logical px.
const SLOP: f32 = 3.0;
/// Snapping reach in logical px.
const SNAP: f32 = 6.0;
/// Changes of a style this close together are one.
const STYLING: Duration = Duration::from_millis(700);

impl Session {
  #[must_use]
  pub fn new(
    id: u64,
    monitors: Vec<Monitor>,
    shot: Shot,
    scene: Scene,
    cursor: Option<CursorShot>,
    settings: Settings,
  ) -> Self {
    let pointer = crate::platform::cursor_pos();
    let unit = monitors
      .iter()
      .find(|m| m.rect.contains(pointer))
      .map_or(1.0, |m| m.scale);
    let scale = unit;
    let mut looks = builtin_looks(scale);
    let cursor_at = cursor.as_ref().map(|c| c.at);
    if let Some(c) = cursor {
      looks.insert(
        CursorLook::Own,
        Look {
          image: render_image(&c.image),
          rgba: Arc::new(c.image),
          hot: c.hot,
        },
      );
    } else if let Some(arrow) = looks.get(&CursorLook::Arrow).cloned() {
      looks.insert(CursorLook::Own, arrow);
    }
    let mut s = Session {
      id,
      monitors,
      shot: Arc::new(shot),
      scene,
      looks,
      cursor_at,
      settings,
      purpose: Purpose::Picture,
      phase: Phase::Framing,
      pointer,
      unit,
      chain: Vec::new(),
      depth: 0,
      frame: None,
      doc: Doc::default(),
      history: History::default(),
      tool: None,
      selected: Vec::new(),
      drag: None,
      press: None,
      before: None,
      last: pointer,
      mods: Mods::default(),
      guides: Vec::new(),
      editing: None,
      panel: None,
      picking: false,
      taken: 0,
      version: 0,
      copied: 0,
      rays: None,
      sizes: RefCell::new(Sizes::default()),
      patches: RefCell::new(HashMap::new()),
      jobs: RefCell::new(HashMap::new()),
      wanted: RefCell::new(Vec::new()),
      reading: Reading::No,
      texted: false,
      kept: false,
      untyped: None,
      styled: None,
    };
    s.retarget();
    s
  }

  /// What the brackets hold now (while framing).
  #[must_use]
  pub fn target(&self) -> Option<&Target> {
    self
      .chain
      .get(self.depth.min(self.chain.len().saturating_sub(1)))
  }

  /// The frame being drawn or held: what a capture would take.
  #[must_use]
  pub fn shown_frame(&self) -> Option<Rect> {
    self.frame.or_else(|| {
      (self.phase == Phase::Framing && self.press.is_none())
        .then(|| self.target().map(|t| t.rect))
        .flatten()
    })
  }

  #[must_use]
  pub fn monitor_at(&self, p: Pt) -> Option<&Monitor> {
    self.monitors.iter().find(|m| m.rect.contains(p))
  }

  /// The monitor that hosts a frame's dock: the one under the middle of its
  /// lower edge, else the one holding most of it (a frame may span screens).
  #[must_use]
  pub fn home_monitor(&self, frame: &Rect) -> Option<&Monitor> {
    let foot = Pt::new(frame.center().x, frame.bottom() - 1.0);
    self.monitor_at(foot).or_else(|| {
      self.monitors.iter().max_by(|a, b| {
        let area = |m: &Monitor| m.rect.intersect(frame).map_or(0.0, |r| r.area());
        area(a).total_cmp(&area(b))
      })
    })
  }

  /// The monitor that shows a frame's size: one overlay of all, the one
  /// under the corner the readout hangs from.
  #[must_use]
  pub fn readout_monitor(&self, frame: &Rect) -> Option<usize> {
    readout_monitor(&self.monitors, frame).or_else(|| self.home_monitor(frame).map(|m| m.index))
  }

  fn retarget(&mut self) {
    let keep = self.target().map(|t| t.rect);
    self.chain = self.scene.chain(self.pointer);
    self.depth = keep
      .and_then(|k| self.chain.iter().position(|t| t.rect.near(&k, 1.0)))
      .unwrap_or(0);
  }

  /// UI Automation found more parts of a window.
  pub fn add_elements(&mut self, window: u64, rects: Vec<Rect>, cx: &mut Context<Self>) {
    self.scene.add_elements(window, rects);
    self.retarget();
    cx.notify();
  }

  fn changed(&mut self) {
    self.version += 1;
    self.reading = Reading::No;
    self.texted = false;
  }

  /// The picture goes to the clipboard once more, over the text from it.
  pub fn copy_again(&mut self) {
    if self.texted {
      self.changed();
    }
  }

  fn reach(&self) -> f32 {
    REACH * self.unit
  }

  // -------------------------------------------------------------------------
  // Pointer

  /// The pointer moved (no drag in progress, or one in progress: both).
  pub fn pointer_moved(&mut self, p: Pt, unit: f32, mods: Mods, cx: &mut Context<Self>) {
    self.unit = unit;
    self.mods = mods;
    let moved = self.pointer != p;
    self.pointer = p;
    if self.press.is_some() || self.drag.is_some() {
      self.drag_to(p);
    } else if self.phase == Phase::Framing || (self.phase == Phase::Framed && self.tool.is_none()) {
      self.retarget();
    }
    self.rays = (self.tool == Some(Tool::Measure) && self.drag.is_none())
      .then(|| rays(self.shot.as_ref(), p, TOLERANCE))
      .flatten();
    self.last = p;
    if moved {
      cx.notify();
    }
  }

  /// Modifiers changed (they act live, mid-drag too).
  pub fn modifiers(&mut self, mods: Mods, cx: &mut Context<Self>) {
    if self.mods != mods {
      self.mods = mods;
      if self.drag.is_some() {
        let p = self.pointer;
        self.drag_to(p);
      }
      cx.notify();
    }
  }

  /// A left press at `p` (`clicks` = 2 for a double-click).
  #[expect(
    clippy::too_many_lines,
    reason = "one view or one dispatch, built in order"
  )]
  pub fn press(&mut self, p: Pt, clicks: usize, unit: f32, mods: Mods, cx: &mut Context<Self>) {
    self.unit = unit;
    self.mods = mods;
    self.pointer = p;
    self.last = p;
    if self.phase == Phase::Leaving {
      return;
    }
    if self.picking {
      if let Some(px) = self.shot.pixel(pixel_of(p).0, pixel_of(p).1) {
        let ink = Color([px[2], px[1], px[0], 255]);
        let tool = self.panel.or(self.tool).unwrap_or(Tool::Rect);
        let mut st = self.settings.style(tool);
        st.ink = ink;
        self.set_style(tool, st, cx);
      }
      self.picking = false;
      cx.notify();
      return;
    }
    self.panel = None;
    if self.phase == Phase::Framing {
      self.press = Some(Press { at: p });
      cx.notify();
      return;
    }
    let inside = self.frame.is_some_and(|f| f.contains(p));
    if clicks >= 2 {
      if let Some(id) = self.doc.hit(p, self.reach(), self)
        && matches!(self.doc.get(id).map(|i| &i.shape), Some(Shape::Text { .. }))
      {
        self.edit(Some(id), cx);
        return;
      }
      if inside && self.tool.is_none() {
        cx.emit(SessionEvent::Done);
        return;
      }
    }
    if let Some(edit) = self.editing {
      let on_it = self
        .doc
        .get(edit)
        .is_some_and(|i| i.bounds(self).inset(-self.reach()).contains(p));
      if !on_it {
        self.edit(None, cx);
      }
    }
    self.before = Some(self.doc.clone());
    if let Some((id, handle)) = self.handle_at(p)
      && let Some(start) = self.doc.get(id).cloned()
    {
      if !self.selected.contains(&id) {
        self.selected = vec![id];
      }
      self.drag = Some(Drag::Handle {
        id,
        handle,
        start,
        from: p,
      });
      cx.notify();
      return;
    }
    match self.tool {
      Some(Tool::Text) => {
        let hit = self.doc.hit(p, self.reach(), self).filter(|id| {
          matches!(
            self.doc.get(*id).map(|i| &i.shape),
            Some(Shape::Text { .. })
          )
        });
        if let Some(id) = hit {
          self.selected = vec![id];
          self.edit(Some(id), cx);
          self.drag = Some(Drag::Items {
            from: p,
            start: vec![(
              id,
              self
                .doc
                .get(id)
                .map(|i| i.shape.clone())
                .unwrap_or(Shape::Text {
                  at: p,
                  text: String::new(),
                }),
            )],
          });
        } else {
          let st = self.settings.style(Tool::Text);
          let top = Pt::new(p.x, p.y - st.font_size * LINE / 2.0);
          let id = self.doc.add(
            Shape::Text {
              at: top,
              text: String::new(),
            },
            st,
          );
          self.selected = vec![id];
          self.edit(Some(id), cx);
        }
      }
      Some(Tool::Step) => {
        let id = self.doc.add(
          Shape::Step { at: p, tail: None },
          self.settings.style(Tool::Step),
        );
        self.selected = vec![id];
        self.drag = Some(Drag::Tail { id });
        self.changed();
      }
      Some(Tool::Cursor) => {
        let st = self.settings.style(Tool::Cursor);
        let id = self.doc.add(Shape::Cursor { at: p, scale: 1.0 }, st);
        self.selected = vec![id];
        self.drag = Some(Drag::Items {
          from: p,
          start: vec![(id, Shape::Cursor { at: p, scale: 1.0 })],
        });
        self.changed();
      }
      Some(tool) => {
        self.drag = Some(Drag::Draw {
          tool,
          anchor: p,
          id: None,
        });
      }
      None => {
        if let Some(id) = self.doc.hit(p, self.reach(), self) {
          if mods.shift {
            if let Some(i) = self.selected.iter().position(|s| *s == id) {
              self.selected.remove(i);
            } else {
              self.selected.push(id);
            }
          } else if !self.selected.contains(&id) {
            self.selected = vec![id];
          }
          if mods.alt {
            // Alt-drag duplicates: the copies move, the originals stay.
            let items: Vec<Item> = self
              .selected
              .iter()
              .filter_map(|id| self.doc.get(*id).cloned())
              .collect();
            let copies: Vec<u64> = items
              .into_iter()
              .map(|it| self.doc.add(it.shape, it.style))
              .collect();
            self.selected = copies;
          }
          let start = self
            .selected
            .iter()
            .filter_map(|id| self.doc.get(*id).map(|i| (*id, i.shape.clone())))
            .collect();
          self.drag = Some(Drag::Items { from: p, start });
        } else if let Some(grip) = self.frame.and_then(|f| Grip::at(&f, p, self.reach())) {
          self.selected.clear();
          self.drag = Some(Drag::Frame {
            grip,
            start: self.frame.unwrap_or_default(),
            from: p,
          });
        } else {
          self.selected.clear();
          if !inside {
            self.press = Some(Press { at: p });
          }
        }
      }
    }
    cx.notify();
  }

  /// Ctrl snaps (or, with "always snap" on, frees).
  fn snapping(&self) -> bool {
    self.settings.snap_always != self.mods.ctrl
  }

  /// Guides for an item or frame being moved: the frame, the screens and
  /// windows, other items (not `except`).
  fn snapper(&self, except: &[u64], with_scene: bool) -> Snapper {
    let mut s = Snapper::default();
    if let Some(f) = self.frame {
      s.add_rect(&f);
    }
    if with_scene {
      for r in self.scene.edges() {
        s.add_rect(&r);
      }
      if let Some(t) = self.chain.first() {
        s.add_rect(&t.rect);
      }
    }
    for it in &self.doc.items {
      if !except.contains(&it.id) {
        s.add_rect(&it.bounds(self));
      }
    }
    s
  }

  fn snap_point(&mut self, p: Pt, except: &[u64], scene: bool) -> Pt {
    if !self.snapping() {
      self.guides.clear();
      return p;
    }
    let (q, g) = self.snapper(except, scene).snap_point(p, SNAP * self.unit);
    self.guides = g;
    q
  }

  #[expect(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "geometry reads best as x, y, w, h; one view or one dispatch, built in order"
  )]
  fn drag_to(&mut self, p: Pt) {
    let mods = self.mods;
    let step = p.sub(self.last);
    if let Some(press) = self.press {
      if press.at.dist(p) > SLOP * self.unit {
        self.press = None;
        self.selected.clear();
        self.drag = Some(Drag::NewFrame { anchor: press.at });
      } else {
        return;
      }
    }
    let Some(mut drag) = self.drag.take() else {
      return;
    };
    match &mut drag {
      Drag::NewFrame { anchor } => {
        if mods.space {
          *anchor = anchor.add(step);
        }
        let q = self.snap_point(p, &[], true);
        let r = drag_box(*anchor, q, mods).round();
        self.frame = (!r.is_empty()).then_some(r);
      }
      Drag::Frame { grip, start, from } => {
        let d = p.sub(*from);
        let mut r = drag_grip(start, *grip, d.x, d.y, mods);
        if self.snapping() {
          let mut s = Snapper::default();
          for e in self.scene.edges() {
            s.add_rect(&e);
          }
          if let Some(t) = self.chain.first() {
            s.add_rect(&t.rect);
          }
          if *grip == Grip::Inside {
            let (dx, dy, g) = s.snap_rect(&r, SNAP * self.unit);
            r = r.translate(dx, dy);
            self.guides = g;
          } else {
            let corner = shutter_core::doc::grip_point(&r, *grip);
            let (q, g) = s.snap_point(corner, SNAP * self.unit);
            r = drag_grip(
              start,
              *grip,
              d.x + q.x - corner.x,
              d.y + q.y - corner.y,
              mods,
            );
            self.guides = g;
          }
        } else {
          self.guides.clear();
        }
        let room = self.shot.bounds();
        let r = r.round();
        self.frame = Some(if *grip == Grip::Inside {
          r.held_in(&room)
        } else {
          r.intersect(&room).unwrap_or(r)
        });
      }
      Drag::Draw { tool, anchor, id } => {
        if mods.space {
          *anchor = anchor.add(step);
          if let Some(id) = id
            && let Some(it) = self.doc.get_mut(*id)
            && matches!(it.shape, Shape::Pen(_) | Shape::Marker(_))
          {
            it.shape = it.shape.translate(step.x, step.y);
          }
        }
        let except: Vec<u64> = id.iter().copied().collect();
        let q = if matches!(tool, Tool::Pen | Tool::Marker) {
          p
        } else {
          self.snap_point(p, &except, false)
        };
        let shape = match tool {
          Tool::Line => {
            let (a, b) = drag_line(*anchor, q, mods);
            Shape::Line(a, b)
          }
          Tool::Arrow => {
            let (a, b) = drag_line(*anchor, q, mods);
            Shape::Arrow(a, b)
          }
          Tool::Pen | Tool::Marker => {
            let mut pts = id.and_then(|i| self.doc.get(i)).map_or_else(
              || vec![*anchor],
              |it| match &it.shape {
                Shape::Pen(v) | Shape::Marker(v) => v.clone(),
                _ => vec![*anchor],
              },
            );
            if mods.shift && pts.len() >= 2 {
              // A straight segment from the last committed point.
              pts.pop();
            }
            if pts
              .last()
              .is_none_or(|l| l.dist(q) >= 1.5 * self.unit.max(0.5))
            {
              pts.push(q);
            }
            if *tool == Tool::Pen {
              Shape::Pen(pts)
            } else {
              Shape::Marker(pts)
            }
          }
          Tool::Rect => Shape::Rect(drag_box(*anchor, q, mods)),
          Tool::Ellipse => Shape::Ellipse(drag_box(*anchor, q, mods)),
          Tool::Blur => Shape::Blur(drag_box(*anchor, q, mods).round()),
          Tool::Pixelate => Shape::Pixelate(drag_box(*anchor, q, mods).round()),
          Tool::Erase => Shape::Erase(drag_box(*anchor, q, mods).round()),
          Tool::Cover => Shape::Cover(drag_box(*anchor, q, mods).round()),
          Tool::Measure => Shape::Measure(drag_box(*anchor, q, mods).round()),
          Tool::Text | Tool::Step | Tool::Cursor => return,
        };
        match id {
          Some(i) => {
            if let Some(it) = self.doc.get_mut(*i) {
              it.shape = shape;
            }
          }
          None if anchor.dist(p) > SLOP * self.unit => {
            let mut style = self.settings.style(*tool);
            if *tool == Tool::Cover
              && let Some(c) = self.background_at(*anchor)
            {
              // A cover takes the colour where the drag began.
              style.ink = c;
            }
            let new = self.doc.add(shape, style);
            *id = Some(new);
            self.selected = vec![new];
          }
          None => {}
        }
        self.changed();
      }
      Drag::Items { from, start } => {
        let d = p.sub(*from);
        let ids: Vec<u64> = start.iter().map(|(i, _)| *i).collect();
        let union = start
          .iter()
          .filter_map(|(id, s)| {
            self.doc.get(*id).map(|it| {
              Item {
                shape: s.translate(d.x, d.y),
                ..it.clone()
              }
              .bounds(self)
            })
          })
          .reduce(|a, b| a.union(&b));
        let (mut dx, mut dy) = (d.x, d.y);
        if let Some(u) = union
          && self.snapping()
        {
          let (sx, sy, g) = self.snapper(&ids, false).snap_rect(&u, SNAP * self.unit);
          dx += sx;
          dy += sy;
          self.guides = g;
        }
        for (id, s) in start.iter() {
          if let Some(it) = self.doc.get_mut(*id) {
            it.shape = s.translate(dx, dy);
          }
        }
        self.changed();
      }
      Drag::Handle {
        id,
        handle,
        start,
        from,
      } => {
        let d = p.sub(*from);
        let shape = reshape(start, *handle, d, p, mods, self);
        let shape = match shape {
          Shape::Line(a, b) | Shape::Arrow(a, b) if self.snapping() => {
            let moving = if *handle == Handle::Start { a } else { b };
            let q = self.snap_point(moving, &[*id], false);
            let (a, b) = if *handle == Handle::Start {
              (q, b)
            } else {
              (a, q)
            };
            if matches!(start.shape, Shape::Arrow(..)) {
              Shape::Arrow(a, b)
            } else {
              Shape::Line(a, b)
            }
          }
          s => s,
        };
        if let Some(it) = self.doc.get_mut(*id) {
          it.shape = shape;
        }
        self.changed();
      }
      Drag::Tail { id } => {
        if let Some(it) = self.doc.get_mut(*id)
          && let Shape::Step { at, tail } = &mut it.shape
        {
          let r = step_radius(&it.style);
          *tail = (at.dist(p) > r * 1.3).then_some(p);
        }
        self.changed();
      }
    }
    self.drag = Some(drag);
  }

  /// The left button went up.
  /// Whether the button is down on the picture (a press or a drag).
  pub fn held(&self) -> bool {
    self.drag.is_some() || self.press.is_some()
  }

  pub fn release(&mut self, p: Pt, cx: &mut Context<Self>) {
    self.pointer = p;
    self.guides.clear();
    if self.press.take().is_some() {
      // A click without a drag: take what the brackets hold.
      if let Some(t) = self
        .scene
        .chain(p)
        .get(if self.phase == Phase::Framing {
          self.depth
        } else {
          0
        })
        .cloned()
      {
        self.frame = Some(t.rect.round());
        self.took(cx);
      }
      cx.notify();
      return;
    }
    let Some(drag) = self.drag.take() else { return };
    match drag {
      Drag::NewFrame { .. } => {
        if self.frame.is_some_and(|f| !f.is_empty()) {
          self.took(cx);
        }
      }
      Drag::Frame { .. } => self.changed(),
      _ => {}
    }
    if let Some(before) = self.before.take()
      && before != self.doc
    {
      self.history.record(before);
      self.changed();
    }
    cx.notify();
  }

  fn took(&mut self, cx: &mut Context<Self>) {
    self.phase = Phase::Framed;
    self.taken += 1;
    self.changed();
    self.settings.last_frame = self.frame;
    if self.purpose == Purpose::Film {
      cx.emit(SessionEvent::Record);
      return;
    }
    if self.settings.cursor_in_shots
      && let Some(at) = self.cursor_at
      && self.frame.is_some_and(|f| f.contains(at))
      && !self
        .doc
        .items
        .iter()
        .any(|i| matches!(i.shape, Shape::Cursor { .. }))
    {
      self.doc.add(
        Shape::Cursor { at, scale: 1.0 },
        Style {
          look: CursorLook::Own,
          ..self.settings.style(Tool::Cursor)
        },
      );
    }
    cx.emit(SessionEvent::Taken {
      close: self.settings.after == After::Close,
    });
  }

  /// The handle of a selected item under `p`.
  /// The handle under `p`: one of a selected item's handles, or the edge of
  /// a box (a selected one's in any tool; with no tool, also the box under
  /// the pointer's), which resizes it like the grip on that side.
  pub fn handle_at(&self, p: Pt) -> Option<(u64, Handle)> {
    let reach = self.reach() * 1.3;
    let point = self.selected.iter().rev().find_map(|id| {
      let it = self.doc.get(*id)?;
      handles(it, self)
        .into_iter()
        .find(|(_, at)| at.dist(p) <= reach)
        .map(|(h, _)| (*id, h))
    });
    if point.is_some() {
      return point;
    }
    let edge = |id: u64| {
      let it = self.doc.get(id)?;
      // An ellipse's box is not what it looks like: its handles only.
      if matches!(it.shape, Shape::Ellipse(_)) {
        return None;
      }
      let r = it.shape.boxed()?;
      Grip::at(&r, p, self.reach())
        .filter(|g| *g != Grip::Inside)
        .map(|g| (id, Handle::Box(g)))
    };
    self
      .selected
      .iter()
      .rev()
      .find_map(|id| edge(*id))
      .or_else(|| {
        self
          .tool
          .is_none()
          .then(|| self.doc.hit(p, self.reach(), self))
          .flatten()
          .and_then(edge)
      })
  }

  /// The wheel turned (lines; positive = toward the user / down).
  pub fn wheel(&mut self, lines: f32, cx: &mut Context<Self>) {
    if self.phase == Phase::Framing {
      // Down = into a smaller part; up = out to the parent.
      if lines < 0.0 {
        self.depth = (self.depth + 1).min(self.chain.len().saturating_sub(1));
      } else if lines > 0.0 {
        self.depth = self.depth.saturating_sub(1);
      }
      cx.notify();
    }
  }

  // -------------------------------------------------------------------------
  // Commands (keys, dock)

  pub fn set_tool(&mut self, tool: Option<Tool>, cx: &mut Context<Self>) {
    if self.phase == Phase::Framing {
      return;
    }
    if self.tool == tool && tool.is_some() {
      // Picking the tool again opens its panel.
      self.panel = if self.panel == tool { None } else { tool };
    } else {
      self.tool = tool;
      self.panel = None;
    }
    self.picking = false;
    if tool.is_some() {
      self.selected.retain(|id| {
        self
          .doc
          .get(*id)
          .is_some_and(|i| Some(i.shape.tool()) == tool)
      });
    }
    if tool != Some(Tool::Text) {
      self.edit(None, cx);
    }
    self.rays = None;
    cx.notify();
  }

  /// A tool's style panel, from a right-click on its button: picks the tool
  /// and opens its panel at once (closes it if it was open).
  pub fn toggle_style(&mut self, tool: Tool, cx: &mut Context<Self>) {
    if self.phase == Phase::Framing {
      return;
    }
    if self.tool != Some(tool) {
      self.set_tool(Some(tool), cx);
    }
    self.panel = if self.panel == Some(tool) {
      None
    } else {
      Some(tool)
    };
    cx.notify();
  }

  /// Escape: one step back each time.
  pub fn back(&mut self, cx: &mut Context<Self>) {
    if self.picking {
      self.picking = false;
    } else if self.drag.is_some() {
      if let Some(before) = self.before.take() {
        self.doc = before;
      }
      self.drag = None;
    } else if self.editing.is_some() {
      self.edit(None, cx);
    } else if self.panel.is_some() {
      self.panel = None;
    } else if !self.selected.is_empty() {
      self.selected.clear();
    } else if self.tool.is_some() {
      self.tool = None;
    } else if self.phase == Phase::Framed {
      cx.emit(SessionEvent::Done);
    } else {
      cx.emit(SessionEvent::Cancel);
    }
    cx.notify();
  }

  /// Enter: done (or take what the brackets hold).
  pub fn confirm(&mut self, cx: &mut Context<Self>) {
    match self.phase {
      Phase::Framing => {
        if let Some(t) = self.target().cloned() {
          self.frame = Some(t.rect.round());
          self.took(cx);
        }
      }
      Phase::Framed if self.editing.is_none() => cx.emit(SessionEvent::Done),
      _ => {}
    }
    cx.notify();
  }

  /// Records what is framed, or what the brackets hold.
  pub fn record(&mut self, cx: &mut Context<Self>) {
    match self.phase {
      Phase::Framing => {
        self.purpose = Purpose::Film;
        self.confirm(cx);
      }
      Phase::Framed => cx.emit(SessionEvent::Record),
      Phase::Leaving => {}
    }
  }

  /// Start or stop typing into a text item (an empty one goes away).
  pub fn edit(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
    if self.editing == id {
      return;
    }
    if let Some(old) = self.editing.take()
      && matches!(self.doc.get(old).map(|i| &i.shape), Some(Shape::Text { text, .. }) if text.trim().is_empty())
    {
      self.doc.remove(&[old]);
      self.selected.retain(|s| *s != old);
    }
    self.editing = id;
    // A new one's first word belongs to its making.
    let written = |i: &Item| matches!(&i.shape, Shape::Text { text, .. } if !text.is_empty());
    let opened = id.and_then(|id| self.doc.get(id)).is_some_and(written);
    self.untyped = opened.then(|| self.doc.clone());
    self.changed();
    cx.notify();
  }

  pub fn set_text(&mut self, id: u64, text: &str, cx: &mut Context<Self>) {
    if let Some(it) = self.doc.get_mut(id)
      && let Shape::Text { text: t, .. } = &mut it.shape
      && t != text
    {
      text.clone_into(t);
      if let Some(before) = self.untyped.take() {
        self.history.record(before);
        self.styled = None;
      }
      self.changed();
      cx.notify();
    }
  }

  fn edit_doc(&mut self, f: impl FnOnce(&mut Doc, &[u64]), cx: &mut Context<Self>) {
    let before = self.doc.clone();
    let sel = self.selected.clone();
    f(&mut self.doc, &sel);
    if before != self.doc {
      self.history.record(before);
      self.styled = None;
      self.changed();
    }
    cx.notify();
  }

  pub fn delete(&mut self, cx: &mut Context<Self>) {
    if self.editing.is_some() {
      return;
    }
    self.edit_doc(
      |d, sel| {
        d.remove(sel);
      },
      cx,
    );
    self.selected.clear();
  }

  pub fn undo(&mut self, cx: &mut Context<Self>) {
    self.edit(None, cx);
    self.styled = None;
    if self.history.undo(&mut self.doc) {
      self.selected.retain(|id| self.doc.get(*id).is_some());
      self.changed();
    }
    cx.notify();
  }

  pub fn redo(&mut self, cx: &mut Context<Self>) {
    self.edit(None, cx);
    self.styled = None;
    if self.history.redo(&mut self.doc) {
      self.selected.retain(|id| self.doc.get(*id).is_some());
      self.changed();
    }
    cx.notify();
  }

  pub fn select_all(&mut self, cx: &mut Context<Self>) {
    self.selected = self.doc.items.iter().map(|i| i.id).collect();
    cx.notify();
  }

  pub fn duplicate(&mut self, cx: &mut Context<Self>) {
    let off = 12.0 * self.unit;
    let mut new = Vec::new();
    self.edit_doc(
      |d, sel| {
        for id in sel {
          if let Some(it) = d.get(*id).cloned() {
            new.push(d.add(it.shape.translate(off, off), it.style));
          }
        }
      },
      cx,
    );
    self.selected = new;
  }

  /// Arrow keys: nudge the selection, else the frame (Alt: resize the frame).
  pub fn nudge(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
    if self.editing.is_some() {
      return;
    }
    if self.selected.is_empty() {
      if let Some(f) = self.frame {
        self.frame = Some(if self.mods.alt {
          Rect::new(f.x, f.y, (f.w + dx).max(1.0), (f.h + dy).max(1.0))
        } else {
          f.translate(dx, dy).held_in(&self.shot.bounds())
        });
        self.changed();
        cx.notify();
      }
      return;
    }
    self.edit_doc(
      |d, sel| {
        for id in sel {
          if let Some(it) = d.get_mut(*id) {
            it.shape = it.shape.translate(dx, dy);
          }
        }
      },
      cx,
    );
  }

  /// `[` / `]`: thinner or thicker strokes, smaller or larger text.
  pub fn resize_style(&mut self, up: bool, cx: &mut Context<Self>) {
    let Some(tool) = self.tool.or_else(|| {
      self
        .selected
        .first()
        .and_then(|id| self.doc.get(*id))
        .map(|i| i.shape.tool())
    }) else {
      return;
    };
    let mut st = self.settings.style(tool);
    let k = if up { 1.15 } else { 1.0 / 1.15 };
    let c = tool.controls();
    if c.font {
      st.font_size = (st.font_size * k).clamp(8.0, 240.0).round();
    } else if c.amount {
      st.amount = (st.amount * k).clamp(2.0, 60.0).round();
    } else {
      st.width = (st.width * k).clamp(1.0, 60.0);
      st.width = if st.width < 10.0 {
        (st.width * 2.0).round() / 2.0
      } else {
        st.width.round()
      };
    }
    self.set_style(tool, st, cx);
  }

  /// A digit picks an ink for the current tool (and the selection).
  pub fn pick_ink(&mut self, i: usize, cx: &mut Context<Self>) {
    let Some(ink) = Color::INKS.get(i).copied() else {
      return;
    };
    let tool = self
      .tool
      .or_else(|| {
        self
          .selected
          .first()
          .and_then(|id| self.doc.get(*id))
          .map(|i| i.shape.tool())
      })
      .unwrap_or(Tool::Rect);
    let mut st = self.settings.style(tool);
    st.ink = ink;
    self.set_style(tool, st, cx);
  }

  /// Change a tool's style; selected items of that tool follow.
  pub fn set_style(&mut self, tool: Tool, style: Style, cx: &mut Context<Self>) {
    let targets: Vec<u64> = self
      .selected
      .iter()
      .copied()
      .chain(self.editing)
      .filter(|id| self.doc.get(*id).is_some_and(|i| i.shape.tool() == tool))
      .collect();
    if !targets.is_empty() {
      let (before, styled) = (self.doc.clone(), targets.clone());
      for id in targets {
        if let Some(it) = self.doc.get_mut(id) {
          it.style = style.clone();
        }
      }
      let going = self.styled.take();
      if !going.is_some_and(|(of, at)| of == styled && at.elapsed() < STYLING) {
        self.history.record(before);
      }
      self.styled = Some((styled, Instant::now()));
      self.changed();
    }
    self.settings.set_style(tool, style);
    cx.emit(SessionEvent::SettingsChanged);
    cx.notify();
  }

  pub fn save_preset(&mut self, tool: Tool, cx: &mut Context<Self>) {
    let st = self.settings.style(tool);
    self.settings.save_preset(tool, st);
    cx.emit(SessionEvent::SettingsChanged);
    cx.notify();
  }

  pub fn remove_preset(&mut self, tool: Tool, i: usize, cx: &mut Context<Self>) {
    self.settings.remove_preset(tool, i);
    cx.emit(SessionEvent::SettingsChanged);
    cx.notify();
  }

  /// The colour of the background at `p`: the median of the 5×5 pixels
  /// around it (a stray anti-aliased pixel doesn't decide it).
  fn background_at(&self, p: Pt) -> Option<Color> {
    let (x, y) = pixel_of(p);
    let mut px: Vec<[u8; 4]> = (-2..=2)
      .flat_map(|dy| (-2..=2).map(move |dx| (x + dx, y + dy)))
      .filter_map(|(x, y)| self.shot.pixel(x, y))
      .collect();
    if px.is_empty() {
      return None;
    }
    // Sort by brightness; the middle one is a real pixel (not a mix).
    px.sort_by_key(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]));
    let m = px.get(px.len() / 2)?;
    Some(Color([m[2], m[1], m[0], 255]))
  }

  /// `K`: copy the colour under the pointer.
  pub fn copy_color(&mut self, cx: &mut Context<Self>) {
    let (x, y) = pixel_of(self.pointer);
    if let Some(px) = self.shot.pixel(x, y) {
      cx.emit(SessionEvent::CopyText(hex(px)));
    }
  }

  /// What to draw for an effect item (blur, pixelate, erase). Never
  /// computes a patch here: a missing or outdated one is asked for, and
  /// `run_patches` computes it in the background. A smart erase is only
  /// computed once its shape is let go (it reads the whole box's
  /// surroundings and costs tens of milliseconds); until then it shows the
  /// colour around it.
  pub fn patch_for(&self, item: &Item) -> Option<PatchView> {
    let (effect, r) = match &item.shape {
      Shape::Blur(r) => (Effect::Blur, *r),
      Shape::Pixelate(r) => (Effect::Pixelate, *r),
      Shape::Erase(r) => (Effect::Erase, *r),
      _ => return None,
    };
    if r.is_empty() {
      return None;
    }
    let key = (
      r.round_out(),
      item.style.amount.to_bits(),
      item.style.radius.to_bits(),
      effect,
    );
    let cached = self
      .patches
      .borrow()
      .get(&item.id)
      .map(|p| (p.key == key, p.image.clone()));
    let fresh = cached.as_ref().is_some_and(|c| c.0);
    let erase = effect == Effect::Erase;
    // A smart erase waits until its shape is let go.
    let waits = erase && self.held_item(item.id);
    if !fresh && !waits {
      self.wanted.borrow_mut().push(Wanted {
        id: item.id,
        key,
        rect: r,
        effect,
        amount: item.style.amount,
        radius: item.style.radius,
      });
    }
    Some(PatchView {
      image: cached.map(|c| c.1),
      fresh,
      tint: erase
        .then(|| shutter_core::effects::surround(self.shot.as_ref(), r))
        .flatten(),
    })
  }

  /// Whether an item's shape is being drawn, reshaped or moved right now.
  fn held_item(&self, id: u64) -> bool {
    match &self.drag {
      Some(Drag::Draw { id: Some(d), .. } | Drag::Handle { id: d, .. }) => *d == id,
      Some(Drag::Items { start, .. }) => start.iter().any(|(d, _)| *d == id),
      _ => false,
    }
  }

  /// Start the patches asked for since the last call, in the background
  /// (one per item at a time; when it lands, the next shape is asked for).
  pub fn run_patches(&mut self, cx: &mut Context<Self>) {
    let wanted = std::mem::take(&mut *self.wanted.borrow_mut());
    for w in wanted {
      if self.jobs.borrow().contains_key(&w.id) {
        continue;
      }
      self.jobs.borrow_mut().insert(w.id, w.key);
      let shot = self.shot.clone();
      let task = cx.background_spawn(async move {
        render_image(&patch(shot.as_ref(), w.rect, w.effect, w.amount, w.radius))
      });
      let (id, key) = (w.id, w.key);
      cx.spawn(async move |this, cx| {
        let image = task.await;
        this
          .update(cx, |s, cx| {
            s.jobs.borrow_mut().remove(&id);
            s.patches.borrow_mut().insert(id, Patch { key, image });
            cx.notify();
          })
          .ok();
      })
      .detach();
    }
  }
}

impl Measure for Session {
  fn text(&self, text: &str, style: &Style) -> (f32, f32) {
    self.sizes.borrow().get(text, style).unwrap_or_else(|| {
      let lines = text.split('\n').count().max(1) as f32;
      let longest = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0) as f32;
      (
        longest * style.font_size * 0.56,
        lines * style.font_size * LINE,
      )
    })
  }

  fn cursor(&self, look: CursorLook) -> ((f32, f32), Pt) {
    self
      .looks
      .get(&look)
      .map_or(((32.0, 32.0), Pt::default()), |l| {
        ((l.rgba.width() as f32, l.rgba.height() as f32), l.hot)
      })
  }
}

/// An item reshaped by one of its handles.
#[expect(
  clippy::many_single_char_names,
  reason = "geometry reads best as x, y, w, h"
)]
fn reshape(start: &Item, handle: Handle, d: Pt, p: Pt, mods: Mods, m: &dyn Measure) -> Shape {
  match (&start.shape, handle) {
    (s, Handle::Box(g)) => s.boxed().map_or_else(
      || s.clone(),
      |r| s.with_box(drag_grip(&r, g, d.x, d.y, mods)),
    ),
    (Shape::Line(_, b), Handle::Start) => {
      let (_, q) = drag_line(*b, p, mods);
      Shape::Line(q, *b)
    }
    (Shape::Line(a, _), Handle::End) => {
      let (_, q) = drag_line(*a, p, mods);
      Shape::Line(*a, q)
    }
    (Shape::Arrow(_, b), Handle::Start) => {
      let (_, q) = drag_line(*b, p, mods);
      Shape::Arrow(q, *b)
    }
    (Shape::Arrow(a, _), Handle::End) => {
      let (_, q) = drag_line(*a, p, mods);
      Shape::Arrow(*a, q)
    }
    (Shape::Step { at, .. }, Handle::Tail) => Shape::Step {
      at: *at,
      tail: Some(p),
    },
    (Shape::Cursor { at, scale }, Handle::Scale) => {
      let b = start.bounds(m);
      let k = ((b.w + d.x) / b.w.max(1.0)).max((b.h + d.y) / b.h.max(1.0));
      Shape::Cursor {
        at: *at,
        scale: (scale * k).clamp(0.25, 8.0),
      }
    }
    (s, _) => s.clone(),
  }
}

/// The built-in cursor looks, rasterised at the monitor's scale.
fn builtin_looks(scale: f32) -> HashMap<CursorLook, Look> {
  use crate::assets::{CURSOR_ARROW, CURSOR_BEAM, CURSOR_HAND};
  let mut out = HashMap::new();
  for (look, (svg, hot)) in [
    (CursorLook::Arrow, CURSOR_ARROW),
    (CursorLook::Hand, CURSOR_HAND),
    (CursorLook::Beam, CURSOR_BEAM),
  ] {
    if let Some(img) = rasterise(svg, 32.0 * scale) {
      out.insert(
        look,
        Look {
          image: render_image(&img),
          rgba: Arc::new(img),
          hot: Pt::new(hot.0 * scale, hot.1 * scale),
        },
      );
    }
  }
  out
}

fn rasterise(svg: &[u8], size: f32) -> Option<RgbaImage> {
  use resvg::{tiny_skia, usvg};
  let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
  let px = size.round().max(1.0) as u32;
  let mut pix = tiny_skia::Pixmap::new(px, px)?;
  let k = size / tree.size().width();
  resvg::render(
    &tree,
    tiny_skia::Transform::from_scale(k, k),
    &mut pix.as_mut(),
  );
  let mut img = RgbaImage::new(px, px);
  for (d, s) in img.pixels_mut().zip(pix.pixels()) {
    let c = s.demultiply();
    d.0 = [c.red(), c.green(), c.blue(), c.alpha()];
  }
  Some(img)
}

/// What an export needs of a session, owned, for a background thread.
pub struct Snapshot {
  pub shot: Arc<Shot>,
  pub frame: Rect,
  pub doc: Doc,
  pub version: u64,
  sizes: Sizes,
  looks: HashMap<CursorLook, (Arc<RgbaImage>, Pt)>,
}

impl Snapshot {
  /// The picture of a look at capture scale, with its hot spot.
  #[must_use]
  pub fn look(&self, look: CursorLook) -> Option<(RgbaImage, Pt)> {
    self.looks.get(&look).map(|(i, hot)| ((**i).clone(), *hot))
  }
}

impl Measure for Snapshot {
  fn text(&self, text: &str, style: &Style) -> (f32, f32) {
    self.sizes.get(text, style).unwrap_or_else(|| {
      let lines = text.split('\n').count().max(1) as f32;
      let longest = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0) as f32;
      (
        longest * style.font_size * 0.56,
        lines * style.font_size * LINE,
      )
    })
  }

  fn cursor(&self, look: CursorLook) -> ((f32, f32), Pt) {
    self
      .looks
      .get(&look)
      .map_or(((32.0, 32.0), Pt::default()), |(i, hot)| {
        ((i.width() as f32, i.height() as f32), *hot)
      })
  }
}

impl Session {
  /// Take `frame` at once (no overlay: the instant captures).
  pub fn take_now(&mut self, frame: Rect, cx: &mut Context<Self>) {
    self.frame = Some(frame.round());
    self.took(cx);
  }

  /// An owned copy of what the picture is made of, if there is a frame.
  #[must_use]
  pub fn snapshot(&self) -> Option<Snapshot> {
    Some(Snapshot {
      shot: self.shot.clone(),
      frame: self.frame?,
      doc: self.doc.clone(),
      version: self.version,
      sizes: self.sizes.borrow().clone(),
      looks: self
        .looks
        .iter()
        .map(|(k, l)| (*k, (l.rgba.clone(), l.hot)))
        .collect(),
    })
  }
}

/// The monitor under a frame's lower left corner (the readout goes under
/// it), else under its upper left (where it goes when there's no room
/// below). Each overlay otherwise pulls the readout into its own screen,
/// and every monitor right of the frame showed a copy at its left edge.
fn readout_monitor(monitors: &[Monitor], frame: &Rect) -> Option<usize> {
  let at = |p: Pt| {
    monitors
      .iter()
      .find(|m| m.rect.contains(p))
      .map(|m| m.index)
  };
  at(Pt::new(frame.x, frame.bottom() - 1.0)).or_else(|| at(Pt::new(frame.x, frame.y)))
}

#[cfg(test)]
mod tests {
  use super::readout_monitor;
  use crate::platform::Monitor;
  use shutter_core::Rect;

  fn monitor(index: usize, x: f32, h: f32) -> Monitor {
    let rect = Rect::new(x, 0.0, 1920.0, h);
    Monitor {
      index,
      rect,
      work: rect,
      scale: 1.0,
      primary: index == 0,
    }
  }

  #[test]
  fn one_monitor_shows_a_frames_size() {
    let three = [
      monitor(0, 0.0, 1080.0),
      monitor(1, 1920.0, 1080.0),
      monitor(2, 3840.0, 1080.0),
    ];
    let frame = Rect::new(2000.0, 100.0, 300.0, 200.0);
    assert_eq!(readout_monitor(&three, &frame), Some(1));
    // Across two screens: the one its left edge is on.
    let wide = Rect::new(1500.0, 100.0, 1000.0, 200.0);
    assert_eq!(readout_monitor(&three, &wide), Some(0));
    // A lower left corner below a shorter screen: the upper left one.
    let short = [monitor(0, 0.0, 720.0), monitor(1, 1920.0, 1080.0)];
    let tall = Rect::new(100.0, 600.0, 2000.0, 400.0);
    assert_eq!(readout_monitor(&short, &tall), Some(0));
  }
}
