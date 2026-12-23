//! The timeline: files brought in, tracks, and the clips on them. Times are
//! whole microseconds, so that cuts stay exactly where they were made.

use std::path::PathBuf;
use std::sync::Arc;

use crate::place::Place;

/// A time, or a length of time, in microseconds.
pub type Us = i64;

pub const SECOND: Us = 1_000_000;
/// Nothing is shorter than this: a frame at 50 per second.
pub const SHORTEST: Us = SECOND / 50;
/// So long a photo or a title is seen at first.
pub const STILL: Us = 5 * SECOND;
/// So many steps can be taken back.
const UNDOS: usize = 200;

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Facts {
  pub length: Us,
  /// Pictures: how large, and how many a second. A photo has none: it lasts
  /// as long as it is told to.
  pub video: Option<(u32, u32, f32)>,
  /// Sound: how many samples a second, and channels, of its first track.
  pub audio: Option<(u32, u16)>,
  /// How many tracks of sound it has, such as a game's and a voice.
  pub sounds: u8,
}

impl Facts {
  /// A photo, so large.
  #[must_use]
  pub fn photo((wide, high): (u32, u32)) -> Self {
    Self {
      video: Some((wide, high, 0.0)),
      ..Self::default()
    }
  }

  #[must_use]
  pub fn is_photo(&self) -> bool {
    self.video.is_some_and(|(_, _, fps)| fps <= 0.0)
  }
}

/// A file brought in.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
  pub id: u32,
  pub path: PathBuf,
  pub facts: Facts,
}

/// What a track holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
  Video,
  Audio,
}

/// How a title stands out from what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
  Plain,
  #[default]
  Shadow,
  /// On a dark plate.
  Plate,
}

impl Style {
  pub const ALL: [Self; 3] = [Self::Plain, Self::Shadow, Self::Plate];
}

/// Words over the picture.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Title {
  pub text: String,
  pub style: Style,
  /// Red, green and blue, as `0xRRGGBB`.
  pub color: u32,
}

/// A piece of a file on a track.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Clip {
  pub id: u32,
  /// The file; none, 0, for a title.
  pub source: u32,
  /// Where it begins on the timeline.
  pub start: Us,
  /// Where in its file it begins.
  pub from: Us,
  pub len: Us,
  /// Louder or quieter, in decibels.
  pub gain: f32,
  /// How long its sound comes up at the start, and goes down at the end. A
  /// picture fades from and to what is under it, or black.
  pub fade_in: Us,
  pub fade_out: Us,
  /// The clips cut from the same place of one file, such as a video's picture
  /// and its sound, share this: they move and are cut together.
  pub link: Option<u32>,
  /// Which of the file's tracks of sound it plays, from 0.
  pub stream: u8,
  /// Where its picture is in the frame.
  pub place: Place,
  /// It is no file's, but these words.
  pub title: Option<Arc<Title>>,
}

impl Clip {
  #[must_use]
  pub fn end(&self) -> Us {
    self.start + self.len
  }

  /// Where a time of the timeline is in its file.
  #[must_use]
  pub fn source_time(&self, at: Us) -> Us {
    self.from + (at - self.start)
  }

  /// How much of it is heard or seen at a time of the timeline, from its
  /// fades and gain: 1 is as it is.
  #[must_use]
  pub fn level(&self, at: Us) -> f32 {
    let into = (at - self.start) as f32;
    let left = (self.end() - at) as f32;
    let up = if self.fade_in > 0 {
      (into / self.fade_in as f32).clamp(0.0, 1.0)
    } else {
      1.0
    };
    let down = if self.fade_out > 0 {
      (left / self.fade_out as f32).clamp(0.0, 1.0)
    } else {
      1.0
    };
    up.min(down)
  }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
  pub id: u32,
  pub lane: Lane,
  /// In order, none over another.
  pub clips: Vec<Clip>,
  pub muted: bool,
}

impl Track {
  pub(crate) fn new(id: u32, lane: Lane) -> Self {
    Self {
      id,
      lane,
      clips: Vec::new(),
      muted: false,
    }
  }

  /// Whether a stretch of it is free, but for these clips.
  #[must_use]
  pub fn free(&self, start: Us, end: Us, but: &[u32]) -> bool {
    self
      .clips
      .iter()
      .filter(|c| !but.contains(&c.id))
      .all(|c| c.end() <= start || c.start >= end)
  }

  pub(crate) fn sort(&mut self) {
    self.clips.sort_by_key(|c| c.start);
  }
}

/// Which edge of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
  Start,
  End,
}

/// The whole of what is being made.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Project {
  pub sources: Vec<Source>,
  /// Pictures first, the lowest first: a higher one covers a lower one.
  /// Sound after them, all heard together.
  pub tracks: Vec<Track>,
  /// The frame's shape, such as 9 by 16; none: as the first video's.
  pub shape: Option<(u32, u32)>,
  next: u32,
}

impl Project {
  #[must_use]
  pub fn new() -> Self {
    let mut p = Self::default();
    p.add_track(Lane::Video);
    p.add_track(Lane::Audio);
    p
  }

  /// As it was sent elsewhere.
  #[must_use]
  pub fn from_parts(sources: Vec<Source>, tracks: Vec<Track>, next: u32) -> Self {
    Self {
      sources,
      tracks,
      shape: None,
      next,
    }
  }

  /// The number the next new thing gets after.
  #[must_use]
  pub fn next_id(&self) -> u32 {
    self.next
  }

  fn id(&mut self) -> u32 {
    self.next += 1;
    self.next
  }

  /// A new, empty track, above the others of its kind.
  pub fn add_track(&mut self, lane: Lane) -> u32 {
    let id = self.id();
    let at = match lane {
      Lane::Video => self.tracks.iter().filter(|t| t.lane == Lane::Video).count(),
      Lane::Audio => self.tracks.len(),
    };
    self.tracks.insert(at, Track::new(id, lane));
    id
  }

  /// Takes away empty tracks, but keeps one of each kind.
  pub fn tidy(&mut self) {
    for lane in [Lane::Video, Lane::Audio] {
      let mut one = self
        .tracks
        .iter()
        .any(|t| t.lane == lane && !t.clips.is_empty());
      self.tracks.retain(|t| {
        if t.lane != lane || !t.clips.is_empty() {
          return true;
        }
        !std::mem::replace(&mut one, true)
      });
    }
  }

  pub fn add_source(&mut self, path: PathBuf, facts: Facts) -> u32 {
    if let Some(s) = self.sources.iter().find(|s| s.path == path) {
      return s.id;
    }
    let id = self.id();
    self.sources.push(Source { id, path, facts });
    id
  }

  #[must_use]
  pub fn source(&self, id: u32) -> Option<&Source> {
    self.sources.iter().find(|s| s.id == id)
  }

  /// When the last clip ends.
  #[must_use]
  pub fn length(&self) -> Us {
    let ends = self
      .tracks
      .iter()
      .flat_map(|t| t.clips.iter().map(Clip::end));
    ends.max().unwrap_or(0)
  }

  #[must_use]
  pub fn clip(&self, id: u32) -> Option<(&Track, &Clip)> {
    self
      .tracks
      .iter()
      .find_map(|t| t.clips.iter().find(|c| c.id == id).map(|c| (t, c)))
  }

  fn clip_mut(&mut self, id: u32) -> Option<&mut Clip> {
    let all = self.tracks.iter_mut().flat_map(|t| t.clips.iter_mut());
    all.into_iter().find(|c| c.id == id)
  }

  /// Whether the same is on it, whatever was tried and taken back since.
  #[must_use]
  pub fn is_as(&self, other: &Self) -> bool {
    self.sources == other.sources && self.tracks == other.tracks && self.shape == other.shape
  }

  /// These clips and those linked to them.
  #[must_use]
  pub fn with_links(&self, ids: &[u32]) -> Vec<u32> {
    let links: Vec<u32> = ids.iter().filter_map(|id| self.clip(*id)?.1.link).collect();
    let all = self.tracks.iter().flat_map(|t| &t.clips);
    let mut out: Vec<u32> = all
      .filter(|c| ids.contains(&c.id) || c.link.is_some_and(|l| links.contains(&l)))
      .map(|c| c.id)
      .collect();
    out.sort_unstable();
    out.dedup();
    out
  }

  /// The first track of a kind, from `from` up, with room for so long at
  /// `at`; a new one if none has.
  fn room(&mut self, lane: Lane, at: Us, len: Us, from: usize) -> usize {
    let found = (from..self.tracks.len())
      .find(|i| self.tracks[*i].lane == lane && self.tracks[*i].free(at, at + len, &[]));
    if let Some(i) = found {
      return i;
    }
    let id = self.add_track(lane);
    self.tracks.iter().position(|t| t.id == id).unwrap_or(0)
  }

  /// Puts a whole file on the timeline at `at`: its picture and each of its
  /// tracks of sound, each on a track of its own, linked. `near` says which
  /// track to try first. Gives the new clips.
  pub fn place(&mut self, source: u32, at: Us, near: Option<u32>) -> Vec<u32> {
    let Some(facts) = self.source(source).map(|s| s.facts) else {
      return Vec::new();
    };
    let len = if facts.is_photo() {
      STILL
    } else {
      facts.length.max(SHORTEST)
    };
    let at = at.max(0);
    let sounds = if facts.audio.is_some() {
      facts.sounds.max(1)
    } else {
      0
    };
    let parts = usize::from(facts.video.is_some()) + usize::from(sounds);
    let link = (parts > 1).then(|| self.id());
    let near = near.and_then(|id| self.tracks.iter().position(|t| t.id == id));
    let mut wanted: Vec<(Lane, u8)> = Vec::new();
    if facts.video.is_some() {
      wanted.push((Lane::Video, 0));
    }
    wanted.extend((0..sounds).map(|n| (Lane::Audio, n)));
    let mut made = Vec::new();
    let mut after = None;
    for (lane, stream) in wanted {
      let first = near.filter(|i| self.tracks[*i].lane == lane).unwrap_or(0);
      // A file's later tracks of sound go below its first.
      let first = after.map_or(first, |a: usize| first.max(a + 1));
      let track = self.room(lane, at, len, first);
      if lane == Lane::Audio {
        after = Some(track);
      }
      let id = self.id();
      let clip = Clip {
        id,
        source,
        start: at,
        len,
        link,
        stream,
        ..Clip::default()
      };
      self.tracks[track].clips.push(clip);
      self.tracks[track].sort();
      made.push(id);
    }
    made
  }

  /// Puts a title on the timeline at `at`, above all there is then.
  pub fn place_title(&mut self, title: Title, at: Us) -> u32 {
    let (at, end) = (at.max(0), at.max(0) + STILL);
    let is_free = |t: &Track| t.free(at, end, &[]);
    let videos = self.tracks.iter().take_while(|t| t.lane == Lane::Video);
    let above = videos.enumerate().filter(|(_, t)| !is_free(t)).last();
    let track = self.room(Lane::Video, at, STILL, above.map_or(0, |(i, _)| i + 1));
    let id = self.id();
    let clip = Clip {
      id,
      start: at,
      len: STILL,
      title: Some(Arc::new(title)),
      ..Clip::default()
    };
    self.tracks[track].clips.push(clip);
    self.tracks[track].sort();
    id
  }

  /// It doesn't move and lasts as long as it is told to: a photo or a title.
  #[must_use]
  pub fn is_still(&self, c: &Clip) -> bool {
    c.title.is_some() || self.source(c.source).is_some_and(|s| s.facts.is_photo())
  }

  /// Cuts in two, at `at`, these clips, or every clip there if none are
  /// named. Gives the new right halves.
  pub fn split(&mut self, at: Us, only: &[u32]) -> Vec<u32> {
    let only = if only.is_empty() {
      Vec::new()
    } else {
      self.with_links(only)
    };
    let mut links: Vec<(u32, u32)> = Vec::new();
    let mut made = Vec::new();
    for t in 0..self.tracks.len() {
      let cut: Vec<usize> = (0..self.tracks[t].clips.len())
        .filter(|i| {
          let c = &self.tracks[t].clips[*i];
          (only.is_empty() || only.contains(&c.id))
            && at - c.start >= SHORTEST
            && c.end() - at >= SHORTEST
        })
        .collect();
      for i in cut.into_iter().rev() {
        let id = self.id();
        let old = &mut self.tracks[t].clips[i];
        let mut right = old.clone();
        let keep = at - old.start;
        old.len = keep;
        old.fade_out = 0;
        right.id = id;
        right.start = at;
        right.from += keep;
        right.len -= keep;
        right.fade_in = 0;
        // The halves of linked clips are linked anew, with each other.
        if let Some(link) = right.link {
          let new = if let Some((_, new)) = links.iter().find(|(was, _)| *was == link) {
            *new
          } else {
            self.next += 1;
            links.push((link, self.next));
            self.next
          };
          right.link = Some(new);
        }
        self.tracks[t].clips.insert(i + 1, right);
        made.push(id);
      }
    }
    made
  }

  /// Takes these clips, and those linked to them, away. With `ripple`, what
  /// comes after them on their tracks moves up into the space.
  pub fn remove(&mut self, ids: &[u32], ripple: bool) {
    let ids = self.with_links(ids);
    for t in &mut self.tracks {
      let gone: Vec<(Us, Us)> = t
        .clips
        .iter()
        .filter(|c| ids.contains(&c.id))
        .map(|c| (c.start, c.len))
        .collect();
      t.clips.retain(|c| !ids.contains(&c.id));
      if ripple {
        for c in &mut t.clips {
          let before: Us = gone
            .iter()
            .filter(|(start, _)| *start < c.start)
            .map(|(_, len)| *len)
            .sum();
          c.start -= before;
        }
      }
    }
    self.tidy();
  }

  /// Moves clips, with those linked, by `by` along the timeline and `up`
  /// tracks of their kind (more than 0 is higher for pictures, lower for
  /// sound, as they are drawn). They go as far as they can without covering
  /// another clip. Gives how far they went.
  pub fn shift(&mut self, ids: &[u32], by: Us, up: isize) -> Us {
    let ids = self.with_links(ids);
    let moving: Vec<(usize, Clip)> = self
      .tracks
      .iter()
      .enumerate()
      .flat_map(|(t, track)| {
        let ours = track.clips.iter().filter(|c| ids.contains(&c.id));
        ours.map(move |c| (t, c.clone()))
      })
      .collect();
    if moving.is_empty() {
      return 0;
    }
    let to_track = |p: &Self, t: usize| p.neighbor(t, up).unwrap_or(t);
    let targets: Vec<usize> = moving.iter().map(|(t, _)| to_track(self, *t)).collect();
    let by = self.allowed(&moving, &targets, &ids, by);
    let fits = moving
      .iter()
      .zip(&targets)
      .all(|((_, c), t)| self.tracks[*t].free(c.start + by, c.end() + by, &ids));
    let targets: Vec<usize> = if fits {
      targets
    } else {
      moving.iter().map(|(t, _)| *t).collect()
    };
    let by = if fits {
      by
    } else {
      self.allowed(&moving, &targets, &ids, by)
    };
    for t in &mut self.tracks {
      t.clips.retain(|c| !ids.contains(&c.id));
    }
    for ((_, mut c), t) in moving.into_iter().zip(targets) {
      c.start += by;
      self.tracks[t].clips.push(c);
      self.tracks[t].sort();
    }
    by
  }

  /// The track `up` of the same kind from `t`, as drawn.
  fn neighbor(&self, t: usize, up: isize) -> Option<usize> {
    let lane = self.tracks.get(t)?.lane;
    let same: Vec<usize> = (0..self.tracks.len())
      .filter(|i| self.tracks[*i].lane == lane)
      .collect();
    let here = same.iter().position(|i| *i == t)?;
    // Sound is drawn downward from the first, pictures upward.
    let step = if lane == Lane::Video { up } else { -up };
    let there = here.checked_add_signed(step)?;
    same.get(there).copied()
  }

  /// How far of `by` the clips can go on those tracks without covering
  /// others or going before the start.
  fn allowed(&self, moving: &[(usize, Clip)], targets: &[usize], ids: &[u32], by: Us) -> Us {
    let mut by = by;
    for ((_, c), t) in moving.iter().zip(targets) {
      by = by.max(-c.start);
      let others = self.tracks[*t]
        .clips
        .iter()
        .filter(|o| !ids.contains(&o.id));
      for o in others {
        if by >= 0 && o.start >= c.end() {
          by = by.min(o.start - c.end());
        } else if by < 0 && o.end() <= c.start {
          by = by.max(o.end() - c.start);
        } else if o.start < c.end() + by && o.end() > c.start + by {
          // Already in the way where it is: it stays.
          by = 0;
        }
      }
    }
    by
  }

  /// Moves an edge of a clip, and of those linked that share it, by `by`,
  /// as far as its file and the clips beside it allow. Gives how far.
  pub fn trim(&mut self, id: u32, edge: Edge, by: Us) -> Us {
    let Some((_, clip)) = self.clip(id) else {
      return 0;
    };
    let clip = clip.clone();
    let edge_at = |c: &Clip| match edge {
      Edge::Start => c.start,
      Edge::End => c.end(),
    };
    let together: Vec<u32> = self
      .with_links(&[id])
      .into_iter()
      .filter(|o| {
        self
          .clip(*o)
          .is_some_and(|(_, c)| edge_at(c) == edge_at(&clip))
      })
      .collect();
    let mut by = by;
    for o in &together {
      if let Some((track, c)) = self.clip(*o) {
        by = self.room_to_trim(track, c, edge, by);
      }
    }
    let still = self.is_still(&clip);
    for o in together {
      if let Some(c) = self.clip_mut(o) {
        match edge {
          Edge::Start => {
            c.start += by;
            c.from += if still { 0 } else { by };
            c.len -= by;
          }
          Edge::End => c.len += by,
        }
        c.fade_in = c.fade_in.min(c.len);
        c.fade_out = c.fade_out.min(c.len - c.fade_in);
      }
    }
    by
  }

  fn room_to_trim(&self, track: &Track, c: &Clip, edge: Edge, by: Us) -> Us {
    // How much there is before and after what is seen of it.
    let (before, after) = if self.is_still(c) {
      (Us::MAX, Us::MAX)
    } else {
      let length = self.source(c.source).map_or(Us::MAX, |s| s.facts.length);
      (c.from, length - c.from - c.len)
    };
    let others = track.clips.iter().filter(|o| o.id != c.id);
    match edge {
      Edge::Start => {
        let other = others.filter(|o| o.end() <= c.start).map(Clip::end).max();
        let least = (-before).max(other.unwrap_or(0) - c.start).max(-c.start);
        by.clamp(least.min(0), (c.len - SHORTEST).max(0))
      }
      Edge::End => {
        let other = others.filter(|o| o.start >= c.end()).map(|o| o.start).min();
        let most = after.min(other.map_or(Us::MAX, |a| a - c.end()));
        by.clamp(SHORTEST - c.len, most.max(0))
      }
    }
  }

  /// Changes clips, and those linked to them, in place.
  pub fn change(&mut self, ids: &[u32], how: impl FnMut(&mut Clip)) {
    self.change_only(&self.with_links(ids), how);
  }

  /// The sound among these clips; or, where only pictures were chosen, the
  /// sound that goes with them. A voice is chosen without the game that was
  /// recorded with it.
  #[must_use]
  pub fn sounds(&self, ids: &[u32]) -> Vec<u32> {
    let only = |ids: &[u32]| -> Vec<u32> {
      let is_sound = |id: &u32| self.clip(*id).is_some_and(|(t, _)| t.lane == Lane::Audio);
      ids.iter().copied().filter(is_sound).collect()
    };
    let chosen = only(ids);
    if chosen.is_empty() {
      only(&self.with_links(ids))
    } else {
      chosen
    }
  }

  /// Sets how loud these clips' sound is.
  pub fn set_gain(&mut self, ids: &[u32], gain: f32) {
    self.change_only(&self.sounds(ids), |c| c.gain = gain);
  }

  /// Changes just these clips in place.
  pub fn change_only(&mut self, ids: &[u32], mut how: impl FnMut(&mut Clip)) {
    for id in ids {
      if let Some(c) = self.clip_mut(*id) {
        how(c);
        c.fade_in = c.fade_in.clamp(0, c.len);
        c.fade_out = c.fade_out.clamp(0, c.len - c.fade_in);
      }
    }
  }

  /// Takes clips apart from those they were linked to.
  pub fn unlink(&mut self, ids: &[u32]) {
    for id in self.with_links(ids) {
      if let Some(c) = self.clip_mut(id) {
        c.link = None;
      }
    }
  }

  /// The nearest place to snap to within `near`: the start, the edges of
  /// clips not being moved, and `also`.
  #[must_use]
  pub fn snap(&self, at: Us, near: Us, but: &[u32], also: &[Us]) -> Option<Us> {
    let edges = self
      .tracks
      .iter()
      .flat_map(|t| &t.clips)
      .filter(|c| !but.contains(&c.id))
      .flat_map(|c| [c.start, c.end()]);
    let all = edges.chain(also.iter().copied()).chain([0]);
    all
      .filter(|e| (e - at).abs() <= near)
      .min_by_key(|e| (e - at).abs())
  }

  /// What is seen at a time, the highest first: each covers those after it.
  pub fn seen_at(&self, at: Us) -> impl Iterator<Item = &Clip> {
    let video = self
      .tracks
      .iter()
      .filter(|t| t.lane == Lane::Video && !t.muted);
    video
      .rev()
      .filter_map(move |t| t.clips.iter().find(|c| c.start <= at && at < c.end()))
  }

  /// There is something to see in it.
  #[must_use]
  pub fn has_pictures(&self) -> bool {
    let mut video = self.tracks.iter().filter(|t| t.lane == Lane::Video);
    video.any(|t| !t.clips.is_empty())
  }

  /// The pieces of sound heard between two times, each with its gain.
  #[must_use]
  pub fn heard(&self, start: Us, end: Us) -> Vec<&Clip> {
    let audio = self
      .tracks
      .iter()
      .filter(|t| t.lane == Lane::Audio && !t.muted);
    audio
      .flat_map(|t| &t.clips)
      .filter(|c| c.start < end && c.end() > start)
      .collect()
  }

  /// The same, with only one track of sound heard.
  #[must_use]
  pub fn only_sound(&self, track: u32) -> Self {
    let mut p = self.clone();
    for t in &mut p.tracks {
      if t.lane == Lane::Audio && t.id != track {
        t.clips.clear();
      }
    }
    p
  }
}

/// Steps back and forth through changes.
#[derive(Debug, Default)]
pub struct History {
  back: Vec<Project>,
  forth: Vec<Project>,
}

impl History {
  /// Before a change: how it was.
  pub fn keep(&mut self, was: &Project) {
    self.back.push(was.clone());
    if self.back.len() > UNDOS {
      self.back.remove(0);
    }
    self.forth.clear();
  }

  /// Forgets the last kept, when nothing changed after all.
  pub fn drop_last(&mut self, now: &Project) {
    if self.back.last() == Some(now) {
      self.back.pop();
    }
  }

  pub fn undo(&mut self, now: &mut Project) -> bool {
    let Some(was) = self.back.pop() else {
      return false;
    };
    self.forth.push(turn_to(now, was));
    true
  }

  pub fn redo(&mut self, now: &mut Project) -> bool {
    let Some(next) = self.forth.pop() else {
      return false;
    };
    self.back.push(turn_to(now, next));
    true
  }
}

/// Goes to how it was or will be, and gives how it is. Numbers given out
/// meanwhile stay used: what is kept by number, such as a file's thumbnails,
/// never meets another thing under it.
fn turn_to(now: &mut Project, to: Project) -> Project {
  let was = std::mem::replace(now, to);
  now.next = now.next.max(was.next);
  was
}

#[cfg(test)]
mod tests {
  use super::*;

  fn video(seconds: i64) -> Facts {
    Facts {
      length: seconds * SECOND,
      video: Some((1920, 1080, 30.0)),
      audio: Some((48_000, 2)),
      sounds: 1,
    }
  }

  fn song(seconds: i64) -> Facts {
    Facts {
      length: seconds * SECOND,
      video: None,
      audio: Some((44_100, 2)),
      sounds: 1,
    }
  }

  fn clips(p: &Project, lane: Lane) -> Vec<(Us, Us)> {
    let t = p.tracks.iter().find(|t| t.lane == lane).expect("a track");
    t.clips
      .iter()
      .map(|c| (c.start / SECOND, c.end() / SECOND))
      .collect()
  }

  #[test]
  fn a_video_comes_as_picture_and_sound_linked() {
    let mut p = Project::new();
    let s = p.add_source("a.mp4".into(), video(10));
    let made = p.place(s, 0, None);
    assert_eq!(made.len(), 2);
    assert_eq!(p.with_links(&made[..1]), made);
    assert_eq!(p.length(), 10 * SECOND);
    // Again at the same place: on new tracks, as nothing is covered.
    p.place(s, 0, None);
    assert_eq!(p.tracks.len(), 4);
    assert_eq!(p.add_source("a.mp4".into(), video(10)), s, "once only");
  }

  #[test]
  fn cutting_makes_halves_that_go_on_where_they_were() {
    let mut p = Project::new();
    let s = p.add_source("a.mp4".into(), video(10));
    p.place(s, 0, None);
    let right = p.split(4 * SECOND, &[]);
    assert_eq!(right.len(), 2);
    assert_eq!(clips(&p, Lane::Video), [(0, 4), (4, 10)]);
    let (_, c) = p.clip(right[0]).expect("the right half");
    assert_eq!(c.from, 4 * SECOND);
    // The right halves are linked to each other, not to the left ones.
    assert_eq!(p.with_links(&right[..1]), {
      let mut r = right.clone();
      r.sort_unstable();
      r
    });
    // Too near an edge: nothing.
    assert_eq!(p.split(4 * SECOND + 1, &[]), Vec::<u32>::new());
  }

  #[test]
  fn taking_away_leaves_a_gap_or_closes_it() {
    let mut p = Project::new();
    let s = p.add_source("a.mp4".into(), video(10));
    p.place(s, 0, None);
    let right = p.split(4 * SECOND, &[]);
    p.split(7 * SECOND, &[]);
    let mut gap = p.clone();
    gap.remove(&right[..1], false);
    assert_eq!(clips(&gap, Lane::Video), [(0, 4), (7, 10)]);
    p.remove(&right[..1], true);
    assert_eq!(clips(&p, Lane::Video), [(0, 4), (4, 7)]);
    assert_eq!(clips(&p, Lane::Audio), [(0, 4), (4, 7)], "linked sound too");
  }

  #[test]
  fn clips_move_until_they_touch_another() {
    let mut p = Project::new();
    let s = p.add_source("a.mp3".into(), song(5));
    let a = p.place(s, 0, None)[0];
    let b = p.place(s, 8 * SECOND, None)[0];
    assert_eq!(p.shift(&[a], 2 * SECOND, 0), 2 * SECOND);
    assert_eq!(p.shift(&[a], 9 * SECOND, 0), SECOND, "stops at the next");
    assert_eq!(clips(&p, Lane::Audio), [(3, 8), (8, 13)]);
    assert_eq!(p.shift(&[b], 30 * SECOND, 0), 30 * SECOND);
    assert_eq!(
      p.shift(&[a], -9 * SECOND, 0),
      -3 * SECOND,
      "not before the start"
    );
    // Onto another track, where it is free.
    p.add_track(Lane::Audio);
    p.shift(&[b], -38 * SECOND, -1);
    let second = &p.tracks[2];
    assert_eq!(second.clips.len(), 1);
    assert_eq!(second.clips[0].start, 0);
  }

  #[test]
  fn edges_go_no_further_than_the_file_and_the_neighbors() {
    let mut p = Project::new();
    let s = p.add_source("a.mp4".into(), video(10));
    p.place(s, 0, None);
    let right = p.split(5 * SECOND, &[])[0];
    let left = p.tracks[0].clips[0].id;
    // The end of the left half can't grow into the right one.
    assert_eq!(p.trim(left, Edge::End, SECOND), 0);
    assert_eq!(p.trim(left, Edge::End, -2 * SECOND), -2 * SECOND);
    // Now it can, but not past where the right one starts.
    assert_eq!(p.trim(left, Edge::End, 5 * SECOND), 2 * SECOND);
    // The right one can't start before its file does... it starts at 5 s of
    // it, and its neighbor ends at 5 s, so not at all.
    assert_eq!(p.trim(right, Edge::Start, -SECOND), 0);
    assert_eq!(p.trim(right, Edge::Start, 2 * SECOND), 2 * SECOND);
    assert_eq!(p.trim(right, Edge::End, SECOND), 0, "the file ends");
    // Never shorter than a frame.
    let got = p.trim(right, Edge::Start, 30 * SECOND);
    let (_, c) = p.clip(right).expect("still there");
    assert_eq!(c.len, SHORTEST, "went {got}");
    // Linked sound followed.
    let sound = p
      .tracks
      .iter()
      .find(|t| t.lane == Lane::Audio)
      .expect("sound");
    assert_eq!(sound.clips[1].len, SHORTEST);
  }

  #[test]
  fn the_highest_picture_is_seen_and_all_sound_is_heard() {
    let mut p = Project::new();
    let a = p.add_source("a.mp4".into(), video(10));
    let b = p.add_source("b.mp4".into(), video(2));
    p.place(a, 0, None);
    p.place(b, 3 * SECOND, None);
    let seen = |p: &Project, at: Us| p.seen_at(at).map(|c| c.source).collect::<Vec<_>>();
    assert_eq!(seen(&p, SECOND), [a]);
    assert_eq!(seen(&p, 4 * SECOND), [b, a]);
    assert_eq!(seen(&p, 11 * SECOND), Vec::<u32>::new());
    assert_eq!(p.heard(3 * SECOND, 4 * SECOND).len(), 2);
    p.tracks[1].muted = true;
    assert_eq!(seen(&p, 4 * SECOND), [a], "hidden");
  }

  #[test]
  fn photos_and_titles_last_as_long_as_they_are_told_to() {
    let mut p = Project::new();
    let s = p.add_source("a.jpg".into(), Facts::photo((4000, 3000)));
    let photo = p.place(s, 10 * SECOND, None)[0];
    assert_eq!(clips(&p, Lane::Video), [(10, 15)]);
    assert_eq!(p.trim(photo, Edge::End, 60 * SECOND), 60 * SECOND);
    assert_eq!(p.trim(photo, Edge::Start, -20 * SECOND), -10 * SECOND);
    let (_, c) = p.clip(photo).expect("there");
    assert_eq!((c.start, c.end(), c.from), (0, 75 * SECOND, 0));
    // A title goes above what is there, and next to another title.
    let title = |text: &str| Title {
      text: text.into(),
      ..Title::default()
    };
    let one = p.place_title(title("One"), 2 * SECOND);
    let two = p.place_title(title("Two"), 20 * SECOND);
    let over = p.place_title(title("Over"), 4 * SECOND);
    let track = |id| p.clip(id).map(|(t, _)| t.id);
    assert_eq!(track(one), track(two));
    assert_ne!(track(one), track(photo));
    let seen: Vec<u32> = p.seen_at(5 * SECOND).map(|c| c.id).collect();
    assert_eq!(seen, [over, one, photo]);
    // A title beyond everything needs no track of its own.
    let far = p.place_title(title("End"), 100 * SECOND);
    assert_eq!(
      p.clip(far).map(|(t, _)| t.id),
      p.clip(photo).map(|(t, _)| t.id)
    );
  }

  #[test]
  fn fades_shape_the_level() {
    let c = Clip {
      len: 10 * SECOND,
      fade_in: 2 * SECOND,
      fade_out: 4 * SECOND,
      ..Clip::default()
    };
    assert!((c.level(SECOND) - 0.5).abs() < 1e-6);
    assert!((c.level(5 * SECOND) - 1.0).abs() < 1e-6);
    assert!((c.level(8 * SECOND) - 0.5).abs() < 1e-6);
  }

  #[test]
  fn changes_can_be_taken_back_and_done_again() {
    let mut p = Project::new();
    let mut h = History::default();
    let s = p.add_source("a.mp3".into(), song(5));
    h.keep(&p);
    p.place(s, 0, None);
    let placed = p.clone();
    assert!(h.undo(&mut p));
    assert_eq!(p.length(), 0);
    assert!(h.redo(&mut p));
    assert_eq!(p, placed);
    assert!(!h.redo(&mut p));
  }

  #[test]
  fn a_number_is_never_given_twice() {
    let mut p = Project::new();
    let mut h = History::default();
    let empty = p.clone();
    h.keep(&p);
    let s = p.add_source("a.mp3".into(), song(5));
    let first = p.place(s, 0, None);
    assert!(h.undo(&mut p));
    assert!(p.is_as(&empty), "nothing is different to the user");
    let other = p.add_source("b.mp3".into(), song(5));
    assert_ne!(other, s);
    assert!(p.place(other, 0, None).iter().all(|c| !first.contains(c)));
  }

  #[test]
  fn a_voice_is_made_louder_without_the_game() {
    let mut p = Project::new();
    let two = Facts {
      sounds: 2,
      ..video(10)
    };
    let s = p.add_source("game.mp4".into(), two);
    let made = p.place(s, 0, None);
    let gains = |p: &Project| -> Vec<i32> {
      let of = |id: &u32| p.clip(*id).map_or(0.0, |(_, c)| c.gain);
      made.iter().map(of).map(|g| g as i32).collect()
    };
    p.set_gain(&made[2..], 6.0);
    assert_eq!(gains(&p), [0, 0, 6], "just the one chosen");
    p.set_gain(&made[..1], 3.0);
    assert_eq!(gains(&p), [0, 3, 3], "the picture stands for its sound");
  }

  #[test]
  fn snapping_finds_the_nearest_edge() {
    let mut p = Project::new();
    let s = p.add_source("a.mp3".into(), song(5));
    let a = p.place(s, 0, None)[0];
    assert_eq!(p.snap(5 * SECOND + 300, 1000, &[], &[]), Some(5 * SECOND));
    assert_eq!(p.snap(5 * SECOND + 300, 1000, &[a], &[]), None);
    assert_eq!(
      p.snap(7 * SECOND, 1000, &[], &[7 * SECOND + 10]),
      Some(7 * SECOND + 10)
    );
  }

  #[test]
  fn empty_tracks_go_but_one_of_each_stays() {
    let mut p = Project::new();
    p.add_track(Lane::Video);
    p.add_track(Lane::Audio);
    p.tidy();
    assert_eq!(p.tracks.len(), 2);
  }
}
