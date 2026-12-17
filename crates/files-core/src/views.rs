//! How a folder is shown, and where each of its entries is then.
//!
//! A view belongs to the folder it was chosen in and to all below it, but for
//! those that have their own: chosen for the pictures, it is there in every
//! album, and nowhere else.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};

const FILE: &str = "explorer-views.txt";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
  #[default]
  Details,
  Grid,
  Large,
}

impl View {
  pub const ALL: [Self; 3] = [Self::Details, Self::Grid, Self::Large];

  #[must_use]
  pub fn name(self) -> &'static str {
    ["Details", "Grid", "Large"][self as usize]
  }

  /// The next one, or the one before. None beyond the ends.
  #[must_use]
  pub fn beside(self, by: isize) -> Option<Self> {
    let at = (self as usize).checked_add_signed(by)?;
    Self::ALL.get(at).copied()
  }

  fn called(name: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|v| v.name() == name)
  }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Views(Vec<(PathBuf, View)>);

impl Views {
  fn of(text: &str) -> Self {
    let each = text.lines().filter_map(|line| {
      let (view, path) = line.split_once(' ')?;
      let path = PathBuf::from(path);
      path.is_absolute().then_some((path, View::called(view)?))
    });
    Self(each.collect())
  }

  fn text(&self) -> String {
    let each = self.0.iter().filter_map(|(path, view)| {
      let path = path.to_str().filter(|p| !p.contains(['\n', '\r']))?;
      Some(format!("{} {path}\n", view.name()))
    });
    each.collect()
  }

  fn view(&self, folder: &Path) -> View {
    let own = |at: &Path| self.0.iter().find(|(p, _)| p == at).map(|(_, v)| *v);
    folder.ancestors().find_map(own).unwrap_or_default()
  }

  fn set(&mut self, folder: &Path, view: View) {
    self.0.retain(|(p, _)| p != folder);
    // What it has from above needs no words.
    if self.view(folder) != view {
      self.0.push((folder.into(), view));
    }
  }
}

static VIEWS: Mutex<Option<Views>> = Mutex::new(None);

fn views() -> MutexGuard<'static, Option<Views>> {
  let mut views = VIEWS.lock().unwrap_or_else(PoisonError::into_inner);
  if views.is_none() {
    let text = settings::path(FILE).and_then(|f| fs::read_to_string(f).ok());
    *views = Some(Views::of(&text.unwrap_or_default()));
  }
  views
}

/// How a folder is shown. Only the first time it looks at our own small file.
#[must_use]
pub fn view(folder: &Path) -> View {
  views().as_ref().map(|v| v.view(folder)).unwrap_or_default()
}

pub fn set(folder: &Path, view: View) {
  if let Some(views) = &mut *views() {
    views.set(folder, view);
  }
}

/// Remembers them. May wait for the disk.
///
/// # Errors
/// If they can't be written.
pub fn save() -> io::Result<()> {
  static WRITES: Mutex<()> = Mutex::new(());
  // One after the other, and each what is true then.
  let _one = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
  let text = views().as_ref().map(Views::text).unwrap_or_default();
  settings::write(FILE, &text)
}

/// Where the entries begin, and as much is left on the other side.
pub const SIDE: f32 = 8.0;

/// Where the entries are, from the corner of what is scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
  pub view: View,
  pub columns: usize,
  /// Of a cell.
  pub wide: f32,
  pub tall: f32,
  /// Above the first.
  pub top: f32,
}

impl Layout {
  /// For a list so wide.
  #[must_use]
  pub fn new(view: View, width: f32) -> Self {
    let (least, tall, top) = match view {
      View::Details => (f32::INFINITY, 32.0, 4.0),
      View::Grid => (112.0, 118.0, 8.0),
      View::Large => (184.0, 188.0, 8.0),
    };
    let width = (width - SIDE * 2.0).max(1.0);
    let columns = ((width / least) as usize).max(1);
    Self {
      view,
      columns,
      wide: width / columns as f32,
      tall,
      top,
    }
  }

  /// The corner of one.
  #[must_use]
  pub fn at(&self, i: usize) -> (f32, f32) {
    (
      SIDE + (i % self.columns) as f32 * self.wide,
      self.top + (i / self.columns) as f32 * self.tall,
    )
  }

  #[must_use]
  pub fn height(&self, count: usize) -> f32 {
    // With room below to press on nothing.
    self.top + count.div_ceil(self.columns) as f32 * self.tall + 36.0
  }

  /// Those to be drawn, with a few on either side of what is seen.
  #[must_use]
  pub fn seen(&self, scrolled: f32, view: f32, count: usize) -> Range<usize> {
    // As far as four rows of text.
    let more = (128.0 / self.tall).ceil() as usize;
    let first = ((scrolled.max(0.0) / self.tall) as usize).saturating_sub(more);
    let last = ((scrolled.max(0.0) + view) / self.tall) as usize + more + 1;
    let last = (last * self.columns).min(count);
    (first * self.columns).min(last)..last
  }

  /// What a box between two places touches. Beside its words, a row of the
  /// details is touched too.
  #[must_use]
  pub fn touched(&self, a: (f32, f32), b: (f32, f32), count: usize) -> Vec<usize> {
    let cells = |from: f32, to: f32, start: f32, size: f32, most: usize| {
      let (from, to) = ((from.min(to) - start) / size, (from.max(to) - start) / size);
      let last = (to.ceil().max(0.0) as usize).min(most);
      (from.floor().max(0.0) as usize).min(last)..last
    };
    let columns = match self.view {
      View::Details => 0..1,
      _ => cells(a.0, b.0, SIDE, self.wide, self.columns),
    };
    let rows = cells(a.1, b.1, self.top, self.tall, count.div_ceil(self.columns));
    rows
      .flat_map(|row| columns.clone().map(move |c| row * self.columns + c))
      .filter(|i| *i < count)
      .collect()
  }

  /// How many entries further so many rows are: the same column, or the last
  /// entry where the last row doesn't reach.
  #[must_use]
  pub fn rows(&self, from: Option<usize>, by: isize, count: usize) -> isize {
    let Some(from) = from.filter(|_| self.columns > 1) else {
      return by;
    };
    let row = (from / self.columns) as isize;
    let last = count.saturating_sub(1) / self.columns;
    let to = (row + by).clamp(0, last as isize);
    let to = to as usize * self.columns + from % self.columns;
    to.min(count.saturating_sub(1)) as isize - from as isize
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_view_goes_for_all_below_a_folder() {
    let root = if cfg!(windows) { r"C:\" } else { "/" };
    let pictures = Path::new(root).join("Pictures");
    let album = pictures.join("2026").join("Summer");
    let mut views = Views::default();
    views.set(&pictures, View::Large);
    assert_eq!(views.view(&album), View::Large);
    assert_eq!(views.view(Path::new(root)), View::Details);
    views.set(&album, View::Grid);
    assert_eq!(views.view(&album), View::Grid);
    assert_eq!(Views::of(&views.text()), views);
    // Back to what it has from above, it has none of its own.
    views.set(&album, View::Large);
    assert_eq!(views.0.len(), 1);
    views.set(&pictures, View::Details);
    assert_eq!(views, Views::default());
    assert_eq!(
      Views::of("Nothing /a\nGrid relative\nGrid"),
      Views::default()
    );
  }

  #[test]
  fn details_are_one_below_the_other() {
    let l = Layout::new(View::Details, 800.0);
    assert_eq!((l.columns, l.at(3)), (1, (SIDE, 4.0 + 96.0)));
    assert_eq!(l.rows(Some(2), 5, 4), 5, "the selection stops by itself");
    assert_eq!(l.touched((900.0, 5.0), (950.0, 69.0), 10), [0, 1, 2]);
    assert_eq!(l.touched((0.0, 0.0), (9.0, 1.0), 10), [] as [usize; 0]);
    assert_eq!(l.touched((0.0, 650.0), (9.0, 900.0), 10), [] as [usize; 0]);
  }

  #[test]
  fn a_grid_fills_the_width_and_is_gone_through_by_rows() {
    let l = Layout::new(View::Grid, 4.0 * 112.0 + 40.0);
    assert_eq!(l.columns, 4);
    assert!((l.wide * 4.0 - (4.0 * 112.0 + 24.0)).abs() < 0.01);
    // Ten: two whole rows, and two in the last.
    assert_eq!(l.rows(Some(1), 1, 10), 4);
    assert_eq!(
      l.rows(Some(7), 1, 10),
      2,
      "the last one, as there is none below"
    );
    assert_eq!(l.rows(Some(9), 1, 10), 0);
    assert_eq!(l.rows(Some(2), -1, 10), 0);
    let (x, y) = l.at(5);
    assert_eq!(
      l.touched((x + 2.0, y + 2.0), (x + l.wide + 2.0, y + 9.0), 10),
      [5, 6]
    );
    assert_eq!(l.seen(0.0, 100.0, 10), 0..10);
    assert_eq!(l.seen(5000.0, 100.0, 10), 10..10);
    assert_eq!(Layout::new(View::Large, 0.0).columns, 1);
  }

  #[test]
  fn views_end() {
    assert_eq!(View::Details.beside(1), Some(View::Grid));
    assert_eq!(View::Details.beside(-1), None);
    assert_eq!(View::Large.beside(1), None);
  }
}
