//! What goes between the editor's window and the process that reads and
//! writes media: a length, then what it is, then its parts.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use crate::model::{Clip, Facts, Lane, Project, Source, Style, Title, Track, Us};
use crate::place::{Crop, Place};

/// No message is longer: more is a mistake, and not read.
const MOST: u32 = 1 << 28;

/// What a file is made into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
  /// H.264 and AAC: plays everywhere.
  #[default]
  Mp4,
  /// H.265 and AAC: half as large, for newer devices.
  Hevc,
  /// Only the sound, as AAC.
  M4a,
  Mp3,
  Wav,
}

impl Format {
  pub const ALL: [Self; 5] = [Self::Mp4, Self::Hevc, Self::M4a, Self::Mp3, Self::Wav];

  #[must_use]
  pub fn name(self) -> &'static str {
    ["MP4 (H.264)", "MP4 (HEVC)", "M4A", "MP3", "WAV"][self as usize]
  }

  #[must_use]
  pub fn extension(self) -> &'static str {
    ["mp4", "mp4", "m4a", "mp3", "wav"][self as usize]
  }

  #[must_use]
  pub fn has_video(self) -> bool {
    matches!(self, Self::Mp4 | Self::Hevc)
  }

  fn of(n: u8) -> Self {
    Self::ALL.get(usize::from(n)).copied().unwrap_or_default()
  }
}

/// How good the picture is, and so how large the file. What it is in bits
/// is in [`crate::plan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Quality {
  /// Small files, for sending.
  Standard,
  /// Hard to tell from what was filmed.
  #[default]
  High,
  /// To keep, or to be edited again.
  Best,
}

impl Quality {
  pub const ALL: [Self; 3] = [Self::Standard, Self::High, Self::Best];

  #[must_use]
  pub fn name(self) -> &'static str {
    ["Standard", "High", "Best"][self as usize]
  }

  fn of(n: u8) -> Self {
    Self::ALL.get(usize::from(n)).copied().unwrap_or_default()
  }
}

/// How a project is written.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Export {
  pub to: PathBuf,
  pub format: Format,
  /// How high the picture is; 0 is as the project's.
  pub height: u32,
  /// Counts where the size is free.
  pub quality: Quality,
  /// So many bytes at most, if more than 0: the bitrate follows.
  pub most: u64,
  /// The whole sound brought to the usual loudness.
  pub normalize: bool,
  /// Each track of sound written as a track of its own, rather than mixed
  /// into one. Only where the format can hold several.
  pub apart: bool,
}

/// What the window says.
#[derive(Clone, Debug, PartialEq)]
pub enum Tell {
  /// What a file holds: said back as [`Said::Facts`].
  Probe {
    n: u32,
    path: PathBuf,
  },
  /// One of its tracks of sound drawn and measured: [`Said::Overview`].
  Overview {
    n: u32,
    path: PathBuf,
    stream: u8,
  },
  /// Small pictures of it at these times, so high: [`Said::Thumb`].
  Thumbs {
    n: u32,
    path: PathBuf,
    times: Vec<Us>,
    height: u32,
  },
  /// The project as it is now.
  Project(Project),
  /// The picture at a time, in a room of so many pixels.
  Show {
    at: Us,
    room: (u32, u32),
  },
  /// Plays from a time, or stops.
  Play(Option<Us>),
  Export(Export),
  /// Stops writing.
  Cancel,
}

/// What the process says.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
  Facts {
    n: u32,
    facts: Facts,
  },
  /// Something of the file `n` can't be done.
  Failed {
    n: u32,
    why: String,
  },
  Overview {
    n: u32,
    stream: u8,
    /// The lowest and highest of each hundredth of a second, of 127.
    wave: Vec<(i8, i8)>,
    /// The weighted energy of each tenth of a second, for loudness.
    steps: Vec<f32>,
    /// The highest peak of each tenth of a second.
    peaks: Vec<f32>,
  },
  Thumb {
    n: u32,
    at: Us,
    size: (u32, u32),
    nv12: Vec<u8>,
  },
  /// The whole frame at a time; none if the project has no pictures.
  Frame {
    at: Us,
    size: (u32, u32),
    nv12: Vec<u8>,
    /// The titles in it, by their clips: how wide and high each is at a scale
    /// of 1, as shares of the frame.
    titles: Vec<(u32, f32, f32)>,
  },
  /// Where playing is.
  Clock(Us),
  /// Playing came to the end.
  Ended,
  /// How far writing is, from 0 to 1.
  Progress(f32),
  /// The file written, and the names of files parts of which couldn't be read.
  Exported(PathBuf, Vec<String>),
  NotExported(String),
}

/// Parts going out.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
  fn u8(&mut self, v: u8) -> &mut Self {
    self.0.push(v);
    self
  }
  fn u32(&mut self, v: u32) -> &mut Self {
    self.0.extend_from_slice(&v.to_le_bytes());
    self
  }
  fn u64(&mut self, v: u64) -> &mut Self {
    self.0.extend_from_slice(&v.to_le_bytes());
    self
  }
  fn i64(&mut self, v: i64) -> &mut Self {
    self.0.extend_from_slice(&v.to_le_bytes());
    self
  }
  fn f32(&mut self, v: f32) -> &mut Self {
    self.0.extend_from_slice(&v.to_le_bytes());
    self
  }
  fn bytes(&mut self, v: &[u8]) -> &mut Self {
    self.u32(v.len() as u32);
    self.0.extend_from_slice(v);
    self
  }
  fn text(&mut self, v: &str) -> &mut Self {
    self.bytes(v.as_bytes())
  }
  fn path(&mut self, v: &std::path::Path) -> &mut Self {
    self.text(&v.to_string_lossy())
  }
  fn facts(&mut self, f: &Facts) -> &mut Self {
    self.i64(f.length);
    match f.video {
      Some((w, h, fps)) => self.u8(1).u32(w).u32(h).f32(fps),
      None => self.u8(0),
    };
    match f.audio {
      Some((rate, channels)) => self.u8(1).u32(rate).u32(u32::from(channels)),
      None => self.u8(0),
    };
    self.u8(f.sounds)
  }
  fn clip(&mut self, c: &Clip) -> &mut Self {
    self
      .u32(c.id)
      .u32(c.source)
      .i64(c.start)
      .i64(c.from)
      .i64(c.len);
    self.f32(c.gain).i64(c.fade_in).i64(c.fade_out);
    self.u32(c.link.unwrap_or(0)).u8(c.stream);
    let (p, crop) = (c.place, c.place.crop);
    let numbers = [
      crop.left,
      crop.top,
      crop.right,
      crop.bottom,
      p.x,
      p.y,
      p.scale,
    ];
    for n in numbers {
      self.f32(n);
    }
    match &c.title {
      Some(t) => self.u8(1).u8(t.style as u8).u32(t.color).text(&t.text),
      None => self.u8(0),
    }
  }
  fn project(&mut self, p: &Project) -> &mut Self {
    self.u32(p.sources.len() as u32);
    for s in &p.sources {
      self.u32(s.id).path(&s.path).facts(&s.facts);
    }
    self.u32(p.tracks.len() as u32);
    for t in &p.tracks {
      self
        .u32(t.id)
        .u8(u8::from(t.lane == Lane::Audio))
        .u8(u8::from(t.muted));
      self.u32(t.clips.len() as u32);
      for c in &t.clips {
        self.clip(c);
      }
    }
    let (across, down) = p.shape.unwrap_or_default();
    self.u32(across).u32(down).u32(p.next_id())
  }
}

/// Parts coming in.
struct In<'a>(&'a [u8]);

fn short() -> io::Error {
  io::ErrorKind::UnexpectedEof.into()
}

impl In<'_> {
  fn take(&mut self, n: usize) -> io::Result<&[u8]> {
    if self.0.len() < n {
      return Err(short());
    }
    let (a, b) = self.0.split_at(n);
    self.0 = b;
    Ok(a)
  }
  fn u8(&mut self) -> io::Result<u8> {
    Ok(self.take(1)?[0])
  }
  fn u32(&mut self) -> io::Result<u32> {
    let b = self.take(4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
  }
  fn eight(&mut self) -> io::Result<[u8; 8]> {
    let b = self.take(8)?;
    let mut out = [0; 8];
    out.copy_from_slice(b);
    Ok(out)
  }
  fn u64(&mut self) -> io::Result<u64> {
    Ok(u64::from_le_bytes(self.eight()?))
  }
  fn i64(&mut self) -> io::Result<i64> {
    Ok(i64::from_le_bytes(self.eight()?))
  }
  fn f32(&mut self) -> io::Result<f32> {
    Ok(f32::from_bits(self.u32()?))
  }
  fn bytes(&mut self) -> io::Result<Vec<u8>> {
    let n = self.u32()? as usize;
    Ok(self.take(n)?.to_vec())
  }
  fn text(&mut self) -> io::Result<String> {
    String::from_utf8(self.bytes()?).map_err(|_| io::ErrorKind::InvalidData.into())
  }
  fn path(&mut self) -> io::Result<PathBuf> {
    Ok(self.text()?.into())
  }
  fn count(&mut self) -> io::Result<usize> {
    let n = self.u32()? as usize;
    // Each part takes a byte at least: more than is left is a lie.
    if n > self.0.len() {
      return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(n)
  }
  fn facts(&mut self) -> io::Result<Facts> {
    let length = self.i64()?;
    let video = match self.u8()? {
      0 => None,
      _ => Some((self.u32()?, self.u32()?, self.f32()?)),
    };
    let audio = match self.u8()? {
      0 => None,
      _ => Some((self.u32()?, self.u32()? as u16)),
    };
    Ok(Facts {
      length,
      video,
      audio,
      sounds: self.u8()?,
    })
  }
  fn clip(&mut self) -> io::Result<Clip> {
    Ok(Clip {
      id: self.u32()?,
      source: self.u32()?,
      start: self.i64()?,
      from: self.i64()?,
      len: self.i64()?,
      gain: self.f32()?,
      fade_in: self.i64()?,
      fade_out: self.i64()?,
      link: Some(self.u32()?).filter(|l| *l != 0),
      stream: self.u8()?,
      place: Place {
        crop: Crop {
          left: self.f32()?,
          top: self.f32()?,
          right: self.f32()?,
          bottom: self.f32()?,
        },
        x: self.f32()?,
        y: self.f32()?,
        scale: self.f32()?,
      },
      title: match self.u8()? {
        0 => None,
        _ => Some(std::sync::Arc::new(Title {
          style: Style::ALL
            .get(usize::from(self.u8()?))
            .copied()
            .unwrap_or_default(),
          color: self.u32()?,
          text: self.text()?,
        })),
      },
    })
  }
  fn project(&mut self) -> io::Result<Project> {
    let mut sources = Vec::new();
    for _ in 0..self.count()? {
      sources.push(Source {
        id: self.u32()?,
        path: self.path()?,
        facts: self.facts()?,
      });
    }
    let mut tracks = Vec::new();
    for _ in 0..self.count()? {
      let id = self.u32()?;
      let lane = if self.u8()? == 1 {
        Lane::Audio
      } else {
        Lane::Video
      };
      let muted = self.u8()? == 1;
      let mut clips = Vec::new();
      for _ in 0..self.count()? {
        clips.push(self.clip()?);
      }
      tracks.push(Track {
        id,
        lane,
        clips,
        muted,
      });
    }
    let shape = Some((self.u32()?, self.u32()?)).filter(|(a, d)| *a > 0 && *d > 0);
    let next = self.u32()?;
    let mut p = Project::from_parts(sources, tracks, next);
    p.shape = shape;
    Ok(p)
  }
}

fn send(to: &mut impl Write, out: &Out) -> io::Result<()> {
  to.write_all(&(out.0.len() as u32).to_le_bytes())?;
  to.write_all(&out.0)
}

fn receive(from: &mut impl Read) -> io::Result<Vec<u8>> {
  let mut len = [0; 4];
  from.read_exact(&mut len)?;
  let len = u32::from_le_bytes(len);
  if len > MOST {
    return Err(io::ErrorKind::InvalidData.into());
  }
  let mut all = vec![0; len as usize];
  from.read_exact(&mut all)?;
  Ok(all)
}

impl Tell {
  /// # Errors
  /// If the pipe is closed.
  pub fn send(&self, to: &mut impl Write) -> io::Result<()> {
    let mut o = Out::default();
    match self {
      Self::Probe { n, path } => o.u8(0).u32(*n).path(path),
      Self::Overview { n, path, stream } => o.u8(1).u32(*n).path(path).u8(*stream),
      Self::Thumbs {
        n,
        path,
        times,
        height,
      } => {
        o.u8(2)
          .u32(*n)
          .path(path)
          .u32(*height)
          .u32(times.len() as u32);
        for t in times {
          o.i64(*t);
        }
        &mut o
      }
      Self::Project(p) => o.u8(3).project(p),
      Self::Show { at, room } => o.u8(4).i64(*at).u32(room.0).u32(room.1),
      Self::Play(from) => o.u8(5).u8(u8::from(from.is_some())).i64(from.unwrap_or(0)),
      Self::Export(e) => {
        let (o, e) = (o.u8(6), e);
        o.path(&e.to).u8(e.format as u8).u32(e.height);
        o.u64(e.most)
          .u8(e.quality as u8)
          .u8(u8::from(e.normalize))
          .u8(u8::from(e.apart))
      }
      Self::Cancel => o.u8(7),
    };
    send(to, &o)
  }

  /// # Errors
  /// If the pipe is closed, or what came is no message.
  pub fn receive(from: &mut impl Read) -> io::Result<Self> {
    let all = receive(from)?;
    let mut i = In(&all);
    Ok(match i.u8()? {
      0 => Self::Probe {
        n: i.u32()?,
        path: i.path()?,
      },
      1 => Self::Overview {
        n: i.u32()?,
        path: i.path()?,
        stream: i.u8()?,
      },
      2 => {
        let (n, path, height) = (i.u32()?, i.path()?, i.u32()?);
        let mut times = Vec::new();
        for _ in 0..i.count()? {
          times.push(i.i64()?);
        }
        Self::Thumbs {
          n,
          path,
          times,
          height,
        }
      }
      3 => Self::Project(i.project()?),
      4 => Self::Show {
        at: i.i64()?,
        room: (i.u32()?, i.u32()?),
      },
      5 => {
        let on = i.u8()? == 1;
        let at = i.i64()?;
        Self::Play(on.then_some(at))
      }
      6 => Self::Export(Export {
        to: i.path()?,
        format: Format::of(i.u8()?),
        height: i.u32()?,
        most: i.u64()?,
        quality: Quality::of(i.u8()?),
        normalize: i.u8()? == 1,
        apart: i.u8()? == 1,
      }),
      7 => Self::Cancel,
      _ => return Err(io::ErrorKind::InvalidData.into()),
    })
  }
}

impl Said {
  /// # Errors
  /// If the pipe is closed.
  pub fn send(&self, to: &mut impl Write) -> io::Result<()> {
    let mut o = Out::default();
    match self {
      Self::Facts { n, facts } => o.u8(0).u32(*n).facts(facts),
      Self::Failed { n, why } => o.u8(1).u32(*n).text(why),
      Self::Overview {
        n,
        stream,
        wave,
        steps,
        peaks,
      } => {
        o.u8(2).u32(*n).u8(*stream).u32(wave.len() as u32);
        for (low, high) in wave {
          o.u8(low.to_le_bytes()[0]).u8(high.to_le_bytes()[0]);
        }
        o.u32(steps.len() as u32);
        for (s, p) in steps.iter().zip(peaks) {
          o.f32(*s).f32(*p);
        }
        &mut o
      }
      Self::Thumb { n, at, size, nv12 } => {
        o.u8(3).u32(*n).i64(*at).u32(size.0).u32(size.1).bytes(nv12)
      }
      Self::Frame {
        at,
        size,
        nv12,
        titles,
      } => {
        o.u8(4).i64(*at).u32(size.0).u32(size.1).bytes(nv12);
        o.u32(titles.len() as u32);
        for (id, w, h) in titles {
          o.u32(*id).f32(*w).f32(*h);
        }
        &mut o
      }
      Self::Clock(at) => o.u8(5).i64(*at),
      Self::Ended => o.u8(6),
      Self::Progress(p) => o.u8(7).f32(*p),
      Self::Exported(to, missed) => {
        o.u8(8).path(to).u32(missed.len() as u32);
        missed.iter().fold(&mut o, |o, name| o.text(name))
      }
      Self::NotExported(why) => o.u8(9).text(why),
    };
    send(to, &o)
  }

  /// # Errors
  /// If the pipe is closed, or what came is no message.
  pub fn receive(from: &mut impl Read) -> io::Result<Self> {
    let all = receive(from)?;
    let mut i = In(&all);
    Ok(match i.u8()? {
      0 => Self::Facts {
        n: i.u32()?,
        facts: i.facts()?,
      },
      1 => Self::Failed {
        n: i.u32()?,
        why: i.text()?,
      },
      2 => {
        let (n, stream) = (i.u32()?, i.u8()?);
        let mut wave = Vec::new();
        for _ in 0..i.count()? {
          let (low, high) = (i.u8()?, i.u8()?);
          wave.push((i8::from_le_bytes([low]), i8::from_le_bytes([high])));
        }
        let (mut steps, mut peaks) = (Vec::new(), Vec::new());
        for _ in 0..i.count()? {
          steps.push(i.f32()?);
          peaks.push(i.f32()?);
        }
        Self::Overview {
          n,
          stream,
          wave,
          steps,
          peaks,
        }
      }
      3 => Self::Thumb {
        n: i.u32()?,
        at: i.i64()?,
        size: (i.u32()?, i.u32()?),
        nv12: i.bytes()?,
      },
      4 => {
        let (at, size, nv12) = (i.i64()?, (i.u32()?, i.u32()?), i.bytes()?);
        let titles = (0..i.count()?).map(|_| Ok((i.u32()?, i.f32()?, i.f32()?)));
        Self::Frame {
          at,
          size,
          nv12,
          titles: titles.collect::<io::Result<_>>()?,
        }
      }
      5 => Self::Clock(i.i64()?),
      6 => Self::Ended,
      7 => Self::Progress(i.f32()?),
      8 => {
        let to = i.path()?;
        let missed = (0..i.count()?).map(|_| i.text());
        Self::Exported(to, missed.collect::<io::Result<_>>()?)
      }
      9 => Self::NotExported(i.text()?),
      _ => return Err(io::ErrorKind::InvalidData.into()),
    })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::SECOND;

  fn round_tell(t: &Tell) -> Tell {
    let mut pipe = Vec::new();
    t.send(&mut pipe).expect("written");
    Tell::receive(&mut pipe.as_slice()).expect("read back")
  }

  fn round_said(s: &Said) -> Said {
    let mut pipe = Vec::new();
    s.send(&mut pipe).expect("written");
    Said::receive(&mut pipe.as_slice()).expect("read back")
  }

  #[test]
  fn a_project_goes_through_as_it_is() {
    let mut p = Project::new();
    let facts = Facts {
      length: 9 * SECOND,
      video: Some((1280, 720, 29.97)),
      audio: Some((48_000, 2)),
      sounds: 2,
    };
    let s = p.add_source(r"C:\clips\a b.mp4".into(), facts);
    p.place(s, SECOND, None);
    p.split(3 * SECOND, &[]);
    p.tracks[0].muted = true;
    p.shape = Some((9, 16));
    let title = p.place_title(
      Title {
        text: "Two\nlines".into(),
        style: Style::Plate,
        color: 0x00FF_D84D,
      },
      SECOND,
    );
    p.change_only(&[title], |c| {
      c.place.crop.top = 0.25;
      c.place.scale = 2.0;
    });
    let back = round_tell(&Tell::Project(p.clone()));
    assert_eq!(back, Tell::Project(p));
  }

  #[test]
  fn every_message_goes_through() {
    let tells = [
      Tell::Probe {
        n: 3,
        path: "x.mkv".into(),
      },
      Tell::Thumbs {
        n: 1,
        path: "y.mp4".into(),
        times: vec![0, 5, -1],
        height: 54,
      },
      Tell::Show {
        at: 7,
        room: (640, 360),
      },
      Tell::Play(Some(12)),
      Tell::Play(None),
      Tell::Export(Export {
        to: "out.mp4".into(),
        format: Format::Hevc,
        height: 720,
        most: 10 << 20,
        quality: Quality::Best,
        normalize: true,
        apart: true,
      }),
      Tell::Cancel,
    ];
    for t in tells {
      assert_eq!(round_tell(&t), t);
    }
    let saids = [
      Said::Overview {
        n: 2,
        stream: 1,
        wave: vec![(-127, 127), (0, 3)],
        steps: vec![0.5, 0.25],
        peaks: vec![1.0, 0.0],
      },
      Said::Frame {
        at: 4,
        size: (2, 1),
        nv12: vec![1, 2, 3, 4, 5, 6, 7, 8],
        titles: vec![(7, 0.5, 0.25)],
      },
      Said::Failed {
        n: 1,
        why: "no codec".into(),
      },
      Said::Progress(0.5),
      Said::Exported("o.mp4".into(), vec!["a.mp4".into()]),
      Said::Ended,
    ];
    for s in saids {
      assert_eq!(round_said(&s), s);
    }
  }

  #[test]
  fn nonsense_is_refused() {
    let mut pipe = Vec::new();
    pipe.extend_from_slice(&5u32.to_le_bytes());
    pipe.extend_from_slice(&[2, 0, 0, 0, 0]);
    assert!(Tell::receive(&mut pipe.as_slice()).is_err());
    let mut lie = Vec::new();
    lie.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(Said::receive(&mut lie.as_slice()).is_err());
  }
}
