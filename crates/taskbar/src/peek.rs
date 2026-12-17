//! An app's windows, shown small above its icon while the pointer rests on it.
//!
//! The panel, the titles and the buttons are the bar's. Each picture is a
//! window of its own that Windows draws the other window into, live
//! ([`crate::sys::Live`]): we never get to see what is in it. It lies over its
//! card and lets the pointer through.
//!
//! Where the user wants no pictures, an app's panel has its buttons in words,
//! and what it plays.
//!
//! There is one panel. On the next icon it goes there and takes that app's
//! size, as the names do, and what was on it gives way to what comes.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, MouseButton,
  ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _, Styled as _,
  Window, div, point, px, size,
};
use lithe::expansion::zoom;
use lithe::platform::desktop;
use lithe::widgets::icon;
use lithe::{
  Emerge, Key, SpringCfg, hp, interactive, interactive_in, layer, press_scale, smooth, swap_style,
};
use look::Theme;

use crate::bar::{GAP, View};
use crate::buttons::AppButton;
use crate::draw::{NAME, Piece, SMALL, on, placed, wide};
use crate::model::Entry;
use crate::plan::{MARGIN, PAD, Plan, whole};
use crate::state::{Face, Playing};
use crate::strip::STRIP;
use crate::sys::{self, Live};

/// How long the pointer rests on an icon, on the next one while there is a
/// panel already, and how long that stays without it.
const REST: Duration = Duration::from_millis(400);
const NEXT: Duration = Duration::from_millis(60);
const STAYS: Duration = Duration::from_millis(220);
/// A picture is so tall, or so wide at most.
const TALL: f32 = 120.0;
const WIDE: f32 = 214.0;
/// What a card has at least for its title.
const LEAST: f32 = 132.0;
const HEAD: f32 = 30.0;
/// Around a card's picture, around the cards, and between them.
const INSET: f32 = 8.0;
/// The buttons apps have for their windows, under the pictures.
const KEYS: f32 = 34.0;
const KEY: f32 = 28.0;
const AROUND: f32 = 6.0;
const BETWEEN: f32 = 2.0;
/// What plays has so much room at least, and over it the name of its window
/// where there are no cards.
const PLAYS: f32 = 264.0;
const LINE: f32 = 24.0;
/// An app's button in words: around them, between two, and what they have at
/// least and at most side by side.
const WORD_PAD: f32 = 10.0;
const WORD_GAP: f32 = 4.0;
const WORDS: f32 = 180.0;
const WORDS_MOST: f32 = 320.0;
/// The springs of the panel's place, and of the button it is over.
const PLACE: [Key; 4] = [
  Key::new("peek.x"),
  Key::new("peek.y"),
  Key::new("peek.w"),
  Key::new("peek.h"),
];
const OVER: Key = Key::new("peek.over");
/// And of what is on it.
const SIDES: [&str; 4] = [".x", ".y", ".w", ".h"];
/// Smaller than this, nothing can be told apart.
const SMALLEST: f32 = 0.5;

/// One window's card. All from the panel's upper left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
  pub at: Bounds<Pixels>,
  pub picture: Bounds<Pixels>,
}

/// Puts cards beside each other, for windows of these shapes (width by
/// height), and says how large the panel is. They shrink to fit into `most`;
/// None if they would be too small then.
#[must_use]
#[expect(clippy::many_single_char_names, reason = "sizes and a scale")]
pub fn cards(shapes: &[f32], keys: bool, most: f32) -> Option<(Vec<Card>, gpui::Size<Pixels>)> {
  if shapes.is_empty() {
    return None;
  }
  let n = shapes.len() as f32;
  let fixed = AROUND * 2.0 + BETWEEN * (n - 1.0) + INSET * 2.0 * n;
  let wide = |shape: f32, s: f32| (TALL * s * shape).min(WIDE * s).max(LEAST * s);
  let all = |s: f32| fixed + shapes.iter().map(|shape| wide(*shape, s)).sum::<f32>();
  let s = ((most - fixed) / (all(1.0) - fixed)).min(1.0);
  if s < SMALLEST {
    return None;
  }
  let tall = TALL * s;
  let card = INSET * 2.0 + HEAD + tall + KEYS * on(keys);
  let mut x = AROUND;
  let made = shapes.iter().map(|shape| {
    let room = wide(*shape, s);
    // As large as it gets in its room, in the middle.
    let w = (tall * shape).min(room);
    let h = (w / shape).min(tall);
    let at = Bounds::new(
      point(px(x), px(AROUND)),
      size(px(room + INSET * 2.0), px(card)),
    );
    let picture = Bounds::new(
      point(
        at.left() + px(INSET + (room - w) / 2.0),
        at.top() + px(INSET + HEAD + (tall - h) / 2.0),
      ),
      size(px(w), px(h)),
    );
    x += room + INSET * 2.0 + BETWEEN;
    Card { at, picture }
  });
  let made = made.collect();
  Some((made, size(px(all(s)), px(card + AROUND * 2.0))))
}

/// What is on a panel, and how large that is. All from its upper left corner.
#[derive(Debug, PartialEq)]
pub struct Laid {
  pub cards: Vec<Card>,
  /// The name of a window that has no card.
  name: Option<Bounds<Pixels>>,
  /// For each window whose buttons are words: its name, and them.
  words: Vec<(Bounds<Pixels>, Vec<Bounds<Pixels>>)>,
  /// What plays, below the rest.
  strip: Option<Bounds<Pixels>>,
  pub size: gpui::Size<Pixels>,
}

/// Puts cards for windows of these `shapes` on a panel, and under them what
/// `plays`. None if there is nothing, or the cards would be too small.
#[must_use]
pub fn lay(shapes: &[f32], keys: bool, plays: bool, most: f32) -> Option<Laid> {
  if !plays {
    let (cards, size) = cards(shapes, keys, most)?;
    return Some(Laid {
      cards,
      name: None,
      words: Vec::new(),
      strip: None,
      size,
    });
  }
  let some = cards(shapes, keys, most);
  if some.is_none() && !shapes.is_empty() {
    return None;
  }
  let bare = some.is_none();
  let (mut cards, mut panel) = some.unwrap_or((Vec::new(), size(px(0.), px(AROUND + LINE))));
  let wide = panel.width.max(px(PLAYS + AROUND * 2.0));
  let aside = point((wide - panel.width) / 2.0, px(0.));
  for card in &mut cards {
    card.at.origin += aside;
    card.picture.origin += aside;
  }
  let inner = wide - px(AROUND * 2.0);
  let top = panel.height;
  panel = size(wide, top + px(STRIP + AROUND));
  Some(Laid {
    cards,
    name: bare.then(|| Bounds::new(point(px(AROUND), px(AROUND)), size(inner, px(LINE)))),
    words: Vec::new(),
    strip: Some(Bounds::new(point(px(AROUND), top), size(inner, px(STRIP)))),
    size: panel,
  })
}

/// The same without pictures: for each window its name, and under it buttons
/// this wide, in as many lines as they need.
#[must_use]
pub fn lay_words(windows: &[Vec<f32>], plays: bool) -> Laid {
  let mut widest = if plays { PLAYS } else { WORDS };
  let mut top = AROUND;
  let mut words = Vec::new();
  for buttons in windows {
    let mut at = point(0.0, top + LINE);
    let mut placed = Vec::new();
    for wide in buttons {
      if at.x > 0.0 && at.x + wide > WORDS_MOST {
        at = point(0.0, at.y + KEY + WORD_GAP);
      }
      placed.push(Bounds::new(
        point(px(AROUND + at.x), px(at.y)),
        size(px(*wide), px(KEY)),
      ));
      widest = widest.max(at.x + wide);
      at.x += wide + WORD_GAP;
    }
    let name = Bounds::new(point(px(AROUND), px(top)), size(px(0.), px(LINE)));
    words.push((name, placed));
    top = at.y + KEY + AROUND;
  }
  for (name, _) in &mut words {
    name.size.width = px(widest);
  }
  let strip = plays.then(|| {
    let at = Bounds::new(point(px(AROUND), px(top)), size(px(widest), px(STRIP)));
    top += STRIP + AROUND;
    at
  });
  Laid {
    cards: Vec::new(),
    name: None,
    words,
    strip,
    size: size(px(widest + AROUND * 2.0), px(top)),
  }
}

/// What of a picture at `at` is inside `clip`: where that is, and which part
/// of the picture, all of it being 1 wide and 1 tall. None if nothing is.
fn cut(at: Bounds<f32>, clip: Bounds<f32>) -> Option<(Bounds<f32>, Bounds<f32>)> {
  let inside = at.intersect(&clip);
  let (w, h) = (at.size.width, at.size.height);
  if inside.size.width < 1.0 || inside.size.height < 1.0 || w < 1.0 || h < 1.0 {
    return None;
  }
  let from = inside.origin - at.origin;
  let part = Bounds::new(
    point(from.x / w, from.y / h),
    size(inside.size.width / w, inside.size.height / h),
  );
  Some((inside, part))
}

/// What the panel shows of one app, now or on its way out.
struct Peek {
  app: String,
  windows: Vec<(isize, SharedString)>,
  /// One of them has buttons of its own.
  keys: bool,
  /// Those that have, where there are no pictures, each with its buttons.
  words: Vec<(isize, SharedString, Vec<AppButton>)>,
  /// What it plays, and the app or its window in words.
  plays: Option<Playing>,
  name: SharedString,
}

impl Peek {
  /// What is on it is looked up for each frame.
  fn of(app: String) -> Self {
    Self {
      app,
      windows: Vec::new(),
      keys: false,
      words: Vec::new(),
      plays: None,
      name: SharedString::default(),
    }
  }
}

/// The bar's previews.
#[derive(Default)]
pub struct Peeks {
  /// What is on the panel: the last is the app it is about, the others give
  /// way to that.
  all: Vec<Peek>,
  open: bool,
  /// Where the panel is, or goes to. None while there is none.
  full: Option<Bounds<Pixels>>,
  /// What is to be open soon, and what waits for it.
  soon: Option<(Option<String>, gpui::Task<()>)>,
  /// This app's icon was just pressed: it stays shut until the pointer was
  /// elsewhere.
  done: Option<String>,
  /// For the demo: open, wherever the pointer is.
  fixed: Option<String>,
  /// Its icon was clicked: it stays until a click elsewhere.
  held: Option<String>,
  lives: HashMap<isize, Option<Live>>,
  /// The pictures on the apps' own buttons, with those that give way.
  faces: HashMap<String, Faces>,
  /// The same for their words.
  said: HashMap<String, Vec<SharedString>>,
}

type Faces = Vec<(u64, Face)>;

impl Peeks {
  #[must_use]
  pub fn open(&self) -> Option<&str> {
    let last = self.all.last().filter(|_| self.open);
    last.map(|p| p.app.as_str())
  }

  /// Shuts it, and keeps it shut while the pointer stays.
  pub fn shut(&mut self, app: Option<&str>) {
    self.soon = None;
    self.fixed = None;
    self.held = None;
    self.done = app.or(self.open()).map(Into::into);
    self.open = false;
  }

  /// All of it at once: the bar itself is going.
  pub fn clear(&mut self) {
    *self = Self::default();
  }

  /// Opens it, and keeps it wherever the pointer goes.
  pub fn hold(&mut self, app: &str) {
    self.done = None;
    self.held = Some(app.into());
  }

  #[must_use]
  pub fn held(&self) -> Option<&String> {
    self.held.as_ref()
  }

  /// A press closes what is held, unless it is on it, or on its icon, which
  /// sees to it itself.
  pub fn pressed(&mut self, at: Point<Pixels>, on: Option<&SharedString>) {
    let Some(held) = &self.held else { return };
    let icon = on.and_then(|k| k.strip_prefix("app:"));
    if icon != Some(held) && !self.full.is_some_and(|b| b.contains(&at)) {
      self.shut(None);
    }
  }

  pub fn fix(&mut self, app: Option<String>) {
    self.fixed = app;
  }
}

impl View {
  /// The app whose windows are to be shown now, for where the pointer is.
  fn peeked(&self, window: &Window, cx: &Context<Self>) -> Option<String> {
    if let Some(fixed) = &self.peeks.fixed {
      return Some(fixed.clone());
    }
    let dragged = self.grab.as_ref().is_some_and(|g| g.moved);
    if self.menus.is_open() || self.pop || dragged {
      return None;
    }
    let pointer = window.mouse_position();
    // On the panel, or between it and the bar.
    let full = self.peeks.full.map(|b| b.dilate(px(PAD + GAP)));
    if let Some(held) = &self.peeks.held {
      return Some(held.clone());
    }
    if let Some(open) = self.peeks.open()
      && full.is_some_and(|b| b.contains(&pointer))
    {
      return Some(open.to_string());
    }
    let hovered = self.ptr.hovered.as_ref()?;
    let app = hovered.strip_prefix("app:")?;
    let mut shown = self.shown.iter().filter(|s| !s.gone);
    let entry = &shown.find(|s| s.entry.app == app)?.entry;
    let state = self.state.read(cx);
    let some = state.peek && !entry.here.is_empty()
      || state.playing_in(entry).is_some()
      || state.keyed(entry);
    let some = some && self.peeks.done.as_deref() != Some(app);
    some.then(|| app.to_string())
  }

  /// Opens and shuts them as the pointer goes, each after a moment.
  fn follow_pointer(&mut self, window: &Window, cx: &mut Context<Self>) {
    if let Some(done) = &self.peeks.done {
      let key = format!("app:{done}");
      if !self.ptr.is_hovered(&key) {
        self.peeks.done = None;
      }
    }
    let want = self.peeked(window, cx);
    let open = self.peeks.open().map(str::to_string);
    if want == open {
      self.peeks.soon = None;
      return;
    }
    // A menu or a drag doesn't wait for it.
    let busy = self.menus.is_open() || self.pop || self.grab.as_ref().is_some_and(|g| g.moved);
    if busy {
      self.peeks.held = None;
    }
    if busy || self.peeks.fixed.is_some() || self.peeks.held.is_some() {
      return self.turn_to(want);
    }
    if (self.peeks.soon.as_ref()).is_some_and(|(to, _)| *to == want) {
      return;
    }
    let after = match (&open, &want) {
      (None, _) => REST,
      (_, Some(_)) => NEXT,
      (_, None) => STAYS,
    };
    let to = want.clone();
    let task = cx.spawn(async move |this, cx| {
      cx.background_executor().timer(after).await;
      this
        .update(cx, |v, cx| {
          v.turn_to(to);
          cx.notify();
        })
        .ok();
    });
    self.peeks.soon = Some((want, task));
  }

  fn turn_to(&mut self, app: Option<String>) {
    self.peeks.open = app.is_some();
    let Some(app) = app else { return };
    // One that was just left comes back from where it is.
    let all = &mut self.peeks.all;
    let peek = match all.iter().position(|p| p.app == app) {
      Some(at) => all.remove(at),
      None => Peek::of(app),
    };
    all.push(peek);
  }

  /// Whether a click on an app shows its windows as resting on it does.
  pub(crate) fn fits(&mut self, entry: &Entry, window: &Window, cx: &Context<Self>) -> bool {
    let mut peek = Peek::of(entry.app.clone());
    let wanted = self.state.read(cx).peek && self.look_at(&mut peek, cx);
    wanted && self.lay_out(&peek, window).is_some()
  }

  /// Takes over what an app has now. False if that is nothing to show: then
  /// what is seen stays as it is, and goes.
  fn look_at(&self, peek: &mut Peek, cx: &Context<Self>) -> bool {
    let mut shown = self.shown.iter().filter(|s| !s.gone);
    let Some(entry) = shown.find(|s| s.entry.app == peek.app) else {
      return false;
    };
    let (entry, state) = (&entry.entry, self.state.read(cx));
    let plays = state.playing_in(entry);
    let live = state.peek || self.peeks.fixed.is_some();
    let here = if live { entry.here.as_slice() } else { &[] };
    let title = |id: &isize| {
      let w = state.seen.windows.iter().find(|w| w.id == *id)?;
      Some((*id, SharedString::from(w.title.clone())))
    };
    let words = entry.here.iter().filter(|_| !live).filter_map(|id| {
      let keys = state.keys_of(*id, plays.as_ref());
      let (id, title) = title(id).filter(|_| !keys.is_empty())?;
      Some((id, title, keys.into_iter().map(|(b, _)| b).collect()))
    });
    let words: Vec<_> = words.collect();
    if here.is_empty() && words.is_empty() && plays.is_none() {
      return false;
    }
    peek.windows = here.iter().filter_map(title).collect();
    peek.keys = live && state.keyed(entry);
    peek.words = words;
    peek.plays = plays;
    peek.name = self.name(entry, cx);
    true
  }

  /// What is where on an app's panel. None if its windows are too many: a
  /// click on the icon has the list.
  fn lay_out(&mut self, peek: &Peek, window: &Window) -> Option<Laid> {
    if !peek.words.is_empty() {
      let wide = |b: &AppButton| (wide(&said(b), NAME, window) + WORD_PAD * 2.0).min(WORDS_MOST);
      let each = peek
        .words
        .iter()
        .map(|(.., all)| all.iter().map(wide).collect());
      return Some(lay_words(&each.collect::<Vec<_>>(), peek.plays.is_some()));
    }
    let owner = desktop::window_id(window);
    let shapes = peek.windows.iter().map(|(id, _)| {
      let lives = &mut self.peeks.lives;
      let live = lives.entry(*id).or_insert_with(|| Live::of(*id, owner?));
      let shape = live.as_ref().and_then(Live::shape);
      shape.unwrap_or(1.6).clamp(0.4, 4.0)
    });
    let shapes: Vec<f32> = shapes.collect();
    let screen = f32::from(window.viewport_size().width);
    let most = screen - MARGIN * 2.0;
    lay(&shapes, peek.keys, peek.plays.is_some(), most)
  }

  /// The panel with the previews, and where it is.
  pub(crate) fn previews(
    &mut self,
    p: &Plan,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    self.follow_pointer(window, cx);
    let mut peeks = std::mem::take(&mut self.peeks.all);
    let drawn = self.panel_of(&mut peeks, p, t, window, cx);
    if drawn.is_none() {
      for peek in peeks.drain(..) {
        self.let_go_of(&peek);
      }
      self.m.forget("peek");
      (self.peeks.open, self.peeks.full) = (false, None);
    }
    let kept = |id: &isize| peeks.iter().any(|p| p.windows.iter().any(|(w, _)| w == id));
    self.peeks.lives.retain(|id, _| kept(id));
    if peeks.is_empty() {
      self.peeks.faces.clear();
      self.peeks.said.clear();
    }
    self.peeks.all = peeks;
    drawn
  }

  /// What was on the panel of an app starts where it belongs the next time.
  fn let_go_of(&mut self, peek: &Peek) {
    let key = Key::new("peek:").join(&peek.app);
    self.m.forget(key);
    let mut all = vec![key.join(".plays")];
    for (id, _) in &peek.windows {
      let one = key.number(*id as u64);
      all.extend([one.join(".card"), one.join(".picture")]);
    }
    for (id, _, words) in &peek.words {
      let one = key.number(*id as u64);
      all.push(one.join(".name"));
      all.extend(words.iter().map(|b| one.number(u64::from(b.id))));
    }
    for key in all {
      for side in SIDES {
        self.m.forget(key.join(side));
      }
    }
  }

  /// Where something is on its way to its place on a panel, all from the middle
  /// of its lower edge: that is where the panel stays as it grows or shrinks.
  fn glide(&mut self, key: Key, to: Bounds<Pixels>, laid: &Laid) -> Bounds<f32> {
    let [x, y, w, h] = SIDES.map(|side| key.join(side));
    let left = f32::from(to.left() - laid.size.width / 2.0);
    let top = f32::from(to.top() - laid.size.height);
    let cfg = SpringCfg::DEFAULT;
    let at = point(self.m.px(x, left, cfg), self.m.px(y, top, cfg));
    let w = self.m.px(w, f32::from(to.size.width), cfg);
    let h = self.m.px(h, f32::from(to.size.height), cfg);
    Bounds::new(at, size(w.max(0.0), h.max(0.0)))
  }

  /// Where the panel is to be for something `large` over a button.
  fn over(
    &self,
    button: Bounds<Pixels>,
    large: gpui::Size<Pixels>,
    p: &Plan,
    window: &Window,
  ) -> Bounds<Pixels> {
    let scale = self.monitor.scale;
    let screen = f32::from(window.viewport_size().width);
    let x = f32::from(button.center().x - large.width / 2.0);
    let most = screen - f32::from(large.width) - MARGIN;
    let top = f32::from(p.main.top()) - GAP * 2.0 - f32::from(large.height);
    let origin = point(
      px(whole(x.min(most).max(MARGIN), scale)),
      px(whole(top, scale)),
    );
    Bounds::new(origin, large)
  }

  #[expect(clippy::many_single_char_names, reason = "places and colors")]
  fn panel_of(
    &mut self,
    peeks: &mut Vec<Peek>,
    p: &Plan,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    let peek = peeks.last_mut()?;
    let some = self.look_at(peek, cx);
    // Its last window was closed: what is seen goes.
    self.peeks.open &= some;
    let laid = self.lay_out(peek, window);
    self.peeks.open &= laid.is_some();
    let open = self.peeks.open;
    let button = self.anchors.get(&format!("app:{}", peek.app))?;
    if let Some(laid) = laid.filter(|_| open) {
      let full = self.over(button, laid.size, p, window);
      // It comes out where it belongs, and goes on from there.
      if self.peeks.full.replace(full).is_none() {
        let [x, y, w, h] = PLACE;
        self.m.set(x, f32::from(full.left()));
        self.m.set(y, f32::from(full.top()));
        self.m.set(w, f32::from(full.size.width));
        self.m.set(h, f32::from(full.size.height));
        self.m.set(OVER, f32::from(button.center().x));
        self.m.set(Key::new("peek:").join(&peek.app), 1.0);
      }
    }
    let full = self.peeks.full?;
    let spring = if open {
      SpringCfg::DEFAULT
    } else {
      SpringCfg::SNAPPY
    };
    let there = self.m.spring_from("peek", 0.0, on(open), spring);
    if there < 0.005 && !open {
      return None;
    }
    let to = [
      full.left(),
      full.top(),
      full.size.width,
      full.size.height,
      button.center().x,
    ];
    let [x, y, w, h] = PLACE;
    let mut at = [0.0; 5];
    for ((at, key), to) in at.iter_mut().zip([x, y, w, h, OVER]).zip(to) {
      *at = self.m.px(key, f32::from(to), SpringCfg::DEFAULT);
    }
    let [x, y, w, h, over] = at;
    let is = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    // It goes back into the button it is over, also halfway to the next.
    let mut button = button;
    button.origin.x += px(over) - button.center().x;
    let now = Emerge::of(is, button).now(there);
    let seen = Emerge::seen(there);
    let piece = Piece {
      at: now,
      radius: 12.0,
      plain: t.raised,
      mica: self.mica(t, cx),
      cover: gpui::transparent_black(),
      edge: t.edge,
      shadow: look::shadow(t.shadow, 0.6),
    };
    let count = peeks.len();
    let mut at = 0;
    let mut inside = Vec::new();
    peeks.retain(|peek| {
      at += 1;
      let last = at == count;
      let key = Key::new("peek:").join(&peek.app);
      let here = self.m.spring_from(key, 0.0, on(last), SpringCfg::CONTENT);
      if here < 0.01 && !last {
        self.let_go_of(peek);
        return false;
      }
      if last {
        // What gives way takes no clicks any more.
        let cover = div().absolute().inset_0();
        inside.push(if open { cover.occlude() } else { cover }.into_any_element());
      }
      inside.extend(self.sheet(peek, is, (there, here.clamp(0.0, 1.0)), t, window, cx));
      true
    });
    // What doesn't fit yet is cut off at the edge.
    let clip = div()
      .absolute()
      .left(px(x.floor()))
      .top(px(y.floor()))
      .w(px((x + w).ceil() - x.floor()))
      .h(px((y + h).ceil() - y.floor()))
      .overflow_hidden()
      .children(inside);
    let (zoom, about) = zoom(is, now);
    let content = layer(div().absolute().inset_0().child(clip))
      .scale(zoom)
      .origin(about)
      .opacity(seen);
    let body = layer(div().absolute().inset_0().child(piece.paint())).opacity(seen);
    let el = div().absolute().inset_0().child(body).child(content);
    Some((el.into_any_element(), is))
  }

  /// What one app has on the panel, which `is` there now: in its middle and
  /// on its lower edge. `there` is how far the panel is open, `here` how much
  /// it is about this app.
  fn sheet(
    &mut self,
    peek: &Peek,
    is: Bounds<Pixels>,
    (there, here): (f32, f32),
    t: &Theme,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Option<AnyElement> {
    let laid = self.lay_out(peek, window)?;
    let (scale, open) = (self.monitor.scale, self.peeks.open);
    let key = Key::new("peek:").join(&peek.app);
    let foot = point(is.center().x, is.bottom()).map(f32::from);
    // From the clip's corner.
    let corner = is.origin.map(|v| f32::from(v).floor());
    let on_it = |b: Bounds<f32>| foot - corner + b.origin;
    // Beside others it is there at once: they only give way to it.
    let from = on(self.peeks.full.is_some() && there > 0.5);
    let mut inside = Vec::new();
    for (i, (card, (id, title))) in laid.cards.iter().zip(&peek.windows).enumerate() {
      let wait = 0.025 * i.min(6) as f32 * on(open);
      let one = key.number(*id as u64);
      let came = self
        .m
        .delayed_from(one, from, on(open), SpringCfg::SNAPPY, wait)
        .clamp(0.0, 1.0);
      let live = self.peeks.lives.get(id).and_then(Option::as_ref);
      let bare = live.and_then(Live::shape).is_none();
      let at = self.glide(one.join(".card"), card.at, &laid);
      let picture = self.glide(one.join(".picture"), card.picture, &laid);
      let now = Card {
        at: at.map(px),
        picture: picture.map(px),
      };
      let el = self.card(*id, title, (now, bare), peek, t, cx);
      let at = on_it(at);
      let el = placed(at.x, at.y, scale, el);
      let el = layer(div().absolute().inset_0().child(el)).opacity(came);
      inside.push(el.offset(0.0, (1.0 - came) * 6.0).into_any_element());
      // It doesn't grow with the panel as that opens, so it comes once most of
      // it is there. Until then its place is empty.
      let lit = smooth(0.4, 0.85, there.min(1.0)) * came * smooth(0.15, 0.9, here);
      let place = Bounds::new(foot + picture.origin, picture.size).map(px);
      let place = self.physical(place);
      let clip = self.physical(is);
      if let Some(Some(live)) = self.peeks.lives.get_mut(id) {
        match cut(place, clip) {
          Some((place, part)) => live.place(place, part, lit),
          None => live.place(place, Bounds::default(), 0.0),
        }
      }
    }
    if let Some(name) = laid.name {
      let name = self.glide(key.join(".name"), name, &laid);
      let at = on_it(name);
      inside.push(placed(at.x, at.y, scale, line(&peek.name, name.size, t)));
    }
    for ((name, places), (id, title, buttons)) in laid.words.iter().zip(&peek.words) {
      let one = key.number(*id as u64);
      let name = self.glide(one.join(".name"), *name, &laid);
      let at = on_it(name);
      inside.push(placed(at.x, at.y, scale, line(title, name.size, t)));
      for (place, button) in places.iter().zip(buttons) {
        let place = self.glide(one.number(u64::from(button.id)), *place, &laid);
        let el = self.word_key(*id, button, place.size, t, cx);
        let at = on_it(place);
        inside.push(placed(at.x, at.y, scale, el));
      }
    }
    if let Some(strip) = laid.strip {
      let place = format!("plays:{}", peek.app);
      let strip = self.glide(key.join(".plays"), strip, &laid);
      let at = on_it(strip);
      if let Some(el) = self.strip(&place, None, peek.plays.clone(), strip.size.width, t, cx) {
        inside.push(placed(at.x, at.y, scale, el));
      }
    }
    let blur = if self.m.reduced() {
      0.0
    } else {
      (1.0 - here) * 4.0
    };
    let el = layer(div().absolute().inset_0().children(inside));
    Some(el.opacity(here).blur(blur).into_any_element())
  }

  /// A window's card without its picture: its title, a button to close it,
  /// and a sign where Windows has no picture (`bare`).
  fn card(
    &mut self,
    id: isize,
    title: &SharedString,
    (card, bare): (Card, bool),
    peek: &Peek,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let key = format!("peek:{id}");
    let shut = format!("shut:{id}");
    let (hover, press) = hp(self, &key);
    let (on_shut, _) = hp(self, &shut);
    let front = self.state.read(cx).seen.front == Some(id);
    let front = self
      .m
      .spring(Key::new(&key).join(".front"), on(front), SpringCfg::SNAPPY);
    let light = t
      .row
      .opacity((hover * 0.9 + front * 0.5 - press * 0.2).clamp(0.0, 1.0));
    let known = self.state.read(cx).known.get(&peek.app);
    let small = known.and_then(|k| k.icon.at(16.0, self.monitor.scale));
    let close = div()
      .id(SharedString::from(shut.clone()))
      .flex_none()
      .size(px(22.))
      .rounded(px(6.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(on_shut))
      .child(icon("close", 10.0, t.text))
      .on_click(cx.listener(move |v, _, _, cx| {
        cx.stop_propagation();
        v.close_window(id, cx);
      }));
    let close = interactive_in(&key, &shut, close, cx);
    let head = div()
      .absolute()
      .left(px(INSET))
      .right(px(INSET / 2.0))
      .top(px(INSET / 2.0))
      .h(px(HEAD - 2.0))
      .flex()
      .items_center()
      .gap(px(7.))
      .children(small.map(|i| gpui::img(i).flex_none().size(px(16.))))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .text_size(px(NAME))
          .text_color(t.text)
          .child(if title.is_empty() {
            "Untitled".into()
          } else {
            title.clone()
          }),
      )
      .child(layer(close).opacity(hover));
    let picture = card.picture - card.at.origin;
    let none = bare.then(|| {
      div()
        .absolute()
        .left(picture.left())
        .top(picture.top())
        .w(picture.size.width)
        .h(picture.size.height)
        .rounded(px(6.))
        .bg(t.row.opacity(0.5))
        .flex()
        .items_center()
        .justify_center()
        .child(icon("window", 20.0, t.faint))
    });
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .w(card.at.size.width)
      .h(card.at.size.height)
      .rounded(px(9.))
      .bg(light)
      .children(none)
      .child(head)
      .children(self.keys((id, peek.plays.as_ref()), &key, t, cx))
      .on_click(cx.listener(move |v, _, _, cx| {
        v.peeks.shut(None);
        Self::aside(cx, move || _ = sys::forward(id));
        cx.notify();
      }))
      .on_mouse_down(
        MouseButton::Middle,
        cx.listener(move |v, _, _, cx| v.close_window(id, cx)),
      );
    interactive(&key, el, cx).into_any_element()
  }

  /// The buttons an app has for a window, in the middle under its picture.
  fn keys(
    &mut self,
    (window, plays): (isize, Option<&Playing>),
    around: &str,
    t: &Theme,
    cx: &Context<Self>,
  ) -> Option<AnyElement> {
    let all = self.state.read(cx).keys_of(window, plays);
    if all.is_empty() {
      return None;
    }
    let each = all
      .into_iter()
      .map(|(button, picture)| self.app_key(window, around, &button, picture, t, cx));
    let each: Vec<_> = each.collect();
    let row = div()
      .absolute()
      .left_0()
      .right_0()
      .bottom(px(INSET - 3.0))
      .h(px(KEY))
      .flex()
      .justify_center()
      .gap(px(2.))
      .children(each);
    Some(row.into_any_element())
  }

  fn app_key(
    &mut self,
    window: isize,
    around: &str,
    button: &AppButton,
    picture: Face,
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let (id, can, dismisses) = (button.id, button.can(), button.dismisses());
    let key = format!("key:{window}:{id}");
    let (hover, press) = if can { hp(self, &key) } else { (0.0, 0.0) };

    let faint = on(button.is_disabled());
    let faint = self
      .m
      .spring(Key::new(&key).join(".faint"), faint, SpringCfg::SNAPPY);
    let bare = picture.is_none().then(|| {
      // Without one, its words have to do.
      let words = div().max_w(px(96.)).truncate().child(said(button));
      words.text_size(px(SMALL)).text_color(t.text)
    });
    // One picture gives way to the next.
    let now = picture.as_ref().map_or(0, |p| Arc::as_ptr(p) as u64);
    let mut faces = self.peeks.faces.remove(&key).unwrap_or_default();
    if faces.last().is_none_or(|(is, _)| *is != now) {
      faces.retain(|(is, _)| *is != now);
      faces.push((now, picture));
    }
    let layers = self.m.swap(Key::new(&key).join(".face"), now);
    faces.retain(|(is, _)| layers.iter().any(|l| l.id == *is));
    let drawn = layers.iter().filter_map(|l| {
      let (_, picture) = faces.iter().find(|(is, _)| *is == l.id)?;
      let face = gpui::img(picture.clone()?).size(px(16.));
      let face = layer(div().absolute().inset_0().child(face));
      Some(face.opacity(l.presence).scale(0.7 + 0.3 * l.presence))
    });
    let drawn: Vec<_> = drawn.collect();
    let pad = if bare.is_some() { 6.0 } else { 0.0 };
    let face = match bare {
      Some(words) => words,
      None => div().relative().size(px(16.)).children(drawn),
    };
    self.peeks.faces.insert(key.clone(), faces);
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .h(px(KEY))
      .min_w(px(KEY))
      .px(px(pad))
      .child(self.anchors.track(key.clone()))
      .rounded(px(7.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover.clamp(0.0, 1.0)))
      .child(
        layer(face)
          .scale(press_scale(press, 0.12))
          .opacity(1.0 - 0.6 * faint.clamp(0.0, 1.0)),
      )
      .on_click(cx.listener(move |v, _, _, cx| {
        cx.stop_propagation();
        if can {
          v.press_key(window, id, dismisses, cx);
        }
      }));
    interactive_in(around, &key, el, cx).into_any_element()
  }

  fn press_key(&mut self, window: isize, id: u32, dismisses: bool, cx: &mut Context<Self>) {
    self.state.read(cx).press_button(window, id);
    if dismisses {
      self.peeks.shut(None);
      cx.notify();
    }
  }

  /// An app's button in words, where there is no picture of its window.
  fn word_key(
    &mut self,
    window: isize,
    button: &AppButton,
    at: gpui::Size<f32>,
    t: &Theme,
    cx: &Context<Self>,
  ) -> AnyElement {
    let (id, can, dismisses) = (button.id, button.can(), button.dismisses());
    let key = format!("word:{window}:{id}");
    let (hover, press) = if can { hp(self, &key) } else { (0.0, 0.0) };
    let name = Key::new(&key);
    let faint = on(button.is_disabled());
    let faint = self
      .m
      .spring(name.join(".faint"), faint, SpringCfg::SNAPPY)
      .clamp(0.0, 1.0);
    // "Mute" gives way to "Unmute".
    let words = said(button);
    let mut all = self.peeks.said.remove(&key).unwrap_or_default();
    if all.last() != Some(&words) {
      all.retain(|w| *w != words);
      all.push(words.clone());
    }
    let layers = self.m.swap(name.join(".said"), Key::new(&words).hash());
    all.retain(|w| layers.iter().any(|l| l.id == Key::new(w).hash()));
    let reduced = self.m.reduced();
    let drawn = layers.into_iter().filter_map(|l| {
      let words = all.iter().find(|w| Key::new(w).hash() == l.id)?.clone();
      let style = swap_style(l, reduced);
      let words = div().whitespace_nowrap().child(words);
      let words = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(words);
      Some(
        layer(words)
          .opacity(style.opacity)
          .blur(style.blur * 0.4)
          .into_any_element(),
      )
    });
    let drawn: Vec<_> = drawn.collect();
    self.peeks.said.insert(key.clone(), all);
    let face = div().relative().size_full().children(drawn);
    let el = div()
      .id(SharedString::from(key.clone()))
      .w(px(at.width))
      .h(px(at.height))
      .rounded(px(7.))
      .overflow_hidden()
      .text_size(px(NAME))
      .text_color(t.text)
      .bg(t.row.opacity(0.45 + 0.55 * hover.clamp(0.0, 1.0)))
      .child(
        layer(face)
          .scale(press_scale(press, 0.06))
          .opacity(1.0 - 0.6 * faint),
      )
      .on_click(cx.listener(move |v, _, _, cx| {
        if can {
          v.press_key(window, id, dismisses, cx);
        }
      }));
    interactive(&key, el, cx).into_any_element()
  }

  fn close_window(&self, id: isize, cx: &Context<Self>) {
    let home = self.state.read(cx).home.clone();
    Self::aside(cx, move || {
      if let Err(why) = sys::close(id) {
        home.say("A window was not closed", &why);
      }
    });
  }
}

/// What a button of an app says.
fn said(button: &AppButton) -> SharedString {
  if button.tip.is_empty() {
    format!("Button {}", button.id).into()
  } else {
    button.tip.clone().into()
  }
}

/// A name over what is below it.
fn line(words: &SharedString, at: gpui::Size<f32>, t: &Theme) -> gpui::Div {
  div()
    .w(px(at.width))
    .h(px(at.height))
    .px(px(4.))
    .flex()
    .items_center()
    .child(div().min_w_0().truncate().child(words.clone()))
    .text_size(px(SMALL))
    .text_color(t.dim)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn words_take_as_many_lines_as_they_need() {
    let laid = lay_words(&[vec![60.0, 80.0, 70.0], vec![200.0, 200.0]], true);
    let (name, first) = &laid.words[0];
    let (below, second) = &laid.words[1];
    assert!(first.windows(2).all(|w| w[0].right() < w[1].left()));
    assert!(first.iter().all(|b| b.top() >= name.bottom()));
    assert!(below.top() >= first[2].bottom());
    assert!(second[1].top() > second[0].bottom(), "two don't fit");
    let strip = laid.strip.expect("it plays");
    assert!(strip.top() >= second[1].bottom() && strip.bottom() < laid.size.height);
    let inside = |b: &Bounds<Pixels>| b.right() <= laid.size.width - px(AROUND) + px(0.01);
    assert!(
      laid
        .words
        .iter()
        .all(|(n, all)| inside(n) && all.iter().all(inside))
    );
    assert!(lay_words(&[vec![60.0]], false).strip.is_none());
  }

  #[test]
  fn each_picture_keeps_its_shape_and_stays_in_its_card() {
    let shapes = [16.0 / 9.0, 0.5, 4.0, 1.0];
    let (cards, panel) = cards(&shapes, false, 1900.0).expect("there is room for four");
    let mut last = px(0.0);
    for (card, shape) in cards.iter().zip(shapes) {
      let p = card.picture;
      let now = p.size.width / p.size.height;
      assert!((now - shape).abs() < 0.01, "{now} for {shape}");
      assert!(p.left() >= card.at.left() && p.right() <= card.at.right());
      assert!(p.top() >= card.at.top() + px(HEAD) && p.bottom() <= card.at.bottom());
      assert!(card.at.left() > last, "they don't lie over each other");
      last = card.at.right();
    }
    assert!((panel.width - last - px(AROUND)).abs() < px(0.01));
  }

  #[test]
  fn a_picture_is_cut_at_the_panels_edge_and_keeps_its_scale() {
    let at = Bounds::new(point(100.0, 50.0), size(200.0, 100.0));
    let all = Bounds::new(point(0.0, 0.0), size(1000.0, 1000.0));
    let whole = Bounds::new(point(0.0, 0.0), size(1.0, 1.0));
    assert_eq!(cut(at, all), Some((at, whole)));
    let half = Bounds::new(point(200.0, 0.0), size(1000.0, 1000.0));
    let (place, part) = cut(at, half).expect("half of it is inside");
    assert_eq!(place.left().total_cmp(&200.0), std::cmp::Ordering::Equal);
    assert_eq!(part, Bounds::new(point(0.5, 0.0), size(0.5, 1.0)));
    assert!(cut(at, Bounds::new(point(400.0, 0.0), size(9.0, 9.0))).is_none());
  }

  #[test]
  fn what_plays_is_under_the_cards_or_alone_with_a_name() {
    let plain = lay(&[0.5], false, false, 1908.0).expect("one fits");
    let plays = lay(&[0.5], false, true, 1908.0).expect("one fits");
    let strip = plays.strip.expect("something plays");
    assert!(plain.strip.is_none() && plays.name.is_none());
    assert!(strip.top() >= plays.cards[0].at.bottom() && strip.bottom() < plays.size.height);
    let middle = plays.cards[0].at.center().x - plays.size.width / 2.0;
    assert!(middle.abs() < px(0.01), "a narrow card is in the middle");
    let keys = lay(&[0.5], true, false, 1908.0).expect("one fits");
    let under = keys.cards[0].at.bottom() - keys.cards[0].picture.bottom();
    assert!(under >= px(KEYS) && keys.size.width == plain.size.width);
    let alone = lay(&[], false, true, 1908.0).expect("it needs no window");
    let (name, strip) = (alone.name.expect("a name"), alone.strip.expect("a strip"));
    assert!(alone.cards.is_empty() && name.bottom() <= strip.top());
    assert!(lay(&[], false, false, 1908.0).is_none());
    assert!(
      lay(&[1.6; 40], false, true, 1908.0).is_none(),
      "a click has the list"
    );
  }

  #[test]
  fn many_shrink_to_fit_and_too_many_are_none() {
    for n in 1..30 {
      let Some((cards, panel)) = cards(&vec![1.6; n], false, 1908.0) else {
        assert!(n > 12, "{n} have to fit");
        continue;
      };
      assert_eq!(cards.len(), n);
      assert!(panel.width <= px(1908.1), "{n}: {:?}", panel.width);
    }
    assert!(cards(&[1.6; 40], false, 1908.0).is_none());
    assert!(cards(&[], false, 1908.0).is_none());
  }
}
