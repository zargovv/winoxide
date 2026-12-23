//! Entries in groups: by the day they were changed, their type or their size.
//! Each group is one piece of the list, with a heading above it.

use std::cmp::Ordering;
use std::time::SystemTime;

use crate::Entry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
  #[default]
  None,
  Modified,
  Type,
  Size,
  /// What a search found here, and in the folders within. Not to be chosen:
  /// it is so while there is a search and no other group.
  Place,
}

impl Group {
  pub const ALL: [Self; 4] = [Self::None, Self::Modified, Self::Type, Self::Size];

  #[must_use]
  pub fn name(self) -> &'static str {
    ["None", "Date modified", "Type", "Size", "Place"][self as usize]
  }

  /// As it is written down.
  #[must_use]
  pub fn word(self) -> &'static str {
    ["None", "Modified", "Type", "Size", "Place"][self as usize]
  }

  #[must_use]
  pub fn called(word: &str) -> Option<Self> {
    Self::ALL.into_iter().find(|g| g.word() == word)
  }
}

/// What the entries of a group have in common.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
  Folders,
  Here,
  Below,
  /// Days since 1970, where the user is.
  Day(i64),
  NoDate,
  /// In lower case.
  Extension(String),
  NoExtension,
  /// One of [`SIZES`].
  Size(usize),
}

/// The upper ends of the sizes, as Windows' Explorer has them, and their names.
const SIZES: [(u64, &str); 6] = [
  (0, "Empty"),
  (16 << 10, "Tiny (up to 16 KB)"),
  (1 << 20, "Small (16 KB to 1 MB)"),
  (128 << 20, "Medium (1 to 128 MB)"),
  (1 << 30, "Large (128 MB to 1 GB)"),
  (4 << 30, "Huge (1 to 4 GB)"),
];
const GIGANTIC: &str = "Gigantic (over 4 GB)";

/// A group in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
  pub kind: Kind,
  /// Where its entries begin in what is shown, and how many are shown: none
  /// while it is folded.
  pub start: usize,
  pub len: usize,
  /// How many it has.
  pub count: usize,
  /// One of its times, to name its day by.
  pub when: Option<SystemTime>,
}

fn kind(entry: &Entry, by: Group, day: &impl Fn(SystemTime) -> Option<i64>) -> Kind {
  match by {
    Group::None => Kind::Folders,
    Group::Place if entry.place().is_some() => Kind::Below,
    Group::Place => Kind::Here,
    Group::Modified => entry.modified.and_then(day).map_or(Kind::NoDate, Kind::Day),
    _ if entry.folder => Kind::Folders,
    Group::Type => {
      let end = entry.extension();
      if end.is_empty() {
        Kind::NoExtension
      } else {
        Kind::Extension(end)
      }
    }
    Group::Size => Kind::Size(
      SIZES
        .iter()
        .take_while(|(most, _)| entry.size > *most)
        .count(),
    ),
  }
}

/// Which group comes first: the newest days, the largest files, types by their
/// names; folders before files.
fn first(a: &Kind, b: &Kind) -> Ordering {
  let rank = |k: &Kind| match k {
    Kind::Folders | Kind::Here => 0,
    Kind::Day(_) | Kind::Extension(_) | Kind::Size(_) => 1,
    Kind::NoExtension => 2,
    Kind::NoDate | Kind::Below => 3,
  };
  rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
    (Kind::Day(a), Kind::Day(b)) => b.cmp(a),
    (Kind::Size(a), Kind::Size(b)) => b.cmp(a),
    (Kind::Extension(a), Kind::Extension(b)) => a.cmp(b),
    _ => Ordering::Equal,
  })
}

/// Puts what is shown in groups, keeping the order within each, and leaves out
/// the entries of those that are folded. `day` tells the day of a time.
pub fn group(
  entries: &[Entry],
  shown: &mut Vec<usize>,
  by: Group,
  folded: &[Kind],
  day: impl Fn(SystemTime) -> Option<i64>,
) -> Vec<Span> {
  if by == Group::None {
    return Vec::new();
  }
  let mut keyed: Vec<(Kind, usize)> = shown
    .iter()
    .map(|i| (kind(&entries[*i], by, &day), *i))
    .collect();
  keyed.sort_by(|a, b| first(&a.0, &b.0));
  shown.clear();
  let mut spans: Vec<Span> = Vec::new();
  for (kind, i) in keyed {
    let open = !folded.contains(&kind);
    match spans.last_mut().filter(|s| s.kind == kind) {
      Some(span) => {
        span.count += 1;
        span.len += usize::from(open);
      }
      None => spans.push(Span {
        start: shown.len(),
        len: usize::from(open),
        count: 1,
        when: entries[i].modified,
        kind,
      }),
    }
    if open {
      shown.push(i);
    }
  }
  spans
}

/// What a group is called. `today` is the day it is now, and `long` writes a
/// day out.
#[must_use]
pub fn label(span: &Span, today: Option<i64>, long: impl Fn(SystemTime) -> String) -> String {
  match &span.kind {
    Kind::Folders => "Folders".into(),
    Kind::Here => "In this folder".into(),
    Kind::Below => "In subfolders".into(),
    Kind::Day(day) if Some(*day) == today => "Today".into(),
    Kind::Day(day) if today.is_some_and(|t| t - 1 == *day) => "Yesterday".into(),
    Kind::Day(_) => span.when.map(long).unwrap_or_default(),
    Kind::NoDate => "No date".into(),
    Kind::Extension(end) => format!("{} files", end.to_uppercase()),
    Kind::NoExtension => "Files without an extension".into(),
    Kind::Size(at) => SIZES.get(*at).map_or(GIGANTIC, |(_, name)| name).into(),
  }
}

/// Days since 1970 of a date.
#[must_use]
pub fn days(year: i64, month: i64, day: i64) -> i64 {
  // Counted from March, so that a leap day is the last of its year.
  let year = if month <= 2 { year - 1 } else { year };
  let era = year.div_euclid(400);
  let of_era = year - era * 400;
  let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
  let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
  era * 146_097 + of_era_days - 719_468
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::*;

  fn entry(name: &str, folder: bool, size: u64, day: u64) -> Entry {
    Entry {
      name: name.into(),
      label: name.into(),
      folder,
      size,
      modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86_400 + 60)),
      hidden: false,
    }
  }

  fn day(t: SystemTime) -> Option<i64> {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    Some((secs / 86_400) as i64)
  }

  #[test]
  fn days_are_counted_from_1970() {
    assert_eq!(days(1970, 1, 1), 0);
    assert_eq!(days(2000, 3, 1), 11_017);
    assert_eq!(days(2026, 12, 18), 20_805);
    assert_eq!(days(1969, 12, 31), -1);
  }

  #[test]
  fn the_newest_day_comes_first_and_keeps_its_order() {
    let all = [
      entry("a.txt", false, 1, 10),
      entry("b.png", false, 1, 12),
      entry("c", true, 0, 10),
      entry("d.png", false, 1, 12),
    ];
    let mut shown = vec![0, 1, 2, 3];
    let spans = group(&all, &mut shown, Group::Modified, &[], day);
    assert_eq!(shown, [1, 3, 0, 2]);
    let sizes: Vec<_> = spans.iter().map(|s| (s.start, s.len)).collect();
    assert_eq!(sizes, [(0, 2), (2, 2)]);
    let named = |s: &Span| label(s, Some(12), |_| "long ago".into());
    assert_eq!(named(&spans[0]), "Today");
    assert_eq!(named(&spans[1]), "long ago");

    // Folded, a group keeps its heading and loses its entries.
    let mut shown = vec![0, 1, 2, 3];
    let spans = group(&all, &mut shown, Group::Modified, &[Kind::Day(12)], day);
    assert_eq!(shown, [0, 2]);
    assert_eq!((spans[0].len, spans[0].count, spans[1].start), (0, 2, 0));
  }

  #[test]
  fn types_and_sizes_have_folders_first() {
    let all = [
      entry("a.txt", false, 5 << 30, 1),
      entry("b", false, 0, 1),
      entry("c", true, 0, 1),
      entry("d.PNG", false, 2 << 10, 1),
    ];
    let mut shown = vec![0, 1, 2, 3];
    let spans = group(&all, &mut shown, Group::Type, &[], day);
    assert_eq!(shown, [2, 3, 0, 1]);
    let names: Vec<_> = spans
      .iter()
      .map(|s| label(s, None, |_| String::new()))
      .collect();
    assert_eq!(
      names,
      [
        "Folders",
        "PNG files",
        "TXT files",
        "Files without an extension"
      ]
    );
    let mut shown = vec![0, 1, 2, 3];
    let spans = group(&all, &mut shown, Group::Size, &[], day);
    assert_eq!(shown, [2, 0, 3, 1]);
    assert_eq!(label(&spans[1], None, |_| String::new()), GIGANTIC);
    assert_eq!(label(&spans[3], None, |_| String::new()), "Empty");
    assert_eq!(group(&all, &mut shown, Group::None, &[], day), []);
  }
}
