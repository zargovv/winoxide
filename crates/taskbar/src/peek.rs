//! An app's windows, shown small above its icon while the pointer rests on it.
//!
//! The panel, the titles and the buttons are the bar's. Each picture is a
//! window of its own that Windows draws the other window into, live
//! ([`crate::sys::Live`]): we never get to see what is in it. It lies over its
//! card and lets the pointer through.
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
use lithe::{Emerge, Key, SpringCfg, hp, interactive, interactive_in, layer, press_scale, smooth};
use look::Theme;

use crate::bar::{GAP, View};
use crate::buttons::AppButton;
use crate::draw::{NAME, Piece, SMALL, on, placed};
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
/// The springs of the panel's place, and of the button it is over.
const PLACE: [Key; 4] = [
  Key::new("peek.x"),
  Key::new("peek.y"),
  Key::new("peek.w"),
  Key::new("peek.h"),
];
const OVER: Key = Key::new("peek.over");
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
    strip: Some(Bounds::new(point(px(AROUND), top), size(inner, px(STRIP)))),
    size: panel,
  })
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
  /// What it plays, and the app or its window in words.
  plays: Option<Playing>,
  name: SharedString,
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
    let some = state.peek && !entry.here.is_empty() || state.playing_in(entry).is_some();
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
      None => Peek {
        app,
        windows: Vec::new(),
        keys: false,
        plays: None,
        name: SharedString::default(),
      },
    };
    all.push(peek);
  }

  /// Whether a click on an app shows its windows as resting on it does.
  pub(crate) fn fits(&mut self, entry: &Entry, window: &Window, cx: &Context<Self>) -> bool {
    let mut peek = Peek {
      app: entry.app.clone(),
      windows: Vec::new(),
      keys: false,
      plays: None,
      name: SharedString::default(),
    };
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
    if here.is_empty() && plays.is_none() {
      return false;
    }
    let title = |id: &isize| {
      let w = state.seen.windows.iter().find(|w| w.id == *id)?;
      Some((*id, w.title.clone().into()))
    };
    peek.windows = here.iter().filter_map(title).collect();
    let some = |id: &isize| {
      let all = state.buttons.get(id);
      all.is_some_and(|all| all.iter().any(|(b, _)| !b.is_hidden()))
    };
    peek.keys = here.iter().any(some);
    peek.plays = plays;
    peek.name = self.name(entry, cx);
    true
  }

  /// What is where on an app's panel. None if its windows are too many: a
  /// click on the icon has the list.
  fn lay_out(&mut self, peek: &Peek, window: &Window) -> Option<Laid> {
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
        self.m.forget(Key::new("peek:").join(&peek.app));
      }
      self.m.forget("peek");
      (self.peeks.open, self.peeks.full) = (false, None);
    }
    let kept = |id: &isize| peeks.iter().any(|p| p.windows.iter().any(|(w, _)| w == id));
    self.peeks.lives.retain(|id, _| kept(id));
    if peeks.is_empty() {
      self.peeks.faces.clear();
    }
    self.peeks.all = peeks;
    drawn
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
        self.m.forget(key);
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
    let origin = point(
      is.center().x - laid.size.width / 2.0,
      is.bottom() - laid.size.height,
    );
    // From the clip's corner.
    let corner = is.origin.map(|v| px(f32::from(v).floor()));
    let on_it = |b: Bounds<Pixels>| (origin - corner + b.origin).map(f32::from);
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
      let el = self.card(*id, title, (*card, bare), &peek.app, t, cx);
      let at = on_it(card.at);
      let el = placed(at.x, at.y, scale, el);
      let el = layer(div().absolute().inset_0().child(el)).opacity(came);
      inside.push(el.offset(0.0, (1.0 - came) * 6.0).into_any_element());
      // It doesn't grow with the panel as that opens, so it comes once most of
      // it is there. Until then its place is empty.
      let lit = smooth(0.4, 0.85, there.min(1.0)) * came * smooth(0.15, 0.9, here);
      let place = self.physical(Bounds::new(origin + card.picture.origin, card.picture.size));
      let clip = self.physical(is);
      if let Some(Some(live)) = self.peeks.lives.get_mut(id) {
        match cut(place, clip) {
          Some((place, part)) => live.place(place, part, lit),
          None => live.place(place, Bounds::default(), 0.0),
        }
      }
    }
    if let Some(name) = laid.name {
      let words = div()
        .w(name.size.width)
        .h(name.size.height)
        .px(px(4.))
        .flex()
        .items_center()
        .child(div().min_w_0().truncate().child(peek.name.clone()))
        .text_size(px(SMALL))
        .text_color(t.dim);
      let at = on_it(name);
      inside.push(placed(at.x, at.y, scale, words));
    }
    if let Some(strip) = laid.strip {
      let place = format!("plays:{}", peek.app);
      let wide = f32::from(strip.size.width);
      let at = on_it(strip);
      if let Some(el) = self.strip(&place, None, peek.plays.clone(), wide, t, cx) {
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
    app: &str,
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
    let known = self.state.read(cx).known.get(app);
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
      .children(self.keys(id, &key, t, cx))
      .on_click(cx.listener(move |v, _, _, cx| {
        v.peeks.shut(None);
        Self::aside(cx, move || sys::forward(id));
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
    window: isize,
    around: &str,
    t: &Theme,
    cx: &Context<Self>,
  ) -> Option<AnyElement> {
    let all = self.state.read(cx).buttons.get(&window)?.clone();
    let all = all.into_iter().filter(|(b, _)| !b.is_hidden());
    let each = all.map(|(button, picture)| self.app_key(window, around, &button, picture, t, cx));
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
    let face = div()
      .relative()
      .size(px(16.))
      .children(drawn.collect::<Vec<_>>());
    self.peeks.faces.insert(key.clone(), faces);
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .size(px(KEY))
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
        if !can {
          return;
        }
        v.state.read(cx).press_button(window, id);
        if dismisses {
          v.peeks.shut(None);
          cx.notify();
        }
      }));
    interactive_in(around, &key, el, cx).into_any_element()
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

#[cfg(test)]
mod tests {
  use super::*;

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
