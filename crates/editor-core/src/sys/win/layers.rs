//! What is seen of a project at a time: every clip there is then, each at its
//! place, over each other. The window's pictures and the file's are made the
//! same way.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photos::Reader;
use windows::core::Result;

use super::reader::Pictures;
use super::words::Writer;
use crate::compose::{Layer, Still, lay};
use crate::model::{Clip, Project, Source, Title, Us};
use crate::place::fitting;
use crate::plan;

/// So many files are kept open for the next picture, if fewer are seen: each
/// holds a decoder.
const OPEN: usize = 3;
/// No picture is asked of a codec with a longer side.
const MOST: f32 = 4096.0;

/// How exactly pictures are read at the size they are seen at.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Care {
  /// In steps of twice the size, so that pulling at a corner doesn't open a
  /// file again and again.
  Quick,
  Exact,
}

/// Where a clip's pictures come from.
enum From {
  Film {
    pictures: Pictures,
    last: Vec<u8>,
  },
  Still(Still),
  /// It can't be read.
  Nothing,
}

/// A clip that was seen.
struct Seen {
  clip: u32,
  /// What it was read for: another size, or another title, and it is read
  /// again.
  size: (u32, u32),
  title: Option<Arc<Title>>,
  /// How large it is in the frame at a scale of 1.
  whole: (f32, f32),
  from: From,
}

pub struct Layers {
  care: Care,
  /// Something else is wanted: a frame being made is given up, and is of no
  /// use.
  hurry: Arc<AtomicBool>,
  /// The one used last at the end.
  seen: Vec<Seen>,
  photos: Option<Reader>,
  writer: Option<Writer>,
}

/// A photo to fit in a room, as it is laid into frames.
///
/// # Errors
/// If it can't be read.
pub fn photo(reader: &Reader, path: &Path, room: (u32, u32)) -> Result<Still> {
  let photo = reader.read(path, Some(room), 0)?;
  Ok(Still::from_bgra(&photo.bgra, photo.size))
}

/// A picture is read for a scale: in steps, if it needn't be exact.
fn stepped(scale: f32, care: Care) -> f32 {
  match care {
    Care::Exact => scale,
    Care::Quick => scale.max(1.0 / 64.0).log2().ceil().exp2(),
  }
}

impl Layers {
  #[must_use]
  pub fn new(care: Care, hurry: Arc<AtomicBool>) -> Self {
    Self {
      care,
      hurry,
      seen: Vec::new(),
      photos: Reader::new().ok(),
      writer: Writer::new().ok(),
    }
  }

  /// The whole frame at a time. `failed` is told of a file that couldn't be
  /// read there.
  pub fn frame(
    &mut self,
    p: &Project,
    at: Us,
    size: (u32, u32),
    mut failed: impl FnMut(&Source),
  ) -> Vec<u8> {
    let mut out = plan::black(size);
    // A file of a clip that is gone may be moved or deleted.
    self.seen.retain(|s| p.clip(s.clip).is_some());
    let frame = (size.0 as f32, size.1 as f32);
    let mut clips = Vec::new();
    for clip in p.seen_at(at) {
      clips.push(clip);
      if covers(p, clip, at, frame) {
        break;
      }
    }
    self.make_room(&clips);
    let hurry = self.hurry.clone();
    for clip in clips.into_iter().rev() {
      let source = p.source(clip.source);
      let now = self.take(clip, source, size);
      let place = clip.place.sane();
      let to = place.rect(now.whole, frame);
      let level = clip.level(at);
      match &mut now.from {
        From::Film { pictures, last } => {
          match pictures.at(clip.source_time(at), || hurry.load(Ordering::Relaxed)) {
            Ok(Some(bytes)) => *last = bytes,
            // Past its last picture, or given up: that stays.
            Ok(None) => {}
            Err(_) => source.into_iter().for_each(&mut failed),
          }
          let layer = Layer {
            size: pictures.size,
            nv12: last,
            alpha: None,
          };
          lay(&mut out, size, &layer, &place.crop, to, level);
        }
        From::Still(still) => lay(&mut out, size, &still.layer(), &place.crop, to, level),
        From::Nothing => source.into_iter().for_each(&mut failed),
      }
    }
    out
  }

  /// How large the titles last drawn are at a scale of 1, as shares of a
  /// frame.
  #[must_use]
  pub fn titles(&self, size: (u32, u32)) -> Vec<(u32, f32, f32)> {
    let all = self.seen.iter().filter(|s| s.title.is_some());
    let share = |s: &Seen| (s.whole.0 / size.0 as f32, s.whole.1 / size.1 as f32);
    all.map(|s| (s.clip, share(s).0, share(s).1)).collect()
  }

  /// Lets go of what wasn't used for longest.
  fn make_room(&mut self, clips: &[&Clip]) {
    let needed = |s: &Seen| clips.iter().any(|c| c.id == s.clip);
    let new = clips
      .iter()
      .filter(|c| !self.seen.iter().any(|s| s.clip == c.id));
    let most = OPEN.max(clips.len());
    let mut over = (self.seen.len() + new.count()).saturating_sub(most);
    self.seen.retain(|s| {
      let go = over > 0 && !needed(s);
      over -= usize::from(go);
      !go
    });
  }

  /// The clip's pictures, for such a frame.
  fn take(&mut self, clip: &Clip, source: Option<&Source>, frame: (u32, u32)) -> &mut Seen {
    let scale = stepped(clip.place.sane().scale, self.care);
    let (whole, size) = wanted(source, frame, scale);
    let is_it = |s: &Seen| s.clip == clip.id && s.size == size && s.title == clip.title;
    let found = self.seen.iter().position(is_it);
    let seen = if let Some(i) = found {
      self.seen.remove(i)
    } else {
      self.seen.retain(|s| s.clip != clip.id);
      let (from, whole) = self.open(clip, source, frame, scale, size, whole);
      Seen {
        clip: clip.id,
        size,
        title: clip.title.clone(),
        whole,
        from,
      }
    };
    self.seen.push(seen);
    let last = self.seen.len() - 1;
    &mut self.seen[last]
  }

  fn open(
    &self,
    clip: &Clip,
    source: Option<&Source>,
    frame: (u32, u32),
    scale: f32,
    size: (u32, u32),
    whole: (f32, f32),
  ) -> (From, (f32, f32)) {
    if let Some(title) = &clip.title {
      let written = self
        .writer
        .as_ref()
        .and_then(|w| w.title(title, frame, scale).ok());
      return match written {
        Some(w) => (From::Still(w.still), w.whole),
        None => (From::Nothing, whole),
      };
    }
    let Some(source) = source else {
      return (From::Nothing, whole);
    };
    let from = if source.facts.is_photo() {
      let read = self
        .photos
        .as_ref()
        .and_then(|r| photo(r, &source.path, size).ok());
      read.map(From::Still)
    } else {
      let film = |pictures| From::Film {
        pictures,
        last: Vec::new(),
      };
      Pictures::open(&source.path, size).ok().map(film)
    };
    (from.unwrap_or(From::Nothing), whole)
  }
}

/// Nothing under it is seen.
fn covers(p: &Project, clip: &Clip, at: Us, frame: (f32, f32)) -> bool {
  let full = p.source(clip.source).and_then(|s| s.facts.video);
  // A photo may have holes, and a title has.
  let Some((w, h, _)) = full.filter(|_| !p.is_still(clip)) else {
    return false;
  };
  let place = clip.place.sane();
  clip.level(at) >= 0.999 && place.rect(fitting((w, h), frame), frame).covers(frame)
}

/// How large a picture is in the frame at a scale of 1, and the size it is
/// read at: as large as it is seen, but no larger than it is, if that is
/// larger than the frame.
fn wanted(source: Option<&Source>, frame: (u32, u32), scale: f32) -> ((f32, f32), (u32, u32)) {
  let video = source.and_then(|s| s.facts.video);
  let Some((w, h, _)) = video else {
    // A title: drawn anew for each scale.
    return ((1.0, 1.0), (frame.0, (scale * 4096.0) as u32));
  };
  let whole = fitting((w, h), (frame.0 as f32, frame.1 as f32));
  // At a scale of 1 it is laid in without being resized.
  let usual = plan::fit((w, h), frame);
  let most = (w as f32 / whole.0).max(1.0);
  let most = most.min(MOST / whole.0.max(whole.1)).max(1.0);
  let scale = scale.min(most);
  if (scale - 1.0).abs() < 1e-4 {
    return (whole, usual);
  }
  let side = |v: f32| ((v * scale / 2.0).ceil() as u32 * 2).max(2);
  (whole, (side(whole.0), side(whole.1)))
}
