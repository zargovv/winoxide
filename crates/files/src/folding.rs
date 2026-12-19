//! A group that folds or unfolds moves what is around it: its rows tuck
//! under its heading or come out of it, and the rows and headings below
//! travel to their new places, from wherever they were.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use files_core::Entry;
use files_core::groups::Kind;
use files_core::views::Layout;

/// Where things were, or are to be: the layout and what was shown in it.
#[derive(Clone)]
pub struct Shot {
  layout: Layout,
  shown: Arc<Vec<usize>>,
  /// Where each entry is listed.
  at: Arc<HashMap<usize, usize>>,
}

impl Shot {
  pub fn of(layout: Layout, shown: &[usize]) -> Self {
    Self {
      at: Arc::new(shown.iter().enumerate().map(|(at, e)| (*e, at)).collect()),
      shown: Arc::new(shown.to_vec()),
      layout,
    }
  }

  fn place(&self, entry: usize) -> Option<(f32, f32)> {
    self.at.get(&entry).map(|at| self.layout.at(*at))
  }

  fn head(&self, band: usize) -> Option<f32> {
    self.layout.bands.get(band).map(|b| b.y)
  }

  /// The entries drawn between these heights.
  fn seen(&self, near: &Range<f32>) -> impl Iterator<Item = usize> + '_ {
    let l = &self.layout;
    let range = l.seen(near.start, near.end - near.start, self.shown.len());
    self.shown[range.start.min(self.shown.len())..range.end.min(self.shown.len())]
      .iter()
      .copied()
  }

  pub fn height(&self) -> f32 {
    self.layout.height(self.shown.len())
  }

  pub fn layout(&self) -> &Layout {
    &self.layout
  }
}

/// The fold on its way, if one is, and how many there were.
#[derive(Default)]
pub struct Folding {
  /// The groups that are folded.
  pub shut: Vec<Kind>,
  pub now: Option<Fold>,
  pub count: u64,
}

/// One group folding or unfolding.
#[derive(Clone)]
pub struct Fold {
  /// Its motion's own number.
  pub n: u64,
  from: Shot,
  pub to: Shot,
  /// For the entries it was made of: another folder's are no match.
  pub entries: Arc<Vec<Entry>>,
  /// The fold that was still moving when this began, stopped where it was.
  under: Option<(Box<Fold>, f32)>,
}

/// How far a row that goes or comes drifts.
const DRIFT: f32 = 10.0;

fn lerp(a: f32, b: f32, p: f32) -> f32 {
  a + (b - a) * p
}

impl Fold {
  /// `before` is the fold still on its way, and how far it got.
  pub fn new(
    n: u64,
    (from, to): (Shot, Shot),
    entries: Arc<Vec<Entry>>,
    before: Option<(Fold, f32)>,
  ) -> Self {
    // One under another is enough: older ones were nearly there.
    let under = before.map(|(mut f, p)| {
      f.under = None;
      (Box::new(f), p)
    });
    Self {
      n,
      from,
      to,
      entries,
      under,
    }
  }

  /// Where an entry is drawn at `p` of the way, and how much of it is seen.
  pub fn place(&self, entry: usize, p: f32) -> Option<(f32, f32, f32)> {
    let from = match &self.under {
      Some((under, q)) => under.place(entry, *q),
      None => self.from.place(entry).map(|(x, y)| (x, y, 1.0)),
    };
    let to = self.to.place(entry).map(|(x, y)| (x, y, 1.0));
    // What goes or comes only drifts a little toward its heading, fading,
    // while what is below moves over its place.
    let (a, b) = match (from, to) {
      (Some(a), Some(b)) => (a, b),
      (Some(a), None) => (a, (a.0, a.1 - DRIFT, 0.0)),
      (None, Some(b)) => ((b.0, b.1 - DRIFT, 0.0), b),
      (None, None) => return None,
    };
    let seen = if a.2 > b.2 {
      // Gone before what comes over it is there.
      a.2 * (1.0 - p * 1.8).max(0.0)
    } else if b.2 > a.2 {
      lerp(a.2, b.2, ((p - 0.25) / 0.75).clamp(0.0, 1.0))
    } else {
      a.2
    };
    Some((lerp(a.0, b.0, p), lerp(a.1, b.1, p), seen))
  }

  /// Where the top of a group's rows is.
  pub fn head(&self, band: usize, p: f32) -> Option<f32> {
    let from = match &self.under {
      Some((under, q)) => under.head(band, *q),
      None => self.from.head(band),
    };
    let to = self.to.head(band)?;
    Some(lerp(from.unwrap_or(to), to, p))
  }

  /// Every entry that may be seen between these heights on the way.
  pub fn seen(&self, near: &Range<f32>) -> Vec<usize> {
    let mut all: Vec<usize> = self.to.seen(near).chain(self.from.seen(near)).collect();
    if let Some((under, _)) = &self.under {
      all.extend(under.from.seen(near));
    }
    let mut once = std::collections::HashSet::new();
    all.retain(|e| once.insert(*e));
    all
  }

  /// Where an entry is listed when it is there.
  pub fn index(&self, entry: usize) -> Option<usize> {
    self.to.at.get(&entry).copied()
  }

  /// As tall as the taller of the two, so that the scroll stays.
  pub fn height(&self) -> f32 {
    self.from.height().max(self.to.height())
  }
}
