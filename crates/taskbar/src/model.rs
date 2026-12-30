//! What is on the bar, from what windows there are. Nothing here asks the
//! system anything.

use gpui::{Bounds, Point};

/// A window that belongs on a taskbar.
#[derive(Clone, Debug, PartialEq)]
pub struct Win {
  pub id: isize,
  /// What its app goes by: the id it has for Windows, or else its program.
  pub app: String,
  /// The program's path.
  pub program: String,
  pub title: String,
  /// The index of its monitor.
  pub screen: usize,
  /// Where it is, in physical pixels.
  pub rect: Bounds<f32>,
  pub minimized: bool,
  pub maximized: bool,
  /// It asked for attention and wasn't looked at since.
  pub wants: bool,
}

/// The windows there are, the frontmost first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
  pub windows: Vec<Win>,
  /// The one in front. Menus of ours don't count.
  pub front: Option<isize>,
  /// A menu or panel of ours is in front of it.
  pub ours: bool,
  /// Start or the search is open.
  pub start: bool,
  /// The user is moving or resizing a window.
  pub moving: bool,
  pub filled: Filled,
}

/// The monitors that something fills, such as a game or a video.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filled {
  /// The one the window in front fills.
  pub front: Option<usize>,
  /// All of them: a video goes on while the user works on another screen.
  pub all: Vec<usize>,
}

/// A window, as far as it matters for that.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
  pub screen: usize,
  pub fills: bool,
  /// It stays over the others, also while they are used.
  pub on_top: bool,
}

impl Filled {
  /// `layers` are the windows from the front. A screen is filled if nothing
  /// is over what fills it but what always is.
  pub fn of(front: Option<usize>, layers: impl IntoIterator<Item = Layer>) -> Self {
    let mut seen: Vec<usize> = Vec::new();
    let mut all: Vec<usize> = front.into_iter().collect();
    for l in layers {
      if seen.contains(&l.screen) || l.on_top && !l.fills {
        continue;
      }
      seen.push(l.screen);
      if l.fills && !all.contains(&l.screen) {
        all.push(l.screen);
      }
    }
    Self { front, all }
  }

  #[must_use]
  pub fn has(&self, screen: usize) -> bool {
    self.all.contains(&screen)
  }
}

/// An app that stays on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
  pub app: String,
  pub program: String,
}

/// An app on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
  pub app: String,
  pub program: String,
  pub pinned: bool,
  /// Its windows on this screen, in the order they were opened.
  pub here: Vec<isize>,
  /// And on others, the frontmost first.
  pub elsewhere: Vec<isize>,
  pub front: bool,
  pub wants: bool,
}

/// Remembers in which order things turned up, so that nothing on the bar
/// moves because a window came forward.
#[derive(Default)]
pub struct Order {
  apps: Vec<String>,
  windows: Vec<isize>,
}

impl Order {
  pub fn note(&mut self, seen: &Seen) {
    // New ones at once, at the start: the hindmost was there first.
    self
      .windows
      .retain(|id| seen.windows.iter().any(|w| w.id == *id));
    self
      .apps
      .retain(|app| seen.windows.iter().any(|w| w.app == *app));
    for w in seen.windows.iter().rev() {
      if !self.windows.contains(&w.id) {
        self.windows.push(w.id);
      }
      if !self.apps.contains(&w.app) {
        self.apps.push(w.app.clone());
      }
    }
  }
}

/// Puts an app before another of its kind, or last: pins stay with the pins,
/// and what is only open with the rest. Whether that changed anything.
pub fn arrange(pins: &mut Vec<Pin>, order: &mut Order, app: &str, before: Option<&str>) -> bool {
  fn put<T: Clone + PartialEq>(
    all: &mut Vec<T>,
    name: impl Fn(&T) -> &str,
    app: &str,
    before: Option<&str>,
  ) -> bool {
    let Some(from) = all.iter().position(|a| name(a) == app) else {
      return false;
    };
    let was = all.clone();
    let it = all.remove(from);
    let to = before.and_then(|b| all.iter().position(|a| name(a) == b));
    all.insert(to.unwrap_or(all.len()), it);
    *all != was
  }
  put(pins, |p| &p.app, app, before)
    || pins.iter().all(|p| p.app != app) && put(&mut order.apps, |a| a, app, before)
}

/// What the bar of a screen shows: the pins, then what else has windows
/// there. Without a screen, windows count wherever they are.
#[must_use]
pub fn entries(seen: &Seen, pins: &[Pin], order: &Order, screen: Option<usize>) -> Vec<Entry> {
  let there = |w: &Win| screen.is_none_or(|s| w.screen == s);
  let on = |app: &str, program: &str, pinned: bool| {
    let all = || seen.windows.iter().filter(|w| w.app == app);
    let mut here: Vec<isize> = all().filter(|w| there(w)).map(|w| w.id).collect();
    here.sort_by_key(|id| order.windows.iter().position(|o| o == id));
    Entry {
      app: app.into(),
      program: program.into(),
      pinned,
      front: here.iter().any(|id| seen.front == Some(*id)),
      wants: all().any(|w| w.wants && there(w)),
      here,
      elsewhere: all().filter(|w| !there(w)).map(|w| w.id).collect(),
    }
  };
  let pinned = pins.iter().map(|p| on(&p.app, &p.program, true));
  let others = order
    .apps
    .iter()
    .filter(|app| pins.iter().all(|p| p.app != **app))
    .filter_map(|app| {
      let w = seen.windows.iter().find(|w| w.app == *app)?;
      Some(on(app, &w.program, false))
    })
    .filter(|e| !e.here.is_empty());
  pinned.chain(others).collect()
}

/// The windows that went down to the bar, or came back up from it, with their
/// apps. True is down. Those that are new or gone did neither.
#[must_use]
pub fn swung(before: &Seen, now: &Seen) -> Vec<(isize, String, bool)> {
  let turned = now.windows.iter().filter_map(|w| {
    let was = before.windows.iter().find(|b| b.id == w.id)?;
    (was.minimized != w.minimized).then(|| (w.id, w.app.clone(), w.minimized))
  });
  turned.collect()
}

/// A window, and its app.
type Of = (isize, String);

/// The window that got the focus, and the one that had it until then. Coming up
/// from the bar or going down to it has its own motion, and two windows of one
/// app are one icon: only what came forward counts.
#[must_use]
pub fn focused(before: &Seen, now: &Seen) -> (Option<Of>, Option<Of>) {
  let Some(front) = now.front.filter(|f| before.front != Some(*f)) else {
    return (None, None);
  };
  let find = |id: isize| now.windows.iter().find(|w| w.id == id);
  let down = |id: isize| before.windows.iter().any(|w| w.id == id && w.minimized);
  let of = |w: &Win| (w.id, w.app.clone());
  let came = find(front).filter(|_| !down(front));
  let left = before.front.and_then(find).filter(|w| !w.minimized);
  let left = left.filter(|l| find(front).is_some_and(|c| c.app != l.app));
  (came.map(of), left.map(of))
}

/// What a click on an app does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
  Start,
  Forward(isize),
  Minimize(isize),
  /// There are several: the user says which.
  Ask,
}

#[must_use]
pub fn click(entry: &Entry, seen: &Seen) -> Click {
  match (entry.here.as_slice(), entry.elsewhere.first()) {
    ([], None) => Click::Start,
    ([], Some(there)) => Click::Forward(*there),
    ([only], _) if seen.front == Some(*only) => Click::Minimize(*only),
    ([only], _) => Click::Forward(*only),
    _ => Click::Ask,
  }
}

/// What the Windows key with an app's number does. Of several windows it goes
/// through all of them, as nothing is there to choose with.
#[must_use]
pub fn press(entry: &Entry, seen: &Seen) -> Click {
  let all = || entry.here.iter().chain(&entry.elsewhere);
  let there = seen.windows.iter().map(|w| w.id);
  let mut there = there.filter(|id| all().any(|w| w == id));
  match (all().count(), seen.front.filter(|f| all().any(|w| w == f))) {
    (0, _) => Click::Start,
    (1, Some(front)) => Click::Minimize(front),
    // The one that was in front longest ago.
    (_, Some(_)) => there.next_back().map_or(Click::Start, Click::Forward),
    (_, None) => there.next().map_or(Click::Start, Click::Forward),
  }
}

/// Whether a window lies over a part of the screen. Neighbors that only
/// touch it don't.
#[must_use]
pub fn covered(seen: &Seen, part: Bounds<f32>) -> bool {
  const TOUCH: f32 = 2.0;
  seen.windows.iter().filter(|w| !w.minimized).any(|w| {
    let over = w.rect.intersect(&part);
    over.size.width > TOUCH && over.size.height > TOUCH
  })
}

/// Whether a window covers its screen to the last pixel.
#[must_use]
pub fn covers(window: Bounds<f32>, screen: Bounds<f32>) -> bool {
  window.left() <= screen.left()
    && window.top() <= screen.top()
    && window.right() >= screen.right()
    && window.bottom() >= screen.bottom()
}

/// Whether a window reaches from edge to edge one way, and leaves the same at
/// both sides the other way: a game in 4:3 on a wide screen, with nothing or
/// black beside it. Only for windows without a frame.
#[must_use]
pub fn spans(window: Bounds<f32>, screen: Bounds<f32>) -> bool {
  /// Rounding, when what is left can't be halved.
  const OFF: f32 = 2.0;
  /// 4:3 on the widest screens there are, 32:9, is a little more than this.
  const LEAST: f32 = 0.35;
  let (sides, ends) = (
    [
      window.left() - screen.left(),
      screen.right() - window.right(),
    ],
    [
      window.top() - screen.top(),
      screen.bottom() - window.bottom(),
    ],
  );
  let reaches = |[a, b]: [f32; 2]| a <= 0.0 && b <= 0.0;
  let centered = |[a, b]: [f32; 2]| a > 0.0 && b > 0.0 && (a - b).abs() <= OFF;
  let large = |is: f32, all: f32| is >= all * LEAST;
  reaches(ends) && centered(sides) && large(window.size.width, screen.size.width)
    || reaches(sides) && centered(ends) && large(window.size.height, screen.size.height)
}

/// Whether there is a maximized window on a screen.
#[must_use]
pub fn maximized(seen: &Seen, screen: usize) -> bool {
  let mut there = seen.windows.iter().filter(|w| w.screen == screen);
  there.any(|w| w.maximized && !w.minimized)
}

/// Which monitor a rectangle is on: the one that has its middle.
#[must_use]
pub fn screen_of(rect: Bounds<f32>, screens: &[Bounds<f32>]) -> Option<usize> {
  let middle = Point {
    x: rect.origin.x + rect.size.width / 2.0,
    y: rect.origin.y + rect.size.height / 2.0,
  };
  screens.iter().position(|s| s.contains(&middle))
}

/// The pins as they are kept: a line each, the app and its program.
#[must_use]
pub fn write_pins(pins: &[Pin]) -> String {
  let lines = pins.iter().map(|p| format!("{}\t{}\n", p.app, p.program));
  lines.collect()
}

#[must_use]
pub fn read_pins(text: &str) -> Vec<Pin> {
  let mut pins: Vec<Pin> = Vec::new();
  for (app, program) in text.lines().filter_map(|l| l.split_once('\t')) {
    if !app.is_empty() && pins.iter().all(|p| p.app != app) {
      pins.push(Pin {
        app: app.into(),
        program: program.into(),
      });
    }
  }
  pins
}

/// Something that is shown, or still on its way out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
  pub entry: Entry,
  pub gone: bool,
}

/// Takes over what there is now. What went stays, next to what it was next
/// to, until it has folded away.
pub fn follow(shown: &mut Vec<Shown>, now: Vec<Entry>) {
  let mut next: Vec<Shown> = now
    .into_iter()
    .map(|entry| Shown { entry, gone: false })
    .collect();
  let mut before: Option<String> = None;
  for old in shown.drain(..) {
    let app = old.entry.app.clone();
    if next.iter().all(|s| s.entry.app != app) {
      let after = before
        .as_ref()
        .and_then(|b| next.iter().position(|s| s.entry.app == *b));
      next.insert(after.map_or(0, |i| i + 1), Shown { gone: true, ..old });
    }
    before = Some(app);
  }
  *shown = next;
}

#[cfg(test)]
mod tests {
  use gpui::{point, size};

  use super::*;

  fn win(id: isize, app: &str, screen: usize) -> Win {
    Win {
      id,
      app: app.into(),
      program: format!("{app}.exe"),
      title: String::new(),
      screen,
      rect: Bounds::new(point(0.0, 0.0), size(800.0, 600.0)),
      minimized: false,
      maximized: false,
      wants: false,
    }
  }

  #[test]
  fn a_number_goes_through_an_apps_windows() {
    let entry = |here: &[isize]| Entry {
      app: "a".into(),
      program: String::new(),
      pinned: true,
      here: here.to_vec(),
      elsewhere: Vec::new(),
      front: false,
      wants: false,
    };
    let of = |ids: &[isize]| {
      let app = |id: &isize| win(*id, if *id < 10 { "a" } else { "b" }, 0);
      seen(ids.iter().map(app).collect())
    };
    assert_eq!(press(&entry(&[]), &of(&[10])), Click::Start);
    assert_eq!(press(&entry(&[1]), &of(&[10, 1])), Click::Forward(1));
    assert_eq!(press(&entry(&[1]), &of(&[1, 10])), Click::Minimize(1));
    assert_eq!(press(&entry(&[1, 2]), &of(&[10, 2, 1])), Click::Forward(2));
    // From one to the next, until it is the first one's turn again.
    assert_eq!(press(&entry(&[1, 2]), &of(&[2, 10, 1])), Click::Forward(1));
    assert_eq!(press(&entry(&[1, 2]), &of(&[1, 2, 10])), Click::Forward(2));
  }

  fn seen(windows: Vec<Win>) -> Seen {
    Seen {
      front: windows.first().map(|w| w.id),
      windows,
      ..Seen::default()
    }
  }

  fn pin(app: &str) -> Pin {
    Pin {
      app: app.into(),
      program: String::new(),
    }
  }

  fn apps(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.app.as_str()).collect()
  }

  #[test]
  fn a_video_fills_its_screen_while_another_is_used() {
    let layer = |screen, fills, on_top| Layer {
      screen,
      fills,
      on_top,
    };
    // Work on the first, a video on the second with a small player over it.
    let filled = Filled::of(
      None,
      [
        layer(0, false, false),
        layer(1, false, true),
        layer(1, true, false),
        layer(0, true, false),
      ],
    );
    assert_eq!(filled.all, [1], "under a window, one doesn't count");
    assert!(filled.has(1) && !filled.has(0));
    // A game in front, though it isn't among the windows on the bar.
    assert_eq!(Filled::of(Some(0), []).all, [0]);
  }

  #[test]
  fn a_game_in_4_to_3_has_its_screen() {
    let at = |x: f32, y: f32, w: f32, h: f32| Bounds::new(point(x, y), size(w, h));
    let wide = at(1920.0, 0.0, 1920.0, 1080.0);
    // The screen was switched to its shape, before and after its window was.
    let switched = at(0.0, 0.0, 1280.0, 960.0);
    assert!(covers(switched, switched));
    assert!(covers(at(0.0, 0.0, 1920.0, 1080.0), switched));
    // Or it is in the middle: 1440 of 1920, and an odd rest on another.
    assert!(!covers(at(2160.0, 0.0, 1440.0, 1080.0), wide));
    assert!(spans(at(2160.0, 0.0, 1440.0, 1080.0), wide));
    let odd = at(0.0, 0.0, 1366.0, 768.0);
    assert!(spans(at(171.0, 0.0, 1024.0, 768.0), odd));
    let widest = at(0.0, 0.0, 5120.0, 1440.0);
    assert!(spans(at(1600.0, 0.0, 1920.0, 1440.0), widest));
    // Black above and below.
    assert!(spans(at(1920.0, 138.0, 1920.0, 804.0), wide));
    // Something else: at one side, not up to the edge, or only a strip.
    assert!(!spans(at(1920.0, 0.0, 960.0, 1080.0), wide));
    assert!(!spans(at(2160.0, 40.0, 1440.0, 1000.0), wide));
    assert!(!spans(at(2160.0, 0.0, 1440.0, 1032.0), wide));
    assert!(!spans(at(2680.0, 0.0, 400.0, 1080.0), wide));
  }

  #[test]
  fn nothing_moves_when_a_window_comes_forward() {
    let mut order = Order::default();
    let first = seen(vec![win(2, "b", 0), win(1, "a", 0)]);
    order.note(&first);
    assert_eq!(apps(&entries(&first, &[], &order, Some(0))), ["a", "b"]);
    let turned = seen(vec![win(1, "a", 0), win(2, "b", 0), win(3, "a", 0)]);
    order.note(&turned);
    let now = entries(&turned, &[], &order, Some(0));
    assert_eq!(apps(&now), ["a", "b"]);
    assert_eq!(now[0].here, [1, 3], "in the order they were opened");
    assert!(now[0].front && !now[1].front);
  }

  #[test]
  fn apps_are_put_where_they_are_dragged() {
    let mut order = Order::default();
    let there = seen(vec![win(2, "y", 0), win(1, "x", 0)]);
    order.note(&there);
    let mut pins = vec![pin("a"), pin("b"), pin("c")];
    assert!(arrange(&mut pins, &mut order, "c", Some("a")));
    assert!(
      !arrange(&mut pins, &mut order, "c", Some("a")),
      "it is there"
    );
    assert!(arrange(&mut pins, &mut order, "y", Some("x")));
    let all = entries(&there, &pins, &order, Some(0));
    assert_eq!(apps(&all), ["c", "a", "b", "y", "x"]);
    assert!(arrange(&mut pins, &mut order, "c", None));
    assert_eq!(
      apps(&entries(&there, &pins, &order, Some(0)))[2],
      "c",
      "last of the pins"
    );
  }

  #[test]
  fn each_screen_has_its_own_windows_and_all_pins() {
    let mut order = Order::default();
    let there = seen(vec![win(1, "a", 1), win(2, "b", 0)]);
    order.note(&there);
    let pins = [pin("a"), pin("c")];
    let left = entries(&there, &pins, &order, Some(0));
    assert_eq!(apps(&left), ["a", "c", "b"]);
    assert_eq!((left[0].here.len(), left[0].elsewhere.len()), (0, 1));
    assert!(!left[0].front, "it is in front on the other screen");
    assert_eq!(apps(&entries(&there, &pins, &order, Some(1))), ["a", "c"]);
    // Or every bar has all of them.
    let all = entries(&there, &pins, &order, None);
    assert_eq!(apps(&all), ["a", "c", "b"]);
    assert!(all[0].front && all[0].elsewhere.is_empty());
    assert_eq!(click(&all[0], &there), Click::Minimize(1));
  }

  #[test]
  fn an_icon_swings_with_the_windows_that_went_down_or_came_back() {
    let down = |id, app| Win {
      minimized: true,
      ..win(id, app, 0)
    };
    let before = seen(vec![win(1, "a", 0), down(2, "b"), win(3, "c", 0)]);
    let now = seen(vec![
      down(1, "a"),
      win(2, "b", 0),
      win(3, "c", 0),
      down(4, "d"),
    ]);
    let turned = swung(&before, &now);
    assert_eq!(turned, [(1, "a".into(), true), (2, "b".into(), false)]);
    assert_eq!(swung(&now, &now), []);
  }

  #[test]
  fn an_icon_steps_forward_with_the_focus() {
    let front = |id| Seen {
      front: Some(id),
      ..seen(vec![win(1, "a", 0), win(2, "b", 0), win(3, "b", 0)])
    };
    let of = |id, app: &str| Some((id, app.to_string()));
    assert_eq!(focused(&front(1), &front(2)), (of(2, "b"), of(1, "a")));
    assert_eq!(
      focused(&front(2), &front(3)),
      (of(3, "b"), None),
      "one icon"
    );
    assert_eq!(focused(&front(2), &front(2)), (None, None));
    // It came up from the bar, which has its own motion.
    let mut low = front(1);
    low.windows[1].minimized = true;
    assert_eq!(focused(&low, &front(2)), (None, of(1, "a")));
    let nothing = Seen {
      front: None,
      ..front(1)
    };
    assert_eq!(focused(&front(1), &nothing), (None, None));
  }

  #[test]
  fn a_click_does_what_is_left_to_do() {
    let there = seen(vec![
      win(1, "a", 0),
      win(2, "b", 0),
      win(3, "b", 0),
      win(4, "c", 1),
    ]);
    let mut order = Order::default();
    order.note(&there);
    let pins = [pin("a"), pin("b"), pin("c"), pin("d")];
    let all = entries(&there, &pins, &order, Some(0));
    let does: Vec<Click> = all.iter().map(|e| click(e, &there)).collect();
    let want = [
      Click::Minimize(1),
      Click::Ask,
      Click::Forward(4),
      Click::Start,
    ];
    assert_eq!(does, want);
  }

  #[test]
  fn only_what_lies_over_it_covers_the_bar() {
    let part = Bounds::new(point(500.0, 1020.0), size(400.0, 60.0));
    let mut there = seen(vec![win(1, "a", 0)]);
    assert!(!covered(&there, part), "it ends above");
    there.windows[0].rect.size.height = 1021.0;
    assert!(!covered(&there, part), "it just touches");
    there.windows[0].rect.size.height = 1080.0;
    assert!(covered(&there, part));
    there.windows[0].minimized = true;
    assert!(!covered(&there, part));
  }

  #[test]
  fn what_goes_stays_in_its_place_until_it_is_gone() {
    let entry = |app: &str| Entry {
      app: app.into(),
      program: String::new(),
      pinned: false,
      here: vec![1],
      elsewhere: Vec::new(),
      front: false,
      wants: false,
    };
    let list = |apps: &[&str]| apps.iter().map(|a| entry(a)).collect::<Vec<_>>();
    let mut shown = Vec::new();
    follow(&mut shown, list(&["a", "b", "c"]));
    follow(&mut shown, list(&["a", "c", "d"]));
    let now: Vec<(&str, bool)> = shown
      .iter()
      .map(|s| (s.entry.app.as_str(), s.gone))
      .collect();
    let want = [("a", false), ("b", true), ("c", false), ("d", false)];
    assert_eq!(now, want);
    follow(&mut shown, list(&["b"]));
    assert!(
      !shown.iter().any(|s| s.entry.app == "b" && s.gone),
      "it is back"
    );
  }

  #[test]
  fn pins_are_kept_once_each() {
    let pins = vec![pin("a"), pin("b")];
    let text = write_pins(&pins);
    assert_eq!(read_pins(&text), pins);
    assert_eq!(read_pins(&(text.clone() + &text)), pins);
    assert_eq!(read_pins("no tab\n\tno app\n"), []);
  }
}
