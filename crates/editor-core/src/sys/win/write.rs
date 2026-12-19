//! Writes a project into a file with Windows' encoders: on the graphics card
//! where it has one, which is many times faster than playing it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Media::MediaFoundation::{
  IMFAttributes, IMFMediaType, IMFSinkWriter, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
  MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
  MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
  MF_MT_INTERLACE_MODE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_TRANSFER_FUNCTION,
  MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
  MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER, MFAudioFormat_AAC,
  MFAudioFormat_MP3, MFAudioFormat_PCM, MFCreateAttributes, MFCreateMediaType,
  MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio,
  MFMediaType_Video, MFNominalRange_16_235, MFVideoFormat_H264, MFVideoFormat_HEVC,
  MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
  MFVideoTransferMatrix_BT709,
};
use windows::core::{GUID, HSTRING, Result};

use super::play::open_sound;
use super::reader::{Pictures, Pixels, TICKS, card};
use crate::loudness::{self, Meter};
use crate::mix::{Mixer, RATE, frames_to_us, us_to_frames};
use crate::model::{Project, Us};
use crate::plan::{self, Frame, SOUND_BITS};
use crate::wire::{Export, Format};

/// Frames a second are written as a fraction of this: 29.97 is 29970/1000.
const PER: u64 = 1000;
/// Frames of sound written at a time.
const CHUNK: usize = 4800;

fn media_type(major: &GUID, subtype: &GUID) -> Result<IMFMediaType> {
  // SAFETY: plain creation and settings.
  unsafe {
    let t = MFCreateMediaType()?;
    t.SetGUID(
      &windows::Win32::Media::MediaFoundation::MF_MT_MAJOR_TYPE,
      major,
    )?;
    t.SetGUID(
      &windows::Win32::Media::MediaFoundation::MF_MT_SUBTYPE,
      subtype,
    )?;
    Ok(t)
  }
}

fn video_types(e: &Export, frame: Frame, bits: u32) -> Result<(IMFMediaType, IMFMediaType)> {
  let subtype = if e.format == Format::Hevc {
    MFVideoFormat_HEVC
  } else {
    MFVideoFormat_H264
  };
  let size = (u64::from(frame.size.0) << 32) | u64::from(frame.size.1);
  let rate = (u64::from((frame.fps * PER as f32).round() as u32) << 32) | PER;
  // SAFETY: settings of types made here.
  unsafe {
    let out = media_type(&MFMediaType_Video, &subtype)?;
    let input = media_type(&MFMediaType_Video, &MFVideoFormat_NV12)?;
    for t in [&out, &input] {
      t.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
      t.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
      t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
      t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
      // Every picture is BT.709 in video's range (`colors`), and the file
      // says so: players would take a small one for BT.601.
      t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
      t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
      t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
      t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    }
    out.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
    Ok((out, input))
  }
}

fn sound_types(format: Format) -> Result<(IMFMediaType, IMFMediaType)> {
  // SAFETY: settings of types made here.
  unsafe {
    let (subtype, bytes) = match format {
      Format::Mp3 => (MFAudioFormat_MP3, 320_000 / 8),
      _ => (MFAudioFormat_AAC, SOUND_BITS / 8 + 4_000),
    };
    let out = media_type(&MFMediaType_Audio, &subtype)?;
    out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
    out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
    if format == Format::Mp3 {
      // Windows' MP3 encoder takes whole frames only, and no sample size.
      out.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)?;
    } else {
      out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    }
    let input = media_type(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
    input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
    input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
    input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
    Ok((out, input))
  }
}

fn sample(
  bytes: &[u8],
  at: Us,
  long: Us,
) -> Result<windows::Win32::Media::MediaFoundation::IMFSample> {
  // SAFETY: the buffer is locked while it is filled, within its size.
  unsafe {
    let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
    let mut to = std::ptr::null_mut();
    buffer.Lock(&raw mut to, None, None)?;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
    buffer.Unlock()?;
    buffer.SetCurrentLength(bytes.len() as u32)?;
    let s = MFCreateSample()?;
    s.AddBuffer(&buffer)?;
    s.SetSampleTime(at * TICKS)?;
    s.SetSampleDuration(long * TICKS)?;
    Ok(s)
  }
}

fn pcm16(floats: &[f32]) -> Vec<u8> {
  floats
    .iter()
    .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
    .collect()
}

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

/// Writes the project as asked.
///
/// # Errors
/// If a codec or the disk fails, or it was cancelled.
pub fn export(project: &Project, e: &Export, mut p: Progress) -> std::result::Result<(), String> {
  let gain = if e.normalize {
    normalizing(project, &mut p)
  } else {
    0.0
  };
  let done = if e.format == Format::Wav {
    wav(project, e, gain, &mut p).map_err(|e| e.to_string())
  } else {
    encode(project, e, gain, &mut p).map_err(|e| super::explain(&e))
  };
  if p.cancel.load(Ordering::Relaxed) {
    let _ = std::fs::remove_file(&e.to);
    return Err("Canceled".into());
  }
  done
}

fn wav(project: &Project, e: &Export, gain: f32, p: &mut Progress) -> std::io::Result<()> {
  let length = project.length();
  let frames = us_to_frames(length) as u32;
  let bytes = frames * 4;
  let mut file = std::io::BufWriter::new(std::fs::File::create(&e.to)?);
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

fn writer(to: &Path) -> Result<IMFSinkWriter> {
  // SAFETY: plain creation and settings.
  unsafe {
    let mut with: Option<IMFAttributes> = None;
    MFCreateAttributes(&raw mut with, 2)?;
    let with = with.ok_or_else(windows::core::Error::empty)?;
    with.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    if let Some(card) = card() {
      with.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, card)?;
    }
    let _ = std::fs::remove_file(to);
    MFCreateSinkWriterFromURL(&HSTRING::from(to.as_os_str()), None, &with)
  }
}

fn encode(project: &Project, e: &Export, gain: f32, p: &mut Progress) -> Result<()> {
  super::reader::start();
  let w = writer(&e.to)?;
  let length = project.length();
  let frame = plan::frame(project, e.height);
  let video = if e.format.has_video() {
    let (out, input) = video_types(e, frame, plan::bitrate(e, frame, length))?;
    // SAFETY: types made above, for a writer that lives for the calls.
    unsafe {
      let n = w.AddStream(&out)?;
      w.SetInputMediaType(n, &input, None)?;
      Some(n)
    }
  } else {
    None
  };
  let mut outs = Vec::new();
  for part in plan::sound_parts(project, e) {
    let (out, input) = sound_types(e.format)?;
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
      gain,
      project: part,
    });
  }
  // SAFETY: the writer is set up.
  unsafe { w.BeginWriting()? };
  if let Some(n) = video {
    let mut pictures: HashMap<u32, Pictures> = HashMap::new();
    let count = plan::frames(length, frame.fps);
    for k in 0..count {
      if p.cancel.load(Ordering::Relaxed) {
        return Ok(());
      }
      let at = plan::frame_time(k, frame.fps);
      let next = plan::frame_time(k + 1, frame.fps);
      let bytes = picture(project, at, frame.size, &mut pictures);
      let s = sample(&bytes, at, next - at)?;
      // SAFETY: a sample for the stream added above.
      unsafe { w.WriteSample(n, &s)? };
      for out in &mut outs {
        out.to(us_to_frames(next), &w)?;
      }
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

/// The frame at a time: the picture seen there, laid into black.
fn picture(
  project: &Project,
  at: Us,
  size: (u32, u32),
  pictures: &mut HashMap<u32, Pictures>,
) -> Vec<u8> {
  let mut frame = plan::black(size);
  let Some(clip) = project.seen_at(at) else {
    pictures.clear();
    return frame;
  };
  pictures.retain(|id, _| *id == clip.id);
  if let Entry::Vacant(slot) = pictures.entry(clip.id) {
    let Some(source) = project.source(clip.source) else {
      return frame;
    };
    let full = source.facts.video.map_or(size, |(w, h, _)| (w, h));
    let fitted = plan::fit(full, size);
    if let Ok(p) = Pictures::open(&source.path, fitted, Pixels::Nv12) {
      slot.insert(p);
    }
  }
  if let Some(p) = pictures.get_mut(&clip.id)
    && let Ok(Some(bytes)) = p.at(clip.source_time(at))
  {
    plan::lay(&mut frame, size, &bytes, p.size, clip.level(at));
  }
  frame
}
