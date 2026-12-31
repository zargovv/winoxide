//! Writes a project into a file with Windows' encoders: on the graphics card
//! where it has one, which is many times faster than playing it.

use std::cell::Cell;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Media::MediaFoundation::IMFSinkWriter;
use windows::core::Result;

use super::film::{self, pcm16, sample, sound_types, video_types, writer};
use super::layers::{Care, Layers};
use super::play::open_sound;
use super::reader::{Pictures, Sound, card};
use crate::aside::{self, Aside};
use crate::loudness::{self, Meter};
use crate::mix::{Mixer, RATE, frames_to_us, us_to_frames};
use crate::model::{Lane, Project};
use crate::plan::{self, Budget};
use crate::wire::{Export, Format};

/// An encoder that doesn't take the size only says so some pictures later.
const EARLY: u64 = 120;
/// Frames of sound written at a time.
const CHUNK: usize = 4800;

/// What tells how far it is, and whether to stop.
pub struct Progress<'a> {
  pub tell: &'a mut dyn FnMut(f32),
  pub cancel: &'a AtomicBool,
}

/// The gain that brings the whole mix to the usual loudness: the sound is
/// mixed once to measure it.
fn normalizing(project: &Project, p: &mut Progress) -> f32 {
  let mut mixer = Mixer::new(open_sound);
  let mut meter = Meter::new(RATE, 2);
  let length = project.length();
  let mut at = 0;
  let mut chunk = vec![0.0; CHUNK * 2];
  while at < length && !p.cancel.load(Ordering::Relaxed) {
    mixer.render(project, at, &mut chunk, 0.0);
    meter.feed(&chunk);
    at += frames_to_us(CHUNK as i64);
    (p.tell)(0.2 * at as f32 / length.max(1) as f32);
  }
  loudness::integrated(&meter.steps)
    .map_or(0.0, |l| loudness::gain_to(loudness::GOAL, l, meter.peak))
}

/// A file's name, for words to the user.
fn name(path: &Path) -> String {
  let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
  name.unwrap_or_else(|| path.display().to_string())
}

/// The files that are seen or heard, each opened once: one that can't be
/// read would only show as black or silence in the end.
fn check(project: &Project, e: &Export) -> std::result::Result<(), String> {
  let mut looked = Vec::new();
  for track in project.tracks.iter().filter(|t| !t.muted) {
    let seen = track.lane == Lane::Video;
    if seen && !e.format.has_video() {
      continue;
    }
    for clip in &track.clips {
      let Some(source) = project.source(clip.source) else {
        continue;
      };
      if aside::is_same(&source.path, &e.to) {
        let name = name(&e.to);
        return Err(format!("{name} is in the project: choose another name"));
      }
      let what = (source.id, seen, clip.stream);
      if looked.contains(&what) {
        continue;
      }
      looked.push(what);
      let opened = if seen && source.facts.is_photo() {
        photos::Reader::new()
          .and_then(|r| r.read(&source.path, Some((64, 64)), 0))
          .map(drop)
      } else if seen {
        let size = source.facts.video.map_or((64, 64), |(w, h, _)| (w, h));
        Pictures::open(&source.path, size).map(drop)
      } else {
        Sound::open(&source.path, clip.stream).map(drop)
      };
      if let Err(why) = opened {
        let (name, why) = (name(&source.path), super::explain(&why));
        return Err(format!("{name} can't be read: {why}"));
      }
    }
  }
  Ok(())
}

/// What came of an export: the file, and the names of files parts of which
/// couldn't be read.
pub type Written = (PathBuf, Vec<String>);

/// A little of a size limit is the container's.
const PART: f64 = 0.96;

/// Writes the project as asked. What was at its place before stays there
/// until the new file is whole.
///
/// # Errors
/// If a file of it can't be read, a codec or the disk fails, it can't be as
/// small as asked, or it was canceled.
pub fn export(
  project: &Project,
  e: &Export,
  mut p: Progress,
) -> std::result::Result<Written, String> {
  let canceled = || Err("Canceled".into());
  check(project, e)?;
  let gain = if e.normalize {
    normalizing(project, &mut p)
  } else {
    0.0
  };
  let aside = Aside::new(&e.to);
  let mut missed = Vec::new();
  let mut part = PART;
  let mut on_card = true;
  // Only offered where there are pictures to make smaller.
  let most = if e.format.has_video() { e.most } else { 0 };
  loop {
    if p.cancel.load(Ordering::Relaxed) {
      return canceled();
    }
    missed.clear();
    let to = aside.part();
    if e.format == Format::Wav {
      wav(project, to, gain, &mut p).map_err(|e| e.to_string())?;
      break;
    }
    let mb = most >> 20;
    let too_long = || format!("This is too long for {mb} MB: cut some of it, or choose more");
    let budget = plan::budget(project, e, part).ok_or_else(too_long)?;
    let job = Job {
      project,
      e,
      to,
      gain,
      budget,
      on_card,
      begun: Cell::new(false),
    };
    if let Err(why) = encode(&job, &mut p, &mut missed) {
      if std::mem::take(&mut on_card) && !job.begun.get() && e.format.has_video() {
        continue;
      }
      return Err(super::explain(&why));
    }
    let size = std::fs::metadata(to).map_or(0, |m| m.len());
    if most == 0 || size <= most || p.cancel.load(Ordering::Relaxed) {
      break;
    }
    // The encoder took more than it was given: once more, with less.
    part *= most as f64 / size as f64 * 0.97;
    if part < PART / 4.0 {
      return Err(too_long());
    }
  }
  if p.cancel.load(Ordering::Relaxed) {
    return canceled();
  }
  let to = aside.done().map_err(|e| e.to_string())?;
  Ok((to, missed))
}

/// What is written, where, and how.
struct Job<'a> {
  project: &'a Project,
  e: &'a Export,
  to: &'a Path,
  gain: f32,
  budget: Budget,
  /// With the graphics card's encoder, which is faster but doesn't take every
  /// size, or with Windows' own.
  on_card: bool,
  /// So many pictures were written that the encoder can do it.
  begun: Cell<bool>,
}

fn wav(project: &Project, to: &Path, gain: f32, p: &mut Progress) -> std::io::Result<()> {
  let length = project.length();
  let frames = us_to_frames(length) as u32;
  let bytes = frames * 4;
  let mut file = std::io::BufWriter::new(std::fs::File::create(to)?);
  file.write_all(b"RIFF")?;
  file.write_all(&(36 + bytes).to_le_bytes())?;
  file.write_all(b"WAVEfmt ")?;
  file.write_all(&16u32.to_le_bytes())?;
  file.write_all(&1u16.to_le_bytes())?;
  file.write_all(&2u16.to_le_bytes())?;
  file.write_all(&RATE.to_le_bytes())?;
  file.write_all(&(RATE * 4).to_le_bytes())?;
  file.write_all(&4u16.to_le_bytes())?;
  file.write_all(&16u16.to_le_bytes())?;
  file.write_all(b"data")?;
  file.write_all(&bytes.to_le_bytes())?;
  let mut mixer = Mixer::new(open_sound);
  let mut written = 0u32;
  let mut chunk = vec![0.0; CHUNK * 2];
  while written < frames && !p.cancel.load(Ordering::Relaxed) {
    let n = (frames - written).min(CHUNK as u32) as usize;
    let out = &mut chunk[..n * 2];
    mixer.render(project, frames_to_us(i64::from(written)), out, gain);
    file.write_all(&pcm16(out))?;
    written += n as u32;
    (p.tell)(0.2 + 0.8 * written as f32 / frames.max(1) as f32);
  }
  file.flush()
}

fn encode(job: &Job, p: &mut Progress, missed: &mut Vec<String>) -> Result<()> {
  super::reader::start();
  let Job { project, e, .. } = *job;
  let w = writer(job.to, job.on_card.then(card).flatten(), false)?;
  let length = project.length();
  let frame = job.budget.frame;
  let video = if e.format.has_video() {
    let (out, input) = video_types(&film::Picture {
      size: frame.size,
      fps: frame.fps,
      bits: job.budget.picture,
      hevc: e.format == Format::Hevc,
      fine: true,
    })?;
    let ways = (!job.on_card).then(film::in_order).transpose()?;
    // SAFETY: types made above, for a writer that lives for the calls.
    unsafe {
      let n = w.AddStream(&out)?;
      w.SetInputMediaType(n, &input, ways.as_ref())?;
      Some(n)
    }
  } else {
    None
  };
  let mut outs = Vec::new();
  for part in plan::sound_parts(project, e) {
    let (out, input) = sound_types(e.format == Format::Mp3, job.budget.sound)?;
    // SAFETY: as above.
    let stream = unsafe {
      let n = w.AddStream(&out)?;
      w.SetInputMediaType(n, &input, None)?;
      n
    };
    outs.push(SoundOut {
      mixer: Mixer::new(open_sound),
      heard: 0,
      total: us_to_frames(length),
      chunk: vec![0.0; CHUNK * 2],
      stream,
      gain: job.gain,
      project: part,
    });
  }
  // SAFETY: the writer is set up.
  unsafe { w.BeginWriting()? };
  if let Some(n) = video {
    let mut layers = Layers::new(Care::Exact, Arc::default());
    let count = plan::frames(length, frame.fps);
    for k in 0..count {
      if p.cancel.load(Ordering::Relaxed) {
        return Ok(());
      }
      let at = plan::frame_time(k, frame.fps);
      let next = plan::frame_time(k + 1, frame.fps);
      let bytes = layers.frame(project, at, frame.size, |s| {
        let name = name(&s.path);
        if !missed.contains(&name) {
          missed.push(name);
        }
      });
      let s = sample(&bytes, at, next - at)?;
      // SAFETY: a sample for the stream added above.
      unsafe { w.WriteSample(n, &s)? };
      for out in &mut outs {
        out.to(us_to_frames(next), &w)?;
      }
      job.begun.set(k > EARLY);
      (p.tell)(0.2 + 0.8 * (k + 1) as f32 / count.max(1) as f32);
    }
  }
  for out in &mut outs {
    while out.heard < out.total {
      if p.cancel.load(Ordering::Relaxed) {
        return Ok(());
      }
      out.to(out.heard + CHUNK as i64 * 10, &w)?;
      (p.tell)(0.2 + 0.8 * out.heard as f32 / out.total.max(1) as f32);
    }
  }
  // SAFETY: all was written.
  unsafe { w.Finalize() }
}

/// The sound written so far, and what writes more.
struct SoundOut<F> {
  mixer: Mixer<F>,
  heard: i64,
  total: i64,
  chunk: Vec<f32>,
  stream: u32,
  gain: f32,
  /// What it is the sound of: all of it, or one track.
  project: Project,
}

impl<F: FnMut(&crate::model::Source, u8) -> Option<Box<dyn crate::mix::Stream>>> SoundOut<F> {
  /// Up to a frame of sound, or the end.
  fn to(&mut self, until: i64, w: &IMFSinkWriter) -> Result<()> {
    while self.heard < until.min(self.total) {
      let n = (until.min(self.total) - self.heard).min(CHUNK as i64) as usize;
      let out = &mut self.chunk[..n * 2];
      let at = frames_to_us(self.heard);
      self.mixer.render(&self.project, at, out, self.gain);
      let s = sample(&pcm16(out), at, frames_to_us(n as i64))?;
      // SAFETY: a sample for the stream added for sound.
      unsafe { w.WriteSample(self.stream, &s)? };
      self.heard += n as i64;
    }
    Ok(())
  }
}
