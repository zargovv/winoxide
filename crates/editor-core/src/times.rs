//! What files say about their times and Windows gets wrong: where the tracks
//! of an MP4 or MOV begin, and how fast the pictures of an MKV go.
//!
//! An MP4 may say that a track
//! starts later than its first piece: where pictures are stored out of order,
//! where an encoder of sound needed a run-up, or where something was cut off
//! without writing the file anew. Other players follow that; Windows' reader
//! counts from the first piece, and the picture came after the sound.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::model::{SECOND, Us};

/// Files have a handful of boxes on each level; a broken one shall not keep
/// us busy.
const MOST: usize = 4096;
/// A recording of hours can be in so many fragments, though.
const FRAGMENTS: usize = 1 << 20;
/// Of these the last are looked at: some have one for each track.
const LAST: usize = 16;
/// No list of a fragment's samples is as large.
const LIST: u64 = 1 << 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  Picture,
  Sound,
}

/// A piece of the file: what it is, and where its content is.
struct Piece {
  name: [u8; 4],
  from: u64,
  to: u64,
}

/// A track of pictures or sound.
struct Track {
  /// The file's number of it.
  id: u32,
  kind: Kind,
  /// See [`begins`].
  begins: Us,
  /// The units a second of its times.
  scale: u32,
}

/// Four bytes of a list, as a number; 0 past its end.
fn word(list: &[u8], at: usize) -> u32 {
  let bytes = list.get(at..at + 4).and_then(|b| b.try_into().ok());
  bytes.map_or(0, u32::from_be_bytes)
}

fn to_us(v: f64, scale: u32) -> Us {
  (v * SECOND as f64 / f64::from(scale.max(1))).round() as Us
}

struct Reader<F> {
  file: F,
}

impl<F: Read + Seek> Reader<F> {
  fn bytes<const N: usize>(&mut self, at: u64) -> io::Result<[u8; N]> {
    let mut out = [0; N];
    self.file.seek(SeekFrom::Start(at))?;
    self.file.read_exact(&mut out)?;
    Ok(out)
  }

  fn u32(&mut self, at: u64) -> io::Result<u32> {
    self.bytes(at).map(u32::from_be_bytes)
  }

  fn u64(&mut self, at: u64) -> io::Result<u64> {
    self.bytes(at).map(u64::from_be_bytes)
  }

  /// The pieces between two places, one after the other.
  fn pieces(&mut self, at: u64, end: u64) -> io::Result<Vec<Piece>> {
    self.so_many(at, end, MOST)
  }

  fn so_many(&mut self, mut at: u64, end: u64, most: usize) -> io::Result<Vec<Piece>> {
    let mut out = Vec::new();
    while at + 8 <= end && out.len() < most {
      let name = self.bytes(at + 4)?;
      let (head, size) = match self.u32(at)? {
        0 => (8, end - at),
        1 => (16, self.u64(at + 8)?),
        n => (8, u64::from(n)),
      };
      if size < head || size > end - at {
        break;
      }
      out.push(Piece {
        name,
        from: at + head,
        to: at + size,
      });
      at += size;
    }
    Ok(out)
  }

  fn inside(&mut self, of: &Piece, name: [u8; 4]) -> io::Result<Option<Piece>> {
    let all = self.pieces(of.from, of.to)?;
    Ok(all.into_iter().find(|p| p.name == name))
  }

  /// The units a second of the times of the whole (`mvhd`) or a track (`mdhd`).
  fn scale(&mut self, head: &Piece) -> io::Result<u32> {
    let long = self.bytes::<1>(head.from)? == [1];
    self.u32(head.from + if long { 20 } else { 12 })
  }

  /// What a track holds and where it begins, or none if it is neither
  /// picture nor sound.
  fn track(&mut self, track: &Piece, whole: u32) -> io::Result<Option<Track>> {
    let Some(media) = self.inside(track, *b"mdia")? else {
      return Ok(None);
    };
    let Some(kind) = self.inside(&media, *b"hdlr")? else {
      return Ok(None);
    };
    let kind = match &self.bytes::<4>(kind.from + 8)? {
      b"vide" => Kind::Picture,
      b"soun" => Kind::Sound,
      _ => return Ok(None),
    };
    let Some(head) = self.inside(&media, *b"mdhd")? else {
      return Ok(None);
    };
    let scale = self.scale(&head)?;
    let id = match self.inside(track, *b"tkhd")? {
      Some(head) => {
        let long = self.bytes::<1>(head.from)? == [1];
        self.u32(head.from + if long { 20 } else { 12 })?
      }
      None => 0,
    };
    let edits = match self.inside(track, *b"edts")? {
      Some(edits) => self.inside(&edits, *b"elst")?,
      None => None,
    };
    let begins = match edits {
      Some(edits) => self.begins(&edits, whole, scale)?,
      None => 0,
    };
    Ok(Some(Track {
      id,
      kind,
      begins,
      scale,
    }))
  }

  /// From the list of what is played of a track: nothing for a while, which
  /// is before zero, then a part from some time on. Only that first part
  /// counts.
  fn begins(&mut self, edits: &Piece, whole: u32, own: u32) -> io::Result<Us> {
    let long = self.bytes::<1>(edits.from)? == [1];
    let step = if long { 20 } else { 12 };
    let room = (edits.to - edits.from).saturating_sub(8) / step;
    let count = u64::from(self.u32(edits.from + 4)?).min(room);
    let mut empty: Us = 0;
    for n in 0..count.min(MOST as u64) {
      let at = edits.from + 8 + n * step;
      let (lasts, from) = if long {
        (self.u64(at)? as f64, self.u64(at + 8)?.cast_signed())
      } else {
        let from = self.u32(at + 4)?.cast_signed();
        (f64::from(self.u32(at)?), i64::from(from))
      };
      if from >= 0 {
        return Ok(to_us(from as f64, own).saturating_sub(empty));
      }
      empty = empty.saturating_add(to_us(lasts, whole));
    }
    Ok(empty.saturating_neg())
  }

  /// The tracks, and the file's own description of itself they are from.
  fn all(&mut self) -> io::Result<(Vec<Track>, Vec<Piece>)> {
    let nothing = (Vec::new(), Vec::new());
    let end = self.file.seek(SeekFrom::End(0))?;
    let first: [u8; 4] = self.bytes(4)?;
    if ![b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"].contains(&&first) {
      return Ok(nothing);
    }
    let movie = self.pieces(0, end)?;
    let Some(movie) = movie.into_iter().find(|p| &p.name == b"moov") else {
      return Ok(nothing);
    };
    let inside = self.pieces(movie.from, movie.to)?;
    let whole = match inside.iter().find(|p| &p.name == b"mvhd") {
      Some(head) => self.scale(head)?,
      None => 0,
    };
    let mut out = Vec::new();
    for track in inside.iter().filter(|p| &p.name == b"trak") {
      out.extend(self.track(track, whole)?);
    }
    Ok((out, inside))
  }

  /// How long a file in fragments is, by the last of them; none if it isn't
  /// in fragments.
  fn length(&mut self) -> io::Result<Option<Us>> {
    let (tracks, inside) = self.all()?;
    let Some(more) = inside.iter().find(|p| &p.name == b"mvex") else {
      return Ok(None);
    };
    // How long a sample of each track lasts where nothing else is said.
    let mut usual = Vec::new();
    for p in self.pieces(more.from, more.to)? {
      if &p.name == b"trex" {
        usual.push((self.u32(p.from + 4)?, self.u32(p.from + 12)?));
      }
    }
    let end = self.file.seek(SeekFrom::End(0))?;
    let all = self.so_many(0, end, FRAGMENTS)?;
    let mut length = None;
    let fragments = all.iter().rev().filter(|p| &p.name == b"moof");
    for fragment in fragments.take(LAST) {
      for part in self.pieces(fragment.from, fragment.to)? {
        if &part.name == b"traf"
          && let Some(ends) = self.ends(&part, fragment.from - 8, end, &tracks, &usual)?
        {
          length = length.max(Some(ends));
        }
      }
    }
    Ok(length)
  }

  /// When the last sample of a track's part of a fragment ends that is really
  /// in the file: a recording may have been cut off.
  fn ends(
    &mut self,
    part: &Piece,
    fragment: u64,
    end: u64,
    tracks: &[Track],
    usual: &[(u32, u32)],
  ) -> io::Result<Option<Us>> {
    let inside = self.pieces(part.from, part.to)?;
    let named = |name: &[u8; 4]| inside.iter().find(|p| &p.name == name);
    let (Some(head), Some(since)) = (named(b"tfhd"), named(b"tfdt")) else {
      return Ok(None);
    };
    let (flags, id) = (self.u32(head.from)?, self.u32(head.from + 4)?);
    let Some(track) = tracks.iter().find(|t| t.id == id) else {
      return Ok(None);
    };
    let mut at = head.from + 8;
    let mut data = fragment;
    if flags & 1 != 0 {
      data = self.u64(at)?;
      at += 8;
    }
    at += if flags & 2 != 0 { 4 } else { 0 };
    let mut lasts = usual.iter().find(|(t, _)| *t == id).map_or(0, |u| u.1);
    if flags & 8 != 0 {
      lasts = self.u32(at)?;
      at += 4;
    }
    let size = if flags & 0x10 != 0 { self.u32(at)? } else { 0 };
    let mut time = if self.bytes::<1>(since.from)? == [1] {
      self.u64(since.from + 4)?
    } else {
      u64::from(self.u32(since.from + 4)?)
    };
    let (mut last, mut place) = (None, data);
    for run in inside.iter().filter(|p| &p.name == b"trun") {
      let mut samples = vec![0; (run.to - run.from).min(LIST) as usize];
      self.file.seek(SeekFrom::Start(run.from))?;
      self.file.read_exact(&mut samples)?;
      let (flags, count) = (word(&samples, 0), word(&samples, 4));
      let mut at = 8;
      if flags & 1 != 0 {
        let by = i64::from(word(&samples, at).cast_signed());
        place = data.saturating_add_signed(by);
        at += 4;
      }
      at += if flags & 4 != 0 { 4 } else { 0 };
      // Of each sample, what is said of these four: how long, how large,
      // what kind, and how much later it is shown.
      let has = [0x100, 0x200, 0x400, 0x800].map(|f| flags & f != 0);
      let step = has.iter().filter(|h| **h).count() * 4;
      let most = (samples.len().saturating_sub(at)).checked_div(step);
      for _ in 0..most.map_or(count as usize, |m| m.min(count as usize)) {
        let mut next = |has: bool, or: u32| {
          let value = if has { word(&samples, at) } else { or };
          at += if has { 4 } else { 0 };
          value
        };
        let (lasts, size) = (next(has[0], lasts), next(has[1], size));
        next(has[2], 0);
        let later = next(has[3], 0).cast_signed();
        place = place.saturating_add(u64::from(size));
        if place > end {
          break;
        }
        time = time.saturating_add(u64::from(lasts));
        last = last.max(Some(time.saturating_add_signed(i64::from(later))));
      }
    }
    Ok(last.map(|t| to_us(t as f64, track.scale).saturating_sub(track.begins)))
  }
}

fn reader(path: &Path) -> io::Result<Reader<io::BufReader<File>>> {
  let file = io::BufReader::with_capacity(4096, File::open(path)?);
  Ok(Reader { file })
}

/// How long an MP4 or MOV in fragments is: recorders write such, as they can
/// be read when they were cut off. Windows says what it knew at the beginning,
/// or when the last fragment starts. None for all others.
#[must_use]
pub fn length(path: &Path) -> Option<Us> {
  let length = reader(path).and_then(|mut r| r.length());
  length.ok().flatten().filter(|l| *l > 0)
}

/// The time, as Windows' reader counts, at which a track of the file begins:
/// the first with pictures, or one of those with sound, from 0. Less than 0
/// if it begins later than the file. 0 for what isn't such a file, or can't
/// be understood, and for one in fragments: there Windows does follow what
/// the file says.
#[must_use]
pub fn begins(path: &Path, kind: Kind, which: usize) -> Us {
  let all = reader(path).and_then(|mut r| r.all());
  let (all, inside) = all.unwrap_or_default();
  if inside.iter().any(|p| &p.name == b"mvex") {
    return 0;
  }
  let mut all = all.into_iter().filter(|t| t.kind == kind);
  all.nth(which).map_or(0, |t| t.begins)
}

/// Whether pictures at these times, in any order, come twice as fast as is
/// said: `said` is how many a second, as a fraction.
#[must_use]
pub fn is_half(said: (u32, u32), times: &[Us]) -> bool {
  let (Some(first), Some(last)) = (times.iter().min(), times.iter().max()) else {
    return false;
  };
  // Of a few it can't be told: those that are missing at the end, as they
  // come out of order, count too much.
  if times.len() < 10 || last <= first || said.0 == 0 {
    return false;
  }
  let real = (times.len() - 1) as f64 * SECOND as f64 / (last - first) as f64;
  let said = f64::from(said.0) / f64::from(said.1.max(1));
  (1.7..2.3).contains(&(real / said))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn piece(name: [u8; 4], content: &[u8]) -> Vec<u8> {
    let mut out = (content.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(content);
    out
  }

  fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|w| w.to_be_bytes()).collect()
  }

  /// A track with a list of (how long, from where).
  fn track(kind: [u8; 4], scale: u32, edits: &[(u32, i32)]) -> Vec<u8> {
    let mut handler = words(&[0, 0]);
    handler.extend(kind);
    let head = piece(*b"mdhd", &words(&[0, 0, 0, scale, 0]));
    let media = piece(*b"mdia", &[head, piece(*b"hdlr", &handler)].concat());
    let mut list = words(&[0, edits.len() as u32]);
    for (lasts, from) in edits {
      list.extend(words(&[*lasts, from.cast_unsigned(), 0x1_0000]));
    }
    let list = piece(*b"edts", &piece(*b"elst", &list));
    let inside = if edits.is_empty() {
      media
    } else {
      [list, media].concat()
    };
    piece(*b"trak", &inside)
  }

  fn read(tracks: &[Vec<u8>]) -> Vec<(Kind, Us)> {
    let head = piece(*b"mvhd", &words(&[0, 0, 0, 1000, 0]));
    let movie = piece(*b"moov", &[head, tracks.concat()].concat());
    let file = [piece(*b"ftyp", b"isom"), piece(*b"mdat", &[7; 99]), movie].concat();
    let file = io::Cursor::new(file);
    let (all, _) = Reader { file }.all().expect("a whole file");
    all.into_iter().map(|t| (t.kind, t.begins)).collect()
  }

  #[test]
  fn tracks_begin_where_the_file_says() {
    let all = read(&[
      track(*b"vide", 15360, &[(4000, 1024)]),
      track(*b"text", 1000, &[(4000, 500)]),
      track(*b"soun", 48000, &[(4000, 1024)]),
      track(*b"soun", 48000, &[(478, -1), (4000, 0)]),
      track(*b"soun", 48000, &[]),
    ]);
    let sound = |at| (Kind::Sound, at);
    let all_of_it = [
      (Kind::Picture, 66_667),
      sound(21_333),
      sound(-478_000),
      sound(0),
    ];
    assert_eq!(all, all_of_it);
  }

  /// A file in fragments of two pictures each, half a second long, shown a
  /// quarter later than they are read, 50 bytes each.
  fn in_fragments(many: u32) -> Vec<u8> {
    let mut id = words(&[0, 0, 0, 7, 0]);
    let media = track(*b"vide", 1000, &[(0, 250)]).split_off(8);
    id = piece(*b"trak", &[piece(*b"tkhd", &id), media].concat());
    let more = piece(*b"mvex", &piece(*b"trex", &words(&[0, 7, 1, 500, 0, 0])));
    let head = piece(*b"mvhd", &words(&[0, 0, 0, 1000, 0]));
    let mut out = piece(*b"ftyp", b"isom");
    out.extend(piece(*b"moov", &[head, id, more].concat()));
    for n in 0..many {
      let head = piece(*b"tfhd", &words(&[0x2_0000, 7]));
      let since = piece(*b"tfdt", &words(&[0, n * 1000]));
      // 8 + 8 + 16 + 16 + 36, and the head of what follows.
      let run = piece(*b"trun", &words(&[0xa01, 2, 92, 50, 250, 50, 250]));
      let part = piece(*b"traf", &[head, since, run].concat());
      out.extend(piece(*b"moof", &part));
      out.extend(piece(*b"mdat", &[7; 100]));
    }
    out
  }

  #[test]
  fn a_file_in_fragments_is_as_long_as_what_is_in_it() {
    let length = |bytes: &[u8]| {
      let file = io::Cursor::new(bytes.to_vec());
      Reader { file }.length().expect("can be read")
    };
    let whole = in_fragments(20);
    assert_eq!(length(&whole), Some(20 * SECOND));
    // Cut off in the last picture, then in the one before.
    assert_eq!(length(&whole[..whole.len() - 1]), Some(19_500_000));
    assert_eq!(length(&whole[..whole.len() - 51]), Some(19 * SECOND));
    // One that isn't in fragments.
    let movie = piece(*b"moov", &track(*b"vide", 1000, &[]));
    assert_eq!(length(&[piece(*b"ftyp", b"isom"), movie].concat()), None);
    // Bent anywhere: no panic.
    let whole = in_fragments(2);
    for n in 0..whole.len() {
      for by in [0, 1, 0xff] {
        let mut bent = whole.clone();
        bent[n] = by;
        let _ = Reader {
          file: io::Cursor::new(bent),
        }
        .length();
      }
    }
  }

  #[test]
  fn what_is_broken_or_something_else_begins_at_zero() {
    let read = |bytes: &[u8]| {
      let file = io::Cursor::new(bytes.to_vec());
      let mut reader = Reader { file };
      let _ = reader.length();
      let (all, _) = reader.all().unwrap_or_default();
      all
        .into_iter()
        .map(|t| (t.kind, t.begins))
        .collect::<Vec<_>>()
    };
    assert_eq!(read(b""), []);
    assert_eq!(read(b"\x1a\x45\xdf\xa3 not such a file at all"), []);
    // Cut off anywhere, or with nonsense for a size: no panic, no endless
    // loop.
    let movie = piece(
      *b"moov",
      &track(*b"vide", 0, &[(1, -1), (u32::MAX, i32::MAX)]),
    );
    let whole = [piece(*b"ftyp", b"isom"), movie].concat();
    for n in 0..whole.len() {
      read(&whole[..n]);
      let mut bent = whole.clone();
      bent[n] = 0xff;
      read(&bent);
      bent[n] = 0;
      read(&bent);
    }
  }

  #[test]
  fn a_rate_that_is_said_by_half_is_noticed() {
    let at = |fps: f64, n: usize| -> Vec<Us> {
      let ms = |k: usize| (k as f64 * 1000.0 / fps).round() as Us * 1000;
      (0..n).map(ms).collect()
    };
    assert!(is_half((1_500_001_500, 100_000_000), &at(30.0, 40)));
    assert!(is_half((30, 1), &at(60.0, 40)));
    assert!(!is_half((30, 1), &at(30.0, 40)));
    assert!(!is_half((30, 1), &at(24.0, 40)), "goes as it likes");
    // Out of order: the last read isn't the latest.
    let mut mixed = at(30.0, 43);
    mixed.drain(38..41);
    mixed.reverse();
    assert!(is_half((15, 1), &mixed));
    assert!(!is_half((15, 1), &at(30.0, 5)), "too few to tell");
    assert!(!is_half((15, 1), &[]) && !is_half((0, 0), &[7; 40]));
  }
}
