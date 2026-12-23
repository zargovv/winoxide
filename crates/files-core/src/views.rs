//! How a folder is shown, and where each of its entries is then.
//!
//! A view belongs to the folder it was chosen in and to all below it, but for
//! those that have their own: chosen for the pictures, it is there in every
//! album, and nowhere else.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use crate::groups::Group;
use crate::order::Sort;
use crate::path::same;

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
}

/// What can be chosen for a folder and those below it.
pub trait Choice: Copy + Default + PartialEq + Send + 'static {
  /// As it is written down.
  fn word(self) -> &'static str;
  fn called(word: &str) -> Option<Self>;
}

impl Choice for View {
  fn word(self) -> &'static str {
    self.name()
  }
  fn called(word: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|v| v.name() == word)
  }
}

impl Choice for Sort {
  fn word(self) -> &'static str {
    Sort::word(self)
  }
  fn called(word: &str) -> Option<Self> {
    Sort::called(word)
  }
}

impl Choice for Group {
  fn word(self) -> &'static str {
    Group::word(self)
  }
  fn called(word: &str) -> Option<Self> {
    Group::called(word)
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Chosen<T>(Vec<(PathBuf, T)>);

impl<T> Default for Chosen<T> {
  fn default() -> Self {
    Self(Vec::new())
  }
}

impl<T: Choice> Chosen<T> {
  fn of(text: &str) -> Self {
    let each = text.lines().filter_map(|line| {
      let (word, path) = line.split_once(' ')?;
      let path = PathBuf::from(path);
      path.is_absolute().then_some((path, T::called(word)?))
    });
    Self(each.collect())
  }

  fn text(&self) -> String {
    let each = self.0.iter().filter_map(|(path, it)| {
      let path = path.to_str().filter(|p| !p.contains(['\n', '\r']))?;
      Some(format!("{} {path}\n", it.word()))
    });
    each.collect()
  }

  fn own(&self, folder: &Path) -> Option<T> {
    let own = self.0.iter().find(|(p, _)| same(p, folder));
    own.map(|(_, v)| *v)
  }

  /// What a folder has, of its own or from above.
  fn get(&self, folder: &Path) -> T {
    folder
      .ancestors()
      .find_map(|at| self.own(at))
      .unwrap_or_default()
  }

  fn set(&mut self, folder: &Path, it: T, below: bool) {
    self.0.retain(|(p, _)| !same(p, folder));
    // What it has anyway needs no words.
    let has = if below {
      self.get(folder)
    } else {
      T::default()
    };
    if has != it {
      self.0.push((folder.into(), it));
    }
  }
}

/// One kind of choice, in its own small file, read the first time it is asked
/// for.
struct Store<T> {
  file: &'static str,
  /// What is chosen for a folder goes for those below it too.
  below: bool,
  all: Mutex<Option<Chosen<T>>>,
  writes: Mutex<()>,
}

impl<T: Choice> Store<T> {
  const fn new(file: &'static str, below: bool) -> Self {
    Self {
      file,
      below,
      all: Mutex::new(None),
      writes: Mutex::new(()),
    }
  }

  fn all(&self) -> MutexGuard<'_, Option<Chosen<T>>> {
    let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
    if all.is_none() {
      let text = settings::path(self.file).and_then(|f| fs::read_to_string(f).ok());
      *all = Some(Chosen::of(&text.unwrap_or_default()));
    }
    all
  }

  fn get(&self, folder: &Path) -> T {
    let all = self.all();
    let all = all.as_ref();
    let it = if self.below {
      all.map(|c| c.get(folder))
    } else {
      all.and_then(|c| c.own(folder))
    };
    it.unwrap_or_default()
  }

  fn set(&self, folder: &Path, it: T) {
    if let Some(all) = &mut *self.all() {
      all.set(folder, it, self.below);
    }
  }

  fn save(&self) -> io::Result<()> {
    // One after the other, and each what is true then.
    let _one = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
    let text = self.all().as_ref().map(Chosen::text).unwrap_or_default();
    settings::write(self.file, &text)
  }
}

static VIEWS: Store<View> = Store::new(FILE, true);
static GROUPS: Store<Group> = Store::new("explorer-groups.txt", true);
/// Only for the folder it was chosen in.
static SORTS: Store<Sort> = Store::new("explorer-sorts.txt", false);

/// How a folder's entries are sorted.
#[must_use]
pub fn sorting(folder: &Path) -> Sort {
  SORTS.get(folder)
}

pub fn set_sorting(folder: &Path, sort: Sort) {
  SORTS.set(folder, sort);
}

/// Remembers how folders are sorted. May wait for the disk.
///
/// # Errors
/// If it can't be written.
pub fn save_sorts() -> io::Result<()> {
  SORTS.save()
}

/// How a folder is shown. Only the first time it looks at our own small file.
#[must_use]
pub fn view(folder: &Path) -> View {
  VIEWS.get(folder)
}

pub fn set(folder: &Path, view: View) {
  VIEWS.set(folder, view);
}

/// Remembers them. May wait for the disk.
///
/// # Errors
/// If they can't be written.
pub fn save() -> io::Result<()> {
  VIEWS.save()
}

/// How a folder's entries are grouped.
#[must_use]
pub fn grouping(folder: &Path) -> Group {
  GROUPS.get(folder)
}

pub fn set_grouping(folder: &Path, group: Group) {
  GROUPS.set(folder, group);
}

/// Remembers how folders are grouped. May wait for the disk.
///
/// # Errors
/// If it can't be written.
pub fn save_groups() -> io::Result<()> {
  GROUPS.save()
}

/// Where the entries begin, and as much is left on the other side.
pub const SIDE: f32 = 8.0;

/// The heading of a group, above its first row.
pub const HEAD: f32 = 40.0;
/// Below a group, before the next heading.
const APART: f32 = 8.0;

/// A group's entries, in rows of their own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
  pub start: usize,
  pub len: usize,
  /// Of its first row: its heading is above it.
  pub y: f32,
}

/// Where the entries are, from the corner of what is scrolled.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
  pub view: View,
  pub columns: usize,
  /// Of a cell.
  pub wide: f32,
  pub tall: f32,
  /// Above the first.
  pub top: f32,
  /// The groups, if they are in groups.
  pub bands: Arc<[Band]>,
}

impl Layout {
  /// For a list so wide.
  #[must_use]
  pub fn new(view: View, width: f32) -> Self {
    let (least, tall, top) = match view {
      View::Details => (f32::INFINITY, 32.0, 4.0),
      View::Grid => (100.0, 128.0, 8.0),
      View::Large => (164.0, 192.0, 8.0),
    };
    let width = (width - SIDE * 2.0).max(1.0);
    let columns = ((width / least) as usize).max(1);
    Self {
      view,
      columns,
      wide: width / columns as f32,
      tall,
      top,
      bands: Arc::new([]),
    }
  }

  /// In groups of so many, from the start of what is shown.
  #[must_use]
  pub fn banded(mut self, groups: impl IntoIterator<Item = (usize, usize)>) -> Self {
    let mut y = self.top;
    let bands = groups.into_iter().map(|(start, len)| {
      let band = Band {
        start,
        len,
        y: y + HEAD,
      };
      y += HEAD + len.div_ceil(self.columns) as f32 * self.tall + APART;
      band
    });
    self.bands = bands.collect();
    self
  }

  /// Its groups, or all of it as one.
  fn each(&self, count: usize) -> impl Iterator<Item = Band> + '_ {
    let all = Band {
      start: 0,
      len: count,
      y: self.top,
    };
    let one = self.bands.is_empty().then_some(all);
    one.into_iter().chain(self.bands.iter().copied())
  }

  fn rows_of(&self, b: Band) -> usize {
    b.len.div_ceil(self.columns)
  }

  /// The group one is in.
  fn band(&self, i: usize) -> Band {
    let at = self.bands.partition_point(|b| b.start + b.len <= i);
    self.bands.get(at).copied().unwrap_or(Band {
      start: 0,
      len: usize::MAX,
      y: self.top,
    })
  }

  /// The corner of one.
  #[must_use]
  pub fn at(&self, i: usize) -> (f32, f32) {
    let b = self.band(i);
    let i = i - b.start.min(i);
    (
      SIDE + (i % self.columns) as f32 * self.wide,
      b.y + (i / self.columns) as f32 * self.tall,
    )
  }

  #[must_use]
  pub fn height(&self, count: usize) -> f32 {
    let end = self
      .each(count)
      .last()
      .map_or(self.top, |b| b.y + self.rows_of(b) as f32 * self.tall);
    // With room below to press on nothing.
    end + 36.0
  }

  /// The first of the row at a height, or of the first row below it; with
  /// `past`, the first after that row.
  fn first_at(&self, y: f32, past: bool, count: usize) -> usize {
    for b in self.each(count) {
      let rows = self.rows_of(b);
      if y < b.y + rows as f32 * self.tall {
        let row = ((y - b.y) / self.tall).max(0.0) as usize + usize::from(past && y >= b.y);
        return (b.start + row * self.columns)
          .min(b.start + b.len)
          .min(count);
      }
    }
    count
  }

  /// Those to be drawn, with a few on either side of what is seen.
  #[must_use]
  pub fn seen(&self, scrolled: f32, view: f32, count: usize) -> Range<usize> {
    // As far as four rows of text.
    let more = 128.0;
    let scrolled = scrolled.max(0.0);
    let last = self.first_at(scrolled + view + more, true, count);
    self.first_at(scrolled - more, false, count).min(last)..last
  }

  /// What a box between two places touches. Beside its words, a row of the
  /// details is touched too.
  #[must_use]
  pub fn touched(&self, a: (f32, f32), b: (f32, f32), count: usize) -> Vec<usize> {
    let (left, right) = (a.0.min(b.0), a.0.max(b.0));
    let (top, bottom) = (a.1.min(b.1), a.1.max(b.1));
    let near = self.first_at(top, false, count)..self.first_at(bottom, true, count);
    let across = |x: f32| self.view == View::Details || (x < right && x + self.wide > left);
    near
      .filter(|i| {
        let (x, y) = self.at(*i);
        y < bottom && y + self.tall > top && across(x)
      })
      .collect()
  }

  /// How many entries further so many rows are: the same column, or the last
  /// entry where the last row doesn't reach. Over the groups, as they are
  /// seen.
  #[must_use]
  pub fn rows(&self, from: Option<usize>, by: isize, count: usize) -> isize {
    let Some(from) = from.filter(|_| self.columns > 1 && from.is_some_and(|f| f < count)) else {
      return by;
    };
    let bands: Vec<Band> = self.each(count).filter(|b| b.len > 0).collect();
    let Some(mut at) = bands
      .iter()
      .position(|b| (b.start..b.start + b.len).contains(&from))
    else {
      return by;
    };
    let column = (from - bands[at].start) % self.columns;
    let mut row = (from - bands[at].start) / self.columns;
    for _ in 0..by.unsigned_abs() {
      if by > 0 && row + 1 < self.rows_of(bands[at]) {
        row += 1;
      } else if by > 0 && at + 1 < bands.len() {
        (at, row) = (at + 1, 0);
      } else if by < 0 && row > 0 {
        row -= 1;
      } else if by < 0 && at > 0 {
        at -= 1;
        row = self.rows_of(bands[at]) - 1;
      } else {
        break;
      }
    }
    let b = bands[at];
    let to = (b.start + row * self.columns + column).min(b.start + b.len - 1);
    to as isize - from as isize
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
    let mut views = Chosen::<View>::default();
    views.set(&pictures, View::Large, true);
    assert_eq!(views.get(&album), View::Large);
    assert_eq!(views.get(Path::new(root)), View::Details);
    views.set(&album, View::Grid, true);
    assert_eq!(views.get(&album), View::Grid);
    assert_eq!(Chosen::of(&views.text()), views);
    // Back to what it has from above, it has none of its own.
    views.set(&album, View::Large, true);
    assert_eq!(views.0.len(), 1);
    views.set(&pictures, View::Details, true);
    assert_eq!(views, Chosen::default());
    assert_eq!(
      Chosen::<View>::of("Nothing /a\nGrid relative\nGrid"),
      Chosen::default()
    );
  }

  #[test]
  fn a_sort_is_for_its_own_folder_only() {
    let root = if cfg!(windows) { r"C:\" } else { "/" };
    let downloads = Path::new(root).join("Downloads");
    let mut sorts = Chosen::<Sort>::default();
    let newest = Sort {
      column: crate::order::Column::Modified,
      descending: true,
    };
    sorts.set(&downloads, newest, false);
    assert_eq!(sorts.own(&downloads), Some(newest));
    assert_eq!(sorts.own(&downloads.join("old")), None);
    assert_eq!(Chosen::of(&sorts.text()), sorts);
    sorts.set(&downloads, Sort::default(), false);
    assert_eq!(sorts, Chosen::default());
    for sort in [newest, Sort::default()] {
      assert_eq!(Sort::called(sort.word()), Some(sort));
    }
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
    let l = Layout::new(View::Grid, 4.0 * 100.0 + 40.0);
    assert_eq!(l.columns, 4);
    assert!((l.wide * 4.0 - (4.0 * 100.0 + 24.0)).abs() < 0.01);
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
    assert_eq!(l.seen(0.0, 300.0, 10), 0..10);
    assert_eq!(l.seen(0.0, 50.0, 10), 0..8);
    assert_eq!(l.seen(5000.0, 100.0, 10), 10..10);
    assert_eq!(Layout::new(View::Large, 0.0).columns, 1);
  }

  #[test]
  fn groups_begin_rows_of_their_own_under_headings() {
    // Five in rows of four, none (folded), then three.
    let l = Layout::new(View::Grid, 4.0 * 100.0 + 40.0).banded([(0, 5), (5, 0), (5, 3)]);
    let (tall, top) = (l.tall, l.top);
    assert_eq!(l.at(0).1, top + HEAD);
    assert_eq!(l.at(4), (SIDE, top + HEAD + tall));
    let second = top + HEAD + 2.0 * tall + APART;
    let third = second + HEAD + APART;
    assert_eq!(l.at(5), (SIDE, third + HEAD));
    assert_eq!(l.height(8), third + HEAD + tall + 36.0);
    // Down from the second row of the first group: into the next one shown.
    assert_eq!(l.rows(Some(1), 1, 8), 3, "the last of the short row");
    assert_eq!(l.rows(Some(4), 1, 8), 1);
    assert_eq!(l.rows(Some(7), -1, 8), -3);
    assert_eq!(l.rows(Some(7), -2, 8), -5);
    assert_eq!(l.seen(0.0, 100.0, 8), 0..5);
    assert_eq!(l.seen(0.0, 400.0, 8), 0..8);
    let (x, y) = l.at(6);
    assert_eq!(l.touched((x + 2.0, y + 2.0), (x + 3.0, y + 3.0), 8), [6]);
    // Over a heading, nothing.
    let none: [usize; 0] = [];
    assert_eq!(
      l.touched((10.0, third + 5.0), (300.0, third + 9.0), 8),
      none
    );
  }

  #[test]
  fn views_end() {
    assert_eq!(View::Details.beside(1), Some(View::Grid));
    assert_eq!(View::Details.beside(-1), None);
    assert_eq!(View::Large.beside(1), None);
  }
}
