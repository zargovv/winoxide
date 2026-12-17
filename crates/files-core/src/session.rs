//! What the last window showed, so that the next one can go on from there:
//! its tabs, and where it was.

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};

use crate::order::{Column, Sort};

const FILE: &str = "explorer-tabs.txt";
/// As many folders are remembered on the way back, and forward.
const STEPS: usize = 20;

/// A tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
  pub folder: PathBuf,
  pub sort: Sort,
  /// How far down, in pixels.
  pub scrolled: f32,
  /// The latest last.
  pub back: Vec<PathBuf>,
  pub forward: Vec<PathBuf>,
}

/// Where a window is when it isn't maximized, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
  pub at: [f32; 4],
  pub maximized: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
  pub pages: Vec<Page>,
  /// The one that is shown.
  pub at: usize,
  pub place: Option<Place>,
}

const COLUMNS: [(Column, &str); 4] = [
  (Column::Name, "name"),
  (Column::Modified, "modified"),
  (Column::Type, "type"),
  (Column::Size, "size"),
];

/// A name that can't be a line of text isn't remembered.
fn line(path: &Path) -> Option<&str> {
  path.to_str().filter(|p| !p.contains(['\n', '\r']))
}

impl Session {
  #[must_use]
  pub fn text(&self) -> String {
    let mut out = String::new();
    // Writing into a text can't fail.
    if let Some(Place {
      at: [x, y, w, h],
      maximized,
    }) = self.place
    {
      let _ = writeln!(out, "window={x} {y} {w} {h} {maximized}");
    }
    let kept = |p: &&Page| line(&p.folder).is_some();
    let before = self.pages.iter().take(self.at).filter(kept).count();
    let _ = writeln!(out, "shown={before}");
    for page in self.pages.iter().filter(kept) {
      let _ = writeln!(out, "tab={}", line(&page.folder).unwrap_or_default());
      let by = COLUMNS.iter().find(|(c, _)| *c == page.sort.column);
      let by = by.map_or("name", |(_, name)| name);
      let _ = writeln!(out, "sort={by} {}", page.sort.descending);
      let _ = writeln!(out, "scrolled={}", page.scrolled);
      for (name, steps) in [("back", &page.back), ("forward", &page.forward)] {
        for step in steps.iter().skip(steps.len().saturating_sub(STEPS)) {
          if let Some(step) = line(step) {
            let _ = writeln!(out, "{name}={step}");
          }
        }
      }
    }
    out
  }

  /// Reads as much as makes sense.
  #[must_use]
  pub fn of(text: &str) -> Self {
    let mut new = Self::default();
    for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
      match (name, new.pages.last_mut()) {
        ("window", _) => new.place = place(value),
        ("shown", _) => new.at = value.parse().unwrap_or(0),
        ("tab", _) if !value.is_empty() => new.pages.push(Page {
          folder: value.into(),
          sort: Sort {
            column: Column::Name,
            descending: false,
          },
          scrolled: 0.0,
          back: Vec::new(),
          forward: Vec::new(),
        }),
        ("sort", Some(page)) => {
          let (by, down) = value.split_once(' ').unwrap_or((value, ""));
          if let Some((column, _)) = COLUMNS.iter().find(|(_, name)| *name == by) {
            page.sort = Sort {
              column: *column,
              descending: down == "true",
            };
          }
        }
        ("scrolled", Some(page)) => {
          let far: Option<f32> = value.parse().ok();
          page.scrolled = far.filter(|s| s.is_finite()).unwrap_or(0.0).max(0.0);
        }
        ("back", Some(page)) => page.back.push(value.into()),
        ("forward", Some(page)) => page.forward.push(value.into()),
        _ => {}
      }
    }
    new.at = new.at.min(new.pages.len().saturating_sub(1));
    new
  }

  /// The last one. Waits for the disk, but not for the folders in it.
  #[must_use]
  pub fn last() -> Self {
    let file = settings::path(FILE).and_then(|f| std::fs::read_to_string(f).ok());
    file.map(|t| Self::of(&t)).unwrap_or_default()
  }

  /// # Errors
  /// If it can't be written.
  pub fn keep(&self) -> io::Result<()> {
    settings::write(FILE, &self.text())
  }
}

fn place(text: &str) -> Option<Place> {
  let mut parts = text.split(' ');
  let mut at = [0.0; 4];
  for n in &mut at {
    *n = parts.next()?.parse().ok().filter(|n: &f32| n.is_finite())?;
  }
  (at[2] > 0.0 && at[3] > 0.0).then_some(Place {
    at,
    maximized: parts.next() == Some("true"),
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  fn page(folder: &str) -> Page {
    Page {
      folder: folder.into(),
      sort: Sort {
        column: Column::Modified,
        descending: true,
      },
      scrolled: 120.5,
      back: vec!["/a=b".into(), "/c".into()],
      forward: vec!["/d".into()],
    }
  }

  #[test]
  fn what_was_open_comes_back() {
    let session = Session {
      pages: vec![page("/one"), page(r"C:\Two words")],
      at: 1,
      place: Some(Place {
        at: [-1200.0, 40.5, 900.0, 600.0],
        maximized: true,
      }),
    };
    assert_eq!(Session::of(&session.text()), session);
  }

  #[test]
  fn nonsense_is_passed_over() {
    let read = Session::of(
      "window=1 2 nan 4 true\nsort=size true\nshown=7\ntab=/a\nsort=what x\nnew=1\nscrolled=-3",
    );
    assert_eq!(read.place, None);
    assert_eq!((read.pages.len(), read.at), (1, 0));
    assert_eq!(read.pages[0].sort.column, Column::Name);
    assert!(read.pages[0].scrolled.abs() < 0.1);
    assert_eq!(Session::of(""), Session::default());
  }

  #[test]
  fn a_name_that_is_no_line_is_left_out() {
    let session = Session {
      pages: vec![page("/a\nb"), page("/two"), page("/three")],
      at: 2,
      place: None,
    };
    let read = Session::of(&session.text());
    assert_eq!(read.pages.len(), 2);
    assert_eq!(read.pages[read.at].folder, Path::new("/three"));
  }
}
