//! An app's windows, shown small above its icon while the pointer rests on it.
//!
//! The panel, the titles and the buttons are the bar's. Each picture is a
//! window of its own that Windows draws the other window into, live
//! ([`crate::sys::Live`]): we never get to see what is in it. It lies over its
//! card, lets the pointer through, and only fades: it can't be moved by parts
//! of a pixel as everything else here, so it isn't moved.

use std::time::Duration;

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, MouseButton,
  ParentElement as _, Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
  div, point, px, size,
};
use lithe::expansion::zoom;
use lithe::platform::desktop;
use lithe::widgets::icon;
use lithe::{Emerge, Key, SpringCfg, hp, interactive, interactive_in, layer, smooth};
use look::Theme;

use crate::bar::{GAP, View};
use crate::draw::{NAME, Piece, SMALL, on, placed};
use crate::plan::{MARGIN, PAD, Plan, whole};
use crate::state::Playing;
use crate::strip::STRIP;
use crate::sys::{self, Live};

/// How long the pointer rests on an icon, on the next one while there is a
/// panel already, and how long that stays without it.
const REST: Duration = Duration::from_millis(400);
const NEXT: Duration = Duration::from_millis(90);
const STAYS: Duration = Duration::from_millis(220);
/// A picture is so tall, or so wide at most.
const TALL: f32 = 120.0;
const WIDE: f32 = 214.0;
/// What a card has at least for its title.
const LEAST: f32 = 132.0;
const HEAD: f32 = 30.0;
/// Around a card's picture, around the cards, and between them.
const INSET: f32 = 8.0;
const AROUND: f32 = 6.0;
const BETWEEN: f32 = 2.0;
/// What plays has so much room at least, and over it the name of its window
/// where there are no cards.
const PLAYS: f32 = 264.0;
const LINE: f32 = 24.0;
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
pub fn cards(shapes: &[f32], most: f32) -> Option<(Vec<Card>, gpui::Size<Pixels>)> {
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
  let card = INSET * 2.0 + HEAD + tall;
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
pub fn lay(shapes: &[f32], plays: bool, most: f32) -> Option<Laid> {
  if !plays {
    let (cards, size) = cards(shapes, most)?;
    return Some(Laid {
      cards,
      name: None,
      strip: None,
      size,
    });
  }
  let some = cards(shapes, most);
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

/// The panel of one app, open or on its way out.
pub struct Peek {
  app: String,
  open: bool,
  windows: Vec<(isize, SharedString)>,
  /// What it plays, and the app or its window in words.
  plays: Option<Playing>,
  name: SharedString,
  /// Where it is, open.
  full: Bounds<Pixels>,
}

/// All of the bar's previews.
#[derive(Default)]
pub struct Peeks {
  all: Vec<Peek>,
  /// What is to be open soon, and what waits for it.
  soon: Option<(Option<String>, gpui::Task<()>)>,
  /// This app's icon was just pressed: it stays shut until the pointer was
  /// elsewhere.
  done: Option<String>,
  /// For the demo: open, wherever the pointer is.
  fixed: Option<String>,
  lives: std::collections::HashMap<isize, Option<Live>>,
}

impl Peeks {
  #[must_use]
  pub fn open(&self) -> Option<&str> {
    let open = self.all.iter().find(|p| p.open);
    open.map(|p| p.app.as_str())
  }

  /// Shuts it, and keeps it shut while the pointer stays.
  pub fn shut(&mut self, app: Option<&str>) {
    self.soon = None;
    self.fixed = None;
    self.done = app.or(self.open()).map(Into::into);
    for p in &mut self.all {
      p.open = false;
    }
  }

  /// All of it at once: the bar itself is going.
  pub fn clear(&mut self) {
    *self = Self::default();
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
    let mut open = self.peeks.all.iter().filter(|p| p.open);
    if let Some(p) = open.find(|p| p.full.dilate(px(PAD + GAP)).contains(&pointer)) {
      return Some(p.app.clone());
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
    if busy || self.peeks.fixed.is_some() {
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
    for p in &mut self.peeks.all {
      p.open = Some(&p.app) == app.as_ref();
    }
    let Some(app) = app else { return };
    if !self.peeks.all.iter().any(|p| p.app == app) {
      self.peeks.all.push(Peek {
        app,
        open: true,
        windows: Vec::new(),
        plays: None,
        name: SharedString::default(),
        full: Bounds::default(),
      });
    }
  }

  /// The previews, and where they are.
  pub(crate) fn previews(
    &mut self,
    p: &Plan,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Vec<(AnyElement, Bounds<Pixels>)> {
    self.follow_pointer(window, cx);
    let mut peeks = std::mem::take(&mut self.peeks.all);
    let mut made = Vec::new();
    peeks.retain_mut(|peek| {
      let drawn = self.preview(peek, p, t, window, cx);
      let there = drawn.is_some();
      made.extend(drawn);
      there
    });
    let kept = |id: &isize| peeks.iter().any(|p| p.windows.iter().any(|(w, _)| w == id));
    self.peeks.lives.retain(|id, _| kept(id));
    self.peeks.all = peeks;
    made
  }

  /// Where the panel and its cards are. None, and it shuts, if they are too
  /// many: a click on the icon has the list.
  fn lay_out(
    &mut self,
    peek: &mut Peek,
    button: Bounds<Pixels>,
    p: &Plan,
    window: &Window,
  ) -> Option<Laid> {
    let owner = desktop::window_id(window);
    let shapes: Vec<f32> = peek
      .windows
      .iter()
      .map(|(id, _)| {
        let lives = &mut self.peeks.lives;
        let live = lives.entry(*id).or_insert_with(|| Live::of(*id, owner?));
        let shape = live.as_ref().and_then(Live::shape);
        shape.unwrap_or(1.6).clamp(0.4, 4.0)
      })
      .collect();
    let scale = self.monitor.scale;
    let screen = f32::from(window.viewport_size().width);
    let Some(laid) = lay(&shapes, peek.plays.is_some(), screen - MARGIN * 2.0) else {
      peek.open = false;
      return None;
    };
    let large = laid.size;
    let x = f32::from(button.center().x - large.width / 2.0);
    let most = screen - f32::from(large.width) - MARGIN;
    let top = f32::from(p.main.top()) - GAP * 2.0 - f32::from(large.height);
    let origin = point(
      px(whole(x.min(most).max(MARGIN), scale)),
      px(whole(top, scale)),
    );
    if peek.open {
      peek.full = Bounds::new(origin, large);
    }
    Some(laid)
  }

  #[expect(clippy::too_many_lines, reason = "one panel, built in order")]
  fn preview(
    &mut self,
    peek: &mut Peek,
    p: &Plan,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Self>,
  ) -> Option<(AnyElement, Bounds<Pixels>)> {
    let mut shown = self.shown.iter().filter(|s| !s.gone);
    let here = shown.find(|s| s.entry.app == peek.app);
    let entry = here.map(|s| s.entry.clone());
    let state = self.state.read(cx);
    let plays = entry.as_ref().and_then(|e| state.playing_in(e));
    let mut here = entry.as_ref().map(|e| e.here.clone()).unwrap_or_default();
    if !state.peek && self.peeks.fixed.is_none() {
      here.clear();
    }
    if here.is_empty() && plays.is_none() {
      // Its last window was closed: what is seen goes.
      peek.open = false;
    } else if peek.open || peek.windows.is_empty() && peek.plays.is_none() {
      let seen = &state.seen.windows;
      let title = |id: &isize| {
        let w = seen.iter().find(|w| w.id == *id)?;
        Some((*id, w.title.clone().into()))
      };
      peek.windows = here.iter().filter_map(title).collect();
      peek.plays = plays;
      if let Some(entry) = &entry {
        peek.name = self.name(entry, cx);
      }
    }
    let key = Key::new("peek:").join(&peek.app);
    let spring = if peek.open {
      SpringCfg::DEFAULT
    } else {
      SpringCfg::SNAPPY
    };
    let there = self.m.spring_from(key, 0.0, on(peek.open), spring);
    if there < 0.005 && !peek.open {
      self.m.forget(key);
      return None;
    }
    let button = self.anchors.get(&format!("app:{}", peek.app))?;
    let laid = self.lay_out(peek, button, p, window)?;
    let scale = self.monitor.scale;
    let full = peek.full;
    let now = Emerge::of(full, button).now(there);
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
    let mut inside = Vec::new();
    for (i, (card, (id, title))) in laid.cards.iter().zip(&peek.windows).enumerate() {
      let wait = 0.025 * i.min(6) as f32 * on(peek.open);
      let came = self
        .m
        .delayed_from(
          key.number(*id as u64),
          0.0,
          on(peek.open),
          SpringCfg::SNAPPY,
          wait,
        )
        .clamp(0.0, 1.0);
      let live = self.peeks.lives.get(id).and_then(Option::as_ref);
      let bare = live.and_then(Live::shape).is_none();
      let el = self.card(*id, title, (*card, bare), &peek.app, t, cx);
      let at = full.origin + card.at.origin;
      let el = placed(f32::from(at.x), f32::from(at.y), scale, el);
      let el = layer(div().absolute().inset_0().child(el)).opacity(came);
      inside.push(el.offset(0.0, (1.0 - came) * 6.0).into_any_element());
      // It can't go along with the rest, so it comes once most of the panel is
      // there. Until then its place is empty, not filled with something else.
      let lit = smooth(0.4, 0.85, there.min(1.0)) * came;
      let place = Bounds::new(full.origin + card.picture.origin, card.picture.size);
      let place = self.physical(place);
      if let Some(Some(live)) = self.peeks.lives.get_mut(id) {
        live.place(place, lit);
      }
    }
    let on_it = |b: Bounds<Pixels>| (full.origin + b.origin).map(f32::from);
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
    let (zoom, about) = zoom(full, now);
    let content = layer(div().absolute().inset_0().children(inside))
      .scale(zoom)
      .origin(about)
      .opacity(seen);
    let body = layer(div().absolute().inset_0().child(piece.paint())).opacity(seen);
    let cover = div()
      .absolute()
      .left(full.left())
      .top(full.top())
      .w(full.size.width)
      .h(full.size.height);
    let cover = if peek.open { cover.occlude() } else { cover };
    let el = div()
      .absolute()
      .inset_0()
      .child(body)
      .child(cover)
      .child(content);
    Some((el.into_any_element(), full))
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
    let (cards, panel) = cards(&shapes, 1900.0).expect("there is room for four");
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
  fn what_plays_is_under_the_cards_or_alone_with_a_name() {
    let plain = lay(&[0.5], false, 1908.0).expect("one fits");
    let plays = lay(&[0.5], true, 1908.0).expect("one fits");
    let strip = plays.strip.expect("something plays");
    assert!(plain.strip.is_none() && plays.name.is_none());
    assert!(strip.top() >= plays.cards[0].at.bottom() && strip.bottom() < plays.size.height);
    let middle = plays.cards[0].at.center().x - plays.size.width / 2.0;
    assert!(middle.abs() < px(0.01), "a narrow card is in the middle");
    let alone = lay(&[], true, 1908.0).expect("it needs no window");
    let (name, strip) = (alone.name.expect("a name"), alone.strip.expect("a strip"));
    assert!(alone.cards.is_empty() && name.bottom() <= strip.top());
    assert!(lay(&[], false, 1908.0).is_none());
    assert!(
      lay(&[1.6; 40], true, 1908.0).is_none(),
      "a click has the list"
    );
  }

  #[test]
  fn many_shrink_to_fit_and_too_many_are_none() {
    for n in 1..30 {
      let Some((cards, panel)) = cards(&vec![1.6; n], 1908.0) else {
        assert!(n > 12, "{n} have to fit");
        continue;
      };
      assert_eq!(cards.len(), n);
      assert!(panel.width <= px(1908.1), "{n}: {:?}", panel.width);
    }
    assert!(cards(&[1.6; 40], 1908.0).is_none());
    assert!(cards(&[], 1908.0).is_none());
  }
}
