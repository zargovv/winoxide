//! Alt+Tab: which keys are for it, in which order the windows come, and where
//! each is in the grid. Nothing here asks the system anything.

use gpui::{Bounds, Size, point, size};

use crate::model::Seen;

/// What the keys ask for while Alt is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
  /// The next window, or `back` to the one before.
  Next { back: bool },
  /// So many to the right, and so many down.
  Go(i32, i32),
  /// Alt came up: this one.
  Take,
  /// Never mind.
  Leave,
  /// Close this one.
  Shut,
}

/// What becomes of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
  /// It isn't for us.
  Pass,
  /// Nobody else gets it.
  Eat(Option<Turn>),
  /// Alt came up.
  Up,
}

/// What else is down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
  pub alt: bool,
  pub shift: bool,
  /// Ctrl or the Windows key: that is another shortcut.
  pub other: bool,
}

const TAB: u16 = 0x09;
const ESCAPE: u16 = 0x1B;
const DELETE: u16 = 0x2E;
const ARROWS: [(u16, (i32, i32)); 4] = [
  (0x25, (-1, 0)),
  (0x26, (0, -1)),
  (0x27, (1, 0)),
  (0x28, (0, 1)),
];
/// Alt, Shift, Ctrl and the Windows key, also by their sides.
const ALT: [u16; 3] = [0x12, 0xA4, 0xA5];
const MODIFIERS: [u16; 8] = [0x10, 0x11, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3];

/// Follows the keys.
#[derive(Debug, Default)]
pub struct Keys {
  pub open: bool,
  /// Those that went down for us: they come up for us too.
  eaten: Vec<u16>,
}

impl Keys {
  /// A key went down, or `up`. `free` says whether a new Alt+Tab is for us.
  pub fn key(&mut self, key: u16, up: bool, held: Held, free: impl FnOnce() -> bool) -> Heard {
    if up {
      if let Some(at) = self.eaten.iter().position(|k| *k == key) {
        self.eaten.remove(at);
        return Heard::Eat(None);
      }
      if self.open && ALT.contains(&key) {
        self.open = false;
        return Heard::Up;
      }
      return Heard::Pass;
    }
    if !self.open {
      if key != TAB || !held.alt || held.other || !free() {
        return Heard::Pass;
      }
      self.open = true;
    }
    if ALT.contains(&key) || MODIFIERS.contains(&key) {
      return Heard::Pass;
    }
    if !self.eaten.contains(&key) {
      self.eaten.push(key);
    }
    let arrow = ARROWS.iter().find(|(k, _)| *k == key);
    Heard::Eat(match key {
      TAB => Some(Turn::Next { back: held.shift }),
      ESCAPE => {
        self.open = false;
        Some(Turn::Leave)
      }
      DELETE => Some(Turn::Shut),
      _ => arrow.map(|(_, (x, y))| Turn::Go(*x, *y)),
    })
  }
}

/// The windows in the order they were used, the last one first. Minimized ones
/// keep their place, which Windows' own order of them doesn't tell.
#[derive(Default)]
pub struct Recent(Vec<isize>);

impl Recent {
  pub fn note(&mut self, seen: &Seen) {
    self.0.retain(|id| seen.windows.iter().any(|w| w.id == *id));
    for w in &seen.windows {
      if !self.0.contains(&w.id) {
        self.0.push(w.id);
      }
    }
    if let Some(at) = seen
      .front
      .and_then(|f| self.0.iter().position(|id| *id == f))
    {
      let front = self.0.remove(at);
      self.0.insert(0, front);
    }
  }

  #[must_use]
  pub fn all(&self) -> &[isize] {
    &self.0
  }
}

/// A window's place, and its picture's. From the panel's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
  pub at: Bounds<f32>,
  pub picture: Bounds<f32>,
}

/// A picture is so tall, and its card so wide at least and at most.
const TALL: f32 = 150.0;
const LEAST: f32 = 168.0;
const MOST: f32 = 272.0;
/// Over a picture, around it, around all of them, and between two.
pub const HEAD: f32 = 32.0;
pub const INSET: f32 = 9.0;
const AROUND: f32 = 12.0;
const BETWEEN: f32 = 4.0;
/// They shrink by this until they fit, but no further than that.
const STEP: f32 = 0.94;
const SMALLEST: f32 = 0.4;

/// Puts windows of these shapes (width by height) in rows that fit into
/// `most`, as large as that goes, and says how large the panel is.
#[must_use]
pub fn grid(shapes: &[f32], most: Size<f32>) -> (Vec<Cell>, Size<f32>) {
  let mut scale = 1.0;
  loop {
    let (cells, all) = sized(shapes, most.width, scale);
    if all.height <= most.height || scale * STEP < SMALLEST {
      return (cells, all);
    }
    scale *= STEP;
  }
}

fn sized(shapes: &[f32], most: f32, scale: f32) -> (Vec<Cell>, Size<f32>) {
  let tall = TALL * scale;
  let high = tall + HEAD + INSET * 2.0;
  let room = |shape: f32| (tall * shape).clamp(LEAST * scale, MOST * scale);
  let mut rows: Vec<(f32, Vec<f32>)> = Vec::new();
  for shape in shapes {
    let wide = room(*shape) + INSET * 2.0;
    match rows.last_mut() {
      Some((all, row)) if *all + BETWEEN + wide <= most - AROUND * 2.0 => {
        *all += BETWEEN + wide;
        row.push(*shape);
      }
      _ => rows.push((wide, vec![*shape])),
    }
  }
  let widest = rows.iter().map(|(all, _)| *all).fold(0.0, f32::max);
  let mut cells = Vec::with_capacity(shapes.len());
  let mut top = AROUND;
  for (all, row) in &rows {
    let mut left = AROUND + (widest - all) / 2.0;
    for shape in row {
      let room = room(*shape);
      let w = (tall * shape).min(room);
      let picture = size(w, (w / shape).min(tall));
      let at = Bounds::new(point(left, top), size(room + INSET * 2.0, high));
      let from = point(
        left + INSET + (room - picture.width) / 2.0,
        top + INSET + HEAD + (tall - picture.height) / 2.0,
      );
      cells.push(Cell {
        at,
        picture: Bounds::new(from, picture),
      });
      left += at.size.width + BETWEEN;
    }
    top += high + BETWEEN;
  }
  (cells, size(widest + AROUND * 2.0, top - BETWEEN + AROUND))
}

/// Where an arrow leads from the one at `at`: along the rows around their
/// ends, and to the closest one above or below.
#[must_use]
pub fn go(cells: &[Bounds<f32>], at: usize, (x, y): (i32, i32)) -> usize {
  let Some(from) = cells.get(at) else { return 0 };
  if y == 0 {
    return (at as i32 + x).rem_euclid(cells.len() as i32) as usize;
  }
  let way = y as f32;
  let beyond = cells.iter().enumerate().filter_map(|(i, b)| {
    let down = (b.origin.y - from.origin.y) * way;
    let aside = (b.center().x - from.center().x).abs();
    (down > 1.0).then_some((i, down, aside))
  });
  let next = beyond.min_by(|a, b| (a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2)));
  next.map_or(at, |(i, ..)| i)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::Win;

  const ALT_DOWN: Held = Held {
    alt: true,
    shift: false,
    other: false,
  };

  #[test]
  fn alt_and_tab_are_for_us_until_alt_comes_up() {
    let mut keys = Keys::default();
    let next = Heard::Eat(Some(Turn::Next { back: false }));
    assert_eq!(keys.key(TAB, false, Held::default(), || true), Heard::Pass);
    assert_eq!(keys.key(TAB, false, ALT_DOWN, || false), Heard::Pass);
    let ctrl = Held {
      other: true,
      ..ALT_DOWN
    };
    assert_eq!(keys.key(TAB, false, ctrl, || true), Heard::Pass);
    assert_eq!(keys.key(TAB, false, ALT_DOWN, || true), next);
    assert_eq!(keys.key(TAB, true, ALT_DOWN, || true), Heard::Eat(None));
    let shift = Held {
      shift: true,
      ..ALT_DOWN
    };
    assert_eq!(keys.key(0xA0, false, shift, || true), Heard::Pass);
    let back = Heard::Eat(Some(Turn::Next { back: true }));
    assert_eq!(keys.key(TAB, false, shift, || true), back);
    let down = Heard::Eat(Some(Turn::Go(0, 1)));
    assert_eq!(keys.key(0x28, false, ALT_DOWN, || true), down);
    assert_eq!(keys.key(0x51, false, ALT_DOWN, || true), Heard::Eat(None));
    assert_eq!(keys.key(0xA4, true, Held::default(), || true), Heard::Up);
    assert_eq!(
      keys.key(TAB, true, Held::default(), || true),
      Heard::Eat(None)
    );
    assert_eq!(keys.key(0xA4, true, Held::default(), || true), Heard::Pass);
  }

  #[test]
  fn escape_ends_it_and_alt_is_nobodys_then() {
    let mut keys = Keys::default();
    keys.key(TAB, false, ALT_DOWN, || true);
    let leave = Heard::Eat(Some(Turn::Leave));
    assert_eq!(keys.key(ESCAPE, false, ALT_DOWN, || true), leave);
    assert_eq!(keys.key(ESCAPE, true, ALT_DOWN, || true), Heard::Eat(None));
    assert_eq!(keys.key(ESCAPE, false, ALT_DOWN, || true), Heard::Pass);
    assert_eq!(keys.key(0xA4, true, Held::default(), || true), Heard::Pass);
  }

  #[test]
  fn the_last_used_comes_first() {
    let win = |id| Win {
      id,
      app: String::new(),
      program: String::new(),
      title: String::new(),
      screen: 0,
      rect: Bounds::default(),
      minimized: false,
      maximized: false,
      wants: false,
    };
    let seen = |ids: &[isize], front| Seen {
      windows: ids.iter().copied().map(win).collect(),
      front,
      ..Seen::default()
    };
    let mut recent = Recent::default();
    recent.note(&seen(&[3, 1, 2], Some(3)));
    recent.note(&seen(&[2, 3, 1], Some(2)));
    assert_eq!(recent.all(), [2, 3, 1]);
    // Minimized, it goes to the end for Windows, but not for the user.
    recent.note(&seen(&[3, 1, 2, 4], Some(3)));
    assert_eq!(recent.all(), [3, 2, 1, 4]);
    recent.note(&seen(&[1, 4], None));
    assert_eq!(recent.all(), [1, 4]);
    let mut full = Seen {
      filled: Some(0),
      ..seen(&[3, 1], Some(3))
    };
    assert!(full.plays());
    full.windows[0].maximized = true;
    assert!(!full.plays(), "it only is as large as the screen");
    full.front = Some(9);
    assert!(!full.plays(), "it isn't the user's");
  }

  #[test]
  fn they_fit_and_keep_their_shapes() {
    let most = size(1700.0, 900.0);
    for n in [1, 3, 9, 30] {
      let shapes: Vec<f32> = (0..n).map(|i| [1.78, 0.6, 1.2][i % 3]).collect();
      let (cells, all) = grid(&shapes, most);
      assert_eq!(cells.len(), n);
      assert!(
        all.width <= most.width && all.height <= most.height,
        "{n}: {all:?}"
      );
      for (cell, shape) in cells.iter().zip(&shapes) {
        let is = cell.picture.size.width / cell.picture.size.height;
        assert!((is - shape).abs() < 0.01);
        assert!(cell.picture.left() >= cell.at.left() && cell.picture.bottom() <= cell.at.bottom());
        assert!(cell.at.left() >= 0.0 && cell.at.right() <= all.width);
      }
    }
  }

  #[test]
  fn arrows_go_where_they_point() {
    let (cells, _) = grid(&[1.78; 7], size(900.0, 2000.0));
    let cells: Vec<_> = cells.iter().map(|c| c.at).collect();
    let row = cells.iter().filter(|c| c.top() <= cells[0].top()).count();
    assert!(row > 1 && row < 7);
    assert_eq!(go(&cells, 0, (0, 1)), row);
    assert_eq!(go(&cells, row, (0, -1)), 0);
    assert_eq!(go(&cells, 0, (0, -1)), 0, "nothing is above");
    assert_eq!(go(&cells, 0, (-1, 0)), 6, "around the end");
    assert_eq!(go(&[], 3, (1, 0)), 0);
  }
}
