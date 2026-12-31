//! Reading files with Windows' codecs: what a file holds, its pictures at a
//! size, and its sound. Pictures are decoded on the graphics card where it
//! can, and scaled there.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
  D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
  D3D11CreateDevice, ID3D11Device, ID3D11Multithread,
};
use windows::Win32::Media::MediaFoundation::{
  IMFAttributes, IMFDXGIDeviceManager, IMFMediaType, IMFSample, IMFSourceReader,
  MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
  MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
  MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_VIDEO_ROTATION,
  MF_MT_YUV_MATRIX, MF_PD_DURATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
  MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_D3D_MANAGER,
  MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
  MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM,
  MF_VERSION, MFAudioFormat_Float, MFCreateAttributes, MFCreateDXGIDeviceManager,
  MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video,
  MFSTARTUP_FULL, MFStartup, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::StructuredStorage::{
  PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{GUID, HSTRING, Interface as _, Result};

use crate::colors::{self, Colors};
use crate::mix::{Resampler, Stream};
use crate::model::{Facts, SECOND, Us};
use crate::times::{self, Kind};
use crate::turn::{self, Turn};

/// Windows counts in hundreds of nanoseconds.
pub const TICKS: i64 = 10;

fn video_stream() -> u32 {
  MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32
}

/// Of these Windows' reader lists the streams last first.
const LAST_FIRST: [&str; 6] = ["mp4", "m4v", "m4a", "mov", "3gp", "3g2"];

/// The file's tracks of sound, by the reader's numbers, in the file's order,
/// as players (and the Viewer) list them.
fn audio_streams(reader: &IMFSourceReader, path: &Path) -> Vec<u32> {
  let mut out = Vec::new();
  // SAFETY: queries of a reader that lives for them.
  unsafe {
    for i in 0..64 {
      let Ok(t) = reader.GetNativeMediaType(i, 0) else {
        // Past the last stream.
        break;
      };
      if t.GetMajorType().is_ok_and(|m| m == MFMediaType_Audio) {
        out.push(i);
      }
    }
  }
  let end = path
    .extension()
    .and_then(|e| e.to_str())
    .unwrap_or_default();
  if LAST_FIRST.iter().any(|e| e.eq_ignore_ascii_case(end)) {
    out.reverse();
  }
  out
}

/// Starts Media Foundation for this process, once.
pub fn start() {
  static STARTED: OnceLock<()> = OnceLock::new();
  STARTED.get_or_init(|| {
    // SAFETY: once per process, before anything of it is used.
    unsafe {
      let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    }
  });
}

/// The graphics card, shared by all readers and writers, if there is one
/// that decodes video.
pub fn card() -> Option<&'static IMFDXGIDeviceManager> {
  static CARD: OnceLock<Option<SendManager>> = OnceLock::new();
  CARD
    .get_or_init(|| make_card().ok().map(SendManager))
    .as_ref()
    .map(|m| &m.0)
}

/// The manager is free-threaded, and the device protected for threads.
struct SendManager(IMFDXGIDeviceManager);
// SAFETY: see above.
unsafe impl Send for SendManager {}
// SAFETY: see above.
unsafe impl Sync for SendManager {}

fn make_card() -> Result<IMFDXGIDeviceManager> {
  // SAFETY: plain creation; the out pointers live for the calls.
  unsafe {
    let mut device: Option<ID3D11Device> = None;
    D3D11CreateDevice(
      None,
      D3D_DRIVER_TYPE_HARDWARE,
      HMODULE::default(),
      D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
      Some(&[D3D_FEATURE_LEVEL_11_0]),
      D3D11_SDK_VERSION,
      Some(&raw mut device),
      None,
      None,
    )?;
    let device = device.ok_or_else(windows::core::Error::empty)?;
    if let Ok(guard) = device.cast::<ID3D11Multithread>() {
      let _ = guard.SetMultithreadProtected(true);
    }
    let mut token = 0;
    let mut manager = None;
    MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
    let manager = manager.ok_or_else(windows::core::Error::empty)?;
    manager.ResetDevice(&device, token)?;
    Ok(manager)
  }
}

fn attributes(video: bool) -> Result<IMFAttributes> {
  // SAFETY: plain creation and settings.
  unsafe {
    let mut with: Option<IMFAttributes> = None;
    MFCreateAttributes(&raw mut with, 4)?;
    let with = with.ok_or_else(windows::core::Error::empty)?;
    with.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    if video {
      with.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
      if let Some(card) = card() {
        with.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, card)?;
      }
    }
    Ok(with)
  }
}

fn open(path: &Path, video: bool) -> Result<IMFSourceReader> {
  start();
  let with = attributes(video)?;
  // SAFETY: the path and attributes live for the call.
  unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &with) }
}

fn pair(v: u64) -> (u32, u32) {
  ((v >> 32) as u32, v as u32)
}

/// How a stream's pictures lie on their side: phones record that way, and say
/// so. Windows' reader leaves them as they are.
fn turn_of(native: &IMFMediaType) -> Turn {
  // SAFETY: a query of a type that lives for it.
  Turn::of(unsafe { native.GetUINT32(&MF_MT_VIDEO_ROTATION) }.unwrap_or(0))
}

/// How many pictures are looked at to tell how fast they go.
const LOOKED_AT: usize = 40;

/// Pictures a second, as a fraction. Of Matroska files (.mkv, .webm) Windows
/// says half of it, and then leaves out every second picture where it has to
/// convert them. So the first are counted, as they are in the file: that
/// takes no codec.
fn rate_of(path: &Path, native: &IMFMediaType) -> Option<(u32, u32)> {
  // SAFETY: a query of a type that lives for it.
  let said = unsafe { native.GetUINT64(&MF_MT_FRAME_RATE) }
    .map(pair)
    .ok()?;
  let end = path.extension().and_then(|e| e.to_str());
  let matroska = end.is_some_and(|e| ["mkv", "webm"].iter().any(|m| m.eq_ignore_ascii_case(e)));
  let count = || -> Result<Vec<Us>> {
    let reader = open(path, false)?;
    // SAFETY: settings of a reader that lives for them.
    unsafe {
      reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
      reader.SetStreamSelection(video_stream(), true)?;
    }
    let mut times = Vec::new();
    while times.len() < LOOKED_AT {
      let r = read(&reader, video_stream())?;
      if r.sample.is_some() {
        times.push(r.at);
      }
      if r.ended {
        break;
      }
    }
    Ok(times)
  };
  if !matroska || !times::is_half(said, &count().unwrap_or_default()) {
    return Some(said);
  }
  Some(match said {
    (n, d) if d % 2 == 0 => (n, d / 2),
    (n, d) => (n.saturating_mul(2), d),
  })
}

/// Goes to a time, or before it. Of a file in fragments Windows may not know
/// how to: then it is read from its beginning.
fn go(reader: &IMFSourceReader, at: Us) -> Result<()> {
  seek(reader, at).or_else(|_| seek(reader, 0))
}

/// What a file holds.
///
/// # Errors
/// If Windows can't read it.
pub fn facts(path: &Path) -> Result<Facts> {
  let reader = open(path, false)?;
  let real = times::length(path);
  // SAFETY: queries of a reader that lives for them.
  unsafe {
    let length = reader
      .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
      // A duration is eight bytes, whatever kind it is said to be.
      .map_or(0, |v| v.Anonymous.Anonymous.Anonymous.uhVal as i64 / TICKS);
    let length = real.unwrap_or(length);
    let video = reader.GetNativeMediaType(video_stream(), 0).ok().map(|t| {
      let (w, h) = t.GetUINT64(&MF_MT_FRAME_SIZE).map_or((0, 0), pair);
      let (num, den) = rate_of(path, &t).unwrap_or((30, 1));
      let shape = t.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO).map_or((1, 1), pair);
      let (w, h) = turn_of(&t).size(turn::square((w, h), shape));
      // One that doesn't say how fast it goes: a photo has no speed.
      let fps = if num == 0 {
        30.0
      } else {
        num as f32 / den.max(1) as f32
      };
      (w, h, fps)
    });
    let streams = audio_streams(&reader, path);
    let first = streams
      .first()
      .copied()
      .unwrap_or(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32);
    let audio = reader.GetNativeMediaType(first, 0).ok().map(|t| {
      let rate = t
        .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
        .unwrap_or(48_000);
      let channels = t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2);
      (rate, channels as u16)
    });
    // Pictures with no size are album covers and such.
    let video = video.filter(|(w, h, _)| *w > 0 && *h > 0 && length > 0);
    if video.is_none() && audio.is_none() {
      return Err(windows::core::Error::from_hresult(
        windows::Win32::Foundation::E_FAIL,
      ));
    }
    Ok(Facts {
      length,
      video,
      sounds: if audio.is_some() {
        streams.len().clamp(1, 16) as u8
      } else {
        0
      },
      audio,
    })
  }
}

fn media_type(major: &GUID, subtype: &GUID) -> Result<IMFMediaType> {
  // SAFETY: plain creation and settings.
  unsafe {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
    t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
    Ok(t)
  }
}

fn seek(reader: &IMFSourceReader, at: Us) -> Result<()> {
  let at = PROPVARIANT {
    Anonymous: PROPVARIANT_0 {
      Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
        vt: VT_I8,
        Anonymous: PROPVARIANT_0_0_0 {
          hVal: at.max(0) * TICKS,
        },
        ..PROPVARIANT_0_0::default()
      }),
    },
  };
  // SAFETY: the position lives for the call, and holds nothing to free.
  unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &raw const at) }
}

/// A sample's bytes, all in one piece.
fn bytes(sample: &IMFSample) -> Result<Vec<u8>> {
  // SAFETY: the buffer is locked while it is copied.
  unsafe {
    let buffer = sample.ConvertToContiguousBuffer()?;
    let mut at = std::ptr::null_mut();
    let mut len = 0;
    buffer.Lock(&raw mut at, None, Some(&raw mut len))?;
    let out = std::slice::from_raw_parts(at, len as usize).to_vec();
    buffer.Unlock()?;
    Ok(out)
  }
}

/// A sample read, and when it is.
struct Read {
  sample: Option<IMFSample>,
  at: Us,
  ended: bool,
}

fn read(reader: &IMFSourceReader, stream: u32) -> Result<Read> {
  let (mut flags, mut ticks, mut sample) = (0, 0, None);
  // SAFETY: the out pointers live for the call.
  unsafe {
    reader.ReadSample(
      stream,
      0,
      None,
      Some(&raw mut flags),
      Some(&raw mut ticks),
      Some(&raw mut sample),
    )?;
  }
  Ok(Read {
    sample,
    at: ticks / TICKS,
    ended: flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0,
  })
}

/// So far reading on is as good as a jump: that begins at the last whole
/// picture before, which are often seconds apart.
const ON: Us = SECOND;

/// A file's pictures, at a size: brightness, then color at half size.
pub struct Pictures {
  reader: IMFSourceReader,
  /// As they are seen.
  pub size: (u32, u32),
  /// How they lie in the file, and how large they are there.
  turn: Turn,
  lying: (u32, u32),
  /// What the numbers mean, as the file has them.
  colors: Colors,
  /// The time in the reader's count that is the file's 0.
  begins: Us,
  /// The last picture read, and when it began.
  last: Option<(Us, Vec<u8>)>,
  /// The time after the last read: reading on from there needs no jump.
  next: Us,
  /// Where it was on its way to when it was stopped: until there, reading on
  /// is what a jump would do too.
  toward: Us,
  ended: bool,
}

impl Pictures {
  /// # Errors
  /// If Windows can't read it, or not at this size.
  pub fn open(path: &Path, size: (u32, u32)) -> Result<Self> {
    let reader = open(path, true)?;
    // Even sizes: color comes at half size.
    let size = ((size.0.max(2) + 1) & !1, (size.1.max(2) + 1) & !1);
    // SAFETY: settings of a reader that lives for them.
    let (turn, lying, colors) = unsafe {
      reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
      reader.SetStreamSelection(video_stream(), true)?;
      let native = reader.GetNativeMediaType(video_stream(), 0)?;
      let turn = turn_of(&native);
      let lying = turn.size(size);
      let t = media_type(&MFMediaType_Video, &MFVideoFormat_NV12)?;
      t.SetUINT64(
        &MF_MT_FRAME_SIZE,
        (u64::from(lying.0) << 32) | u64::from(lying.1),
      )?;
      if let Some((n, d)) = rate_of(path, &native) {
        t.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(n) << 32) | u64::from(d))?;
      }
      // Only the size changes: the colors stay as the file has them. All
      // four are said, as what isn't is guessed by the size that is made, and
      // the picture converted to that.
      let has = |key| native.GetUINT32(key).ok();
      let (_, high) = native.GetUINT64(&MF_MT_FRAME_SIZE).map_or(lying, pair);
      let said = colors::Said {
        matrix: has(&MF_MT_YUV_MATRIX),
        range: has(&MF_MT_VIDEO_NOMINAL_RANGE),
        primaries: has(&MF_MT_VIDEO_PRIMARIES),
        transfer: has(&MF_MT_TRANSFER_FUNCTION),
      };
      let said = said.whole(high);
      for (key, value) in [
        (&MF_MT_YUV_MATRIX, said.matrix),
        (&MF_MT_VIDEO_NOMINAL_RANGE, said.range),
        (&MF_MT_VIDEO_PRIMARIES, said.primaries),
        (&MF_MT_TRANSFER_FUNCTION, said.transfer),
      ] {
        if let Some(value) = value {
          t.SetUINT32(key, value)?;
        }
      }
      reader.SetCurrentMediaType(video_stream(), None, &t)?;
      let now = reader.GetCurrentMediaType(video_stream())?;
      let colors = Colors::from_windows(
        now.GetUINT32(&MF_MT_YUV_MATRIX).ok(),
        now.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).ok(),
        high,
      );
      (turn, lying, colors)
    };
    Ok(Self {
      reader,
      size,
      turn,
      lying,
      colors,
      begins: times::begins(path, Kind::Picture, 0),
      last: None,
      next: Us::MAX,
      toward: 0,
      ended: false,
    })
  }

  /// A picture as it is seen, from one as the codec has it: that one may be
  /// larger, as codecs work in blocks (1080 lines come as 1088), and lie on
  /// its side.
  fn tidy(&self, raw: Vec<u8>) -> Vec<u8> {
    // SAFETY: a query of a reader that lives for it. Asked after a picture was
    // read: only then is it what the codec really gives.
    let stored = unsafe {
      let now = self.reader.GetCurrentMediaType(video_stream());
      now.and_then(|t| t.GetUINT64(&MF_MT_FRAME_SIZE))
    };
    let stored = stored.map_or(self.lying, pair);
    let mut picture = turn::cut(raw, stored, self.lying);
    colors::to_video(&mut picture, self.lying, self.colors);
    self.turn.picture(picture, self.lying)
  }

  /// The picture seen at a time of the file. Reading on from the last time
  /// goes straight on; anything else jumps there first. It gives up once
  /// `stop` says so, with none, and goes on from there the next time.
  ///
  /// # Errors
  /// If the codec fails.
  pub fn at(&mut self, at: Us, stop: impl Fn() -> bool) -> Result<Option<Vec<u8>>> {
    let at = at + self.begins;
    if let Some((from, picture)) = &self.last
      && *from <= at
      && (at < self.next || self.ended)
    {
      // The last one is still the one seen.
      return Ok(Some(picture.clone()));
    }
    let near = self.next <= at && at < self.next.max(self.toward) + ON;
    if !near {
      self.next = Us::MAX;
      go(&self.reader, at)?;
      self.last = None;
      self.ended = false;
    }
    self.toward = at;
    // Those on the way are only counted: getting one from the graphics card
    // takes longer than making it.
    let mut newest = None;
    while !self.ended {
      if newest.is_some() && stop() {
        self.last = None;
        return Ok(None);
      }
      let r = read(&self.reader, video_stream())?;
      self.ended = r.ended;
      let Some(sample) = r.sample else { continue };
      // SAFETY: a query of a sample that lives for it.
      let long = unsafe { sample.GetSampleDuration() }.map_or(33_333, |d| d / TICKS);
      self.next = r.at + long.max(1);
      newest = Some((r.at, sample));
      if self.next > at {
        break;
      }
    }
    if let Some((from, sample)) = newest {
      self.last = Some((from, self.tidy(bytes(&sample)?)));
    }
    Ok(self.last.as_ref().map(|(_, p)| p.clone()))
  }
}

/// A file's sound, as two channels at the mixer's rate.
pub struct Sound {
  reader: IMFSourceReader,
  resampler: Resampler,
  /// What came out of the resampler and wasn't taken yet.
  ready: Vec<f32>,
  /// So many samples of silence go before it: the sound begins later than
  /// the file.
  silent: usize,
  /// The time in the reader's count that is the file's 0.
  begins: Us,
  /// Frames until then that were not passed yet, or, below 0, that are
  /// missing: for [`Sound::next_heard`], once it has begun.
  before: Option<i64>,
  /// Pieces that were read already, to know when they are.
  ahead: VecDeque<(Us, Vec<f32>)>,
  /// Nothing was read yet since the beginning, or a jump.
  fresh: bool,
  channels: usize,
  ended: bool,
  /// The reader's number of the track of sound read.
  stream: u32,
  rate: u32,
}

impl Sound {
  /// One of a file's tracks of sound, from 0.
  ///
  /// # Errors
  /// If Windows can't read its sound.
  pub fn open(path: &Path, which: u8) -> Result<Self> {
    let reader = open(path, false)?;
    let stream = audio_streams(&reader, path)
      .get(usize::from(which))
      .copied()
      .unwrap_or(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32);
    // SAFETY: settings of a reader that lives for them.
    let (rate, channels) = unsafe {
      reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
      reader.SetStreamSelection(stream, true)?;
      let t = media_type(&MFMediaType_Audio, &MFAudioFormat_Float)?;
      t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
      reader.SetCurrentMediaType(stream, None, &t)?;
      let now = reader.GetCurrentMediaType(stream)?;
      (
        now.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
        now.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
      )
    };
    let begins = times::begins(path, Kind::Sound, usize::from(which));
    Ok(Self {
      reader,
      begins,
      before: None,
      ahead: VecDeque::new(),
      fresh: true,
      resampler: Resampler::new(rate, channels as u16),
      ready: Vec::new(),
      silent: 0,
      channels: channels as usize,
      ended: false,
      stream,
      rate,
    })
  }

  /// The next piece of the sound from the file's 0 on, read from the
  /// beginning: interleaved, at its own rate.
  ///
  /// # Errors
  /// If the codec fails.
  pub fn next_heard(&mut self) -> Result<Option<Vec<f32>>> {
    let mut before = match self.before {
      Some(before) => before,
      None => match self.next_raw()? {
        Some((at, raw)) => {
          self.ahead.push_front((at, raw));
          (self.begins - at) * i64::from(self.rate) / SECOND
        }
        None => 0,
      },
    };
    if before < 0 {
      let frames = before.unsigned_abs().min(u64::from(self.rate));
      self.before = Some(before + frames.cast_signed());
      return Ok(Some(vec![0.0; frames as usize * self.channels]));
    }
    while let Some((_, mut raw)) = self.next_raw()? {
      let frames = (raw.len() / self.channels.max(1)) as i64;
      let drop = before.min(frames);
      before -= drop;
      self.before = Some(before);
      if drop < frames {
        raw.drain(..drop as usize * self.channels);
        return Ok(Some(raw));
      }
    }
    Ok(None)
  }

  /// The next piece as it is in the file, and when: interleaved, at its own
  /// rate. Of the very first Windows says 0 even where it is not: a run-up
  /// that is before, or one after a while of nothing. The second tells.
  fn next_raw(&mut self) -> Result<Option<(Us, Vec<f32>)>> {
    if let Some(piece) = self.ahead.pop_front() {
      return Ok(Some(piece));
    }
    let piece = self.read_raw()?;
    if !std::mem::take(&mut self.fresh) {
      return Ok(piece);
    }
    let Some((mut at, raw)) = piece else {
      return Ok(None);
    };
    if at == 0
      && let Some((next, more)) = self.read_raw()?
    {
      let real = next - self.lasts(&raw);
      // Times in whole thousandths aren't meant.
      if real.abs() > 2000 {
        at = real;
      }
      self.ahead.push_back((next, more));
    }
    Ok(Some((at, raw)))
  }

  /// How long a piece is.
  fn lasts(&self, raw: &[f32]) -> Us {
    let frames = raw.len() / self.channels.max(1);
    frames as i64 * SECOND / i64::from(self.rate.max(1))
  }

  fn read_raw(&mut self) -> Result<Option<(Us, Vec<f32>)>> {
    while !self.ended {
      let r = read(&self.reader, self.stream)?;
      self.ended = r.ended;
      if let Some(sample) = r.sample {
        let raw = bytes(&sample)?;
        let floats = raw
          .as_chunks::<4>()
          .0
          .iter()
          .map(|b| f32::from_le_bytes(*b))
          .collect();
        return Ok(Some((r.at, floats)));
      }
    }
    Ok(None)
  }

  /// Samples a second, as in the file.
  #[must_use]
  pub fn rate(&self) -> u32 {
    self.rate
  }

  #[must_use]
  pub fn channels(&self) -> usize {
    self.channels
  }
}

// SAFETY: Media Foundation's readers are free-threaded; one thread uses it at
// a time.
unsafe impl Send for Sound {}
// SAFETY: as for the sound.
unsafe impl Send for Pictures {}

impl Stream for Sound {
  fn seek(&mut self, at: Us) {
    let at = at + self.begins;
    let _ = go(&self.reader, at);
    self.ready.clear();
    self.ahead.clear();
    self.fresh = true;
    self.silent = 0;
    self.resampler.reset();
    self.ended = false;
    // What comes first may begin before, in files in fragments by seconds: it
    // is dropped.
    while let Ok(Some((began, raw))) = self.next_raw() {
      if began + self.lasts(&raw) <= at {
        continue;
      }
      let mut out = Vec::new();
      self.resampler.push(&raw, &mut out);
      let off = crate::mix::us_to_frames(at - began);
      let skip = off.max(0) as usize * 2;
      self.silent = (-off).max(0) as usize * 2;
      self.ready = out
        .get(skip.min(out.len())..)
        .map(<[f32]>::to_vec)
        .unwrap_or_default();
      break;
    }
  }

  fn read(&mut self, out: &mut [f32]) -> usize {
    let quiet = self.silent.min(out.len());
    self.silent -= quiet;
    let (before, out) = out.split_at_mut(quiet);
    before.fill(0.0);
    while self.ready.len() < out.len() {
      match self.next_raw() {
        Ok(Some((_, raw))) => {
          let mut more = Vec::new();
          self.resampler.push(&raw, &mut more);
          self.ready.extend_from_slice(&more);
        }
        _ => break,
      }
    }
    let n = self.ready.len().min(out.len()) / 2 * 2;
    out[..n].copy_from_slice(&self.ready[..n]);
    self.ready.drain(..n);
    usize::midpoint(quiet, n)
  }
}
