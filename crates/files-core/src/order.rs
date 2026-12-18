//! The order of a folder's entries: folders first, names as people count.

use std::cmp::Ordering;
use std::iter::Peekable;
use std::str::Chars;

use crate::Entry;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
  #[default]
  Name,
  Modified,
  Type,
  Size,
}

/// By name, A to Z, unless a folder has its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sort {
  pub column: Column,
  pub descending: bool,
}

impl Sort {
  const ALL: [(Column, &'static str, &'static str); 4] = [
    (Column::Name, "Name", "Name-"),
    (Column::Modified, "Modified", "Modified-"),
    (Column::Type, "Type", "Type-"),
    (Column::Size, "Size", "Size-"),
  ];

  /// As it is written down.
  #[must_use]
  pub fn word(self) -> &'static str {
    let (_, up, down) = Self::ALL[self.column as usize];
    if self.descending { down } else { up }
  }

  #[must_use]
  pub fn called(word: &str) -> Option<Self> {
    let (column, descending) = Self::ALL.iter().find_map(|(column, up, down)| {
      (word == *up || word == *down).then_some((*column, word == *down))
    })?;
    Some(Self { column, descending })
  }
}

/// Compares names with their numbers read as numbers: `2.txt` before
/// `10.txt`. Case only decides between names that are the same otherwise.
#[must_use]
pub fn natural(a: &str, b: &str) -> Ordering {
  let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
  loop {
    let (Some(&from), Some(&to)) = (left.peek(), right.peek()) else {
      let rest = left.peek().is_some().cmp(&right.peek().is_some());
      return rest.then_with(|| a.cmp(b));
    };
    let by = if from.is_ascii_digit() && to.is_ascii_digit() {
      let (this, that) = (number(&mut left), number(&mut right));
      // Without leading zeros, the longer number is the larger one.
      this.len().cmp(&that.len()).then_with(|| this.cmp(&that))
    } else {
      left.next();
      right.next();
      from.to_lowercase().cmp(to.to_lowercase())
    };
    if by != Ordering::Equal {
      return by;
    }
  }
}

/// Takes the digits ahead, without leading zeros.
fn number(from: &mut Peekable<Chars>) -> String {
  let mut digits = String::new();
  while let Some(d) = from.next_if(char::is_ascii_digit) {
    if d != '0' || !digits.is_empty() {
      digits.push(d);
    }
  }
  digits
}

pub fn arrange(entries: &mut [Entry], sort: Sort) {
  entries.sort_by(|a, b| {
    let names = || natural(&a.label, &b.label);
    let by = match sort.column {
      Column::Name => names(),
      Column::Modified => a.modified.cmp(&b.modified),
      Column::Type => a.extension().cmp(&b.extension()),
      Column::Size => a.size.cmp(&b.size),
    };
    let by = if sort.descending { by.reverse() } else { by };
    // Folders stay on top whichever way the rest goes.
    b.folder.cmp(&a.folder).then(by).then_with(names)
  });
}

/// The entries to show, by index.
#[must_use]
pub fn shown(entries: &[Entry], query: &str, hidden: bool) -> Vec<usize> {
  let q = query.trim().to_lowercase();
  entries
    .iter()
    .enumerate()
    .filter(|(_, e)| (hidden || !e.hidden) && (q.is_empty() || e.label.to_lowercase().contains(&q)))
    .map(|(i, _)| i)
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn entry(label: &str, folder: bool, size: u64) -> Entry {
    Entry {
      name: label.into(),
      label: label.into(),
      folder,
      size,
      modified: None,
      hidden: label.starts_with('.'),
    }
  }

  fn order(mut list: Vec<Entry>, column: Column, descending: bool) -> Vec<String> {
    arrange(&mut list, Sort { column, descending });
    list.into_iter().map(|e| e.label).collect()
  }

  #[test]
  fn numbers_count() {
    assert_eq!(natural("a2", "a10"), Ordering::Less);
    assert_eq!(natural("a010", "a9"), Ordering::Greater);
    assert_eq!(natural("B", "a"), Ordering::Greater);
    assert_eq!(natural("a", "ab"), Ordering::Less);
    assert_eq!(natural("a", "a"), Ordering::Equal);
    // Never equal for different names, or their order would depend on chance.
    assert_ne!(natural("a1", "a01"), Ordering::Equal);
    assert_ne!(natural("A", "a"), Ordering::Equal);
  }

  #[test]
  fn folders_stay_on_top() {
    let list = vec![
      entry("b.txt", false, 5),
      entry("z", true, 0),
      entry("a.txt", false, 9),
    ];
    assert_eq!(
      order(list.clone(), Column::Name, true),
      ["z", "b.txt", "a.txt"]
    );
    assert_eq!(order(list, Column::Size, true), ["z", "a.txt", "b.txt"]);
  }

  #[test]
  fn hidden_and_unmatched_are_left_out() {
    let list = [
      entry(".git", true, 0),
      entry("Notes.md", false, 1),
      entry("x", false, 1),
    ];
    assert_eq!(shown(&list, "", false), [1, 2]);
    assert_eq!(shown(&list, "", true), [0, 1, 2]);
    assert_eq!(shown(&list, " note ", true), [1]);
  }
}
