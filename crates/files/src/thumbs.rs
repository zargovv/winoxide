//! What files look like, for the views that show it: asked for as they come
//! into view, and kept as long as there is room for them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use async_channel::Receiver;
use files_core::Entry;
use files_core::looks::{Look, Looks, Seen, Want};
use gpui::{App, Context, RenderImage, Task};
use look::painted;

use crate::app::Explorer;

/// What is kept, in bytes of pixels.
const ROOM: usize = 96 << 20;
/// A picture that has just come fades in.
const COMES: Duration = Duration::from_millis(600);

/// A file that was written to since looks different.
type Stamp = (Option<SystemTime>, u64);

/// One file's picture. None if there is none to be had.
struct Thumb {
  picture: Option<Arc<RenderImage>>,
  wide: u32,
  tall: u32,
  own: bool,
  side: u32,
  stamp: Stamp,
  /// When it came, if nothing was there before it.
  came: Option<Instant>,
  used: u64,
}

impl Thumb {
  fn bytes(&self) -> usize {
    self.wide as usize * self.tall as usize * 4
  }
}

/// A picture to draw, and how.
pub struct Shown {
  pub picture: Arc<RenderImage>,
  /// In pixels of the screen, at most.
  pub wide: f32,
  pub tall: f32,
  /// The file's own, and not an icon.
  pub own: bool,
  pub comes: bool,
}

pub enum Found {
  /// Nobody has looked yet.
  Awaited,
  Nothing,
  Picture(Shown),
}

pub struct Thumbs {
  looks: Looks,
  known: HashMap<PathBuf, Thumb>,
  /// What the files were when they were asked about.
  stamps: HashMap<PathBuf, Stamp>,
  /// Not there yet: what is in view, and what is near it.
  seen: Vec<Want>,
  near: Vec<Want>,
  asked: Vec<Want>,
  frame: u64,
}

impl Thumbs {
  pub fn new() -> (Self, Receiver<Seen>) {
    let (looks, seen) = Looks::new();
    let new = Self {
      looks,
      known: HashMap::new(),
      stamps: HashMap::new(),
      seen: Vec::new(),
      near: Vec::new(),
      asked: Vec::new(),
      frame: 0,
    };
    (new, seen)
  }

  /// The picture of a file, as far as there is one, `side` pixels large; asks
  /// for what is missing with the next [`Self::ask`].
  pub fn of(&mut self, path: &Path, entry: &Entry, side: u32, in_view: bool) -> Found {
    let stamp = (entry.modified, entry.size);
    let known = self.known.get_mut(path);
    if !known
      .as_ref()
      .is_some_and(|k| k.stamp == stamp && k.side == side)
    {
      self.stamps.entry(path.into()).or_insert(stamp);
      let want = Want {
        path: path.into(),
        side,
      };
      if in_view {
        self.seen.push(want);
      } else {
        self.near.push(want);
      }
    }
    let Some(known) = known else {
      return Found::Awaited;
    };
    known.used = self.frame;
    let Some(picture) = known.picture.clone() else {
      return Found::Nothing;
    };
    Found::Picture(Shown {
      picture,
      wide: known.wide as f32,
      tall: known.tall as f32,
      own: known.own,
      comes: known.came.is_some_and(|c| c.elapsed() < COMES),
    })
  }

  /// Once a frame: what is still missing of what was drawn.
  pub fn ask(&mut self) {
    self.frame += 1;
    let mut all = std::mem::take(&mut self.seen);
    all.append(&mut self.near);
    if all != self.asked {
      self.looks.want(all.clone());
      self.asked = all;
    }
  }

  fn take(&mut self, (want, look): Seen, cx: &mut App) {
    // As long as it isn't what was asked for last, it can be again.
    self.asked.clear();
    let Some(stamp) = self.stamps.remove(&want.path) else {
      return;
    };
    let (wide, tall, own) = look
      .as_ref()
      .map_or((0, 0, false), |l| (l.wide, l.tall, l.own));
    let picture = look.and_then(|Look { bgra, .. }| painted(wide, tall, bgra));
    let before = self.known.remove(&want.path).and_then(|k| k.picture);
    let new = Thumb {
      came: before.is_none().then(Instant::now),
      picture,
      wide,
      tall,
      own,
      side: want.side,
      stamp,
      used: self.frame,
    };
    if let Some(before) = before {
      cx.drop_image(before, None);
    }
    self.known.insert(want.path, new);
    self.make_room(cx);
  }

  /// Those not seen for longest go first.
  fn make_room(&mut self, cx: &mut App) {
    let mut all: usize = self.known.values().map(Thumb::bytes).sum();
    if all <= ROOM {
      return;
    }
    let mut old: Vec<(u64, PathBuf)> = self
      .known
      .iter()
      // What is in view stays, however much it is.
      .filter(|(_, k)| k.used + 2 < self.frame)
      .map(|(path, k)| (k.used, path.clone()))
      .collect();
    old.sort_unstable();
    for (_, path) in old {
      // Some more than there has to be, or this would be done every time.
      if all <= ROOM / 4 * 3 {
        return;
      }
      if let Some(gone) = self.known.remove(&path) {
        all -= gone.bytes();
        if let Some(picture) = gone.picture {
          cx.drop_image(picture, None);
        }
      }
    }
  }
}

impl Explorer {
  pub fn show_looks(seen: Receiver<Seen>, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      while let Ok(first) = seen.recv().await {
        let taken = this.update(cx, |this, cx| {
          this.looks.take(first, cx);
          while let Ok(more) = seen.try_recv() {
            this.looks.take(more, cx);
          }
          cx.notify();
        });
        if taken.is_err() {
          return;
        }
      }
    })
  }
}
