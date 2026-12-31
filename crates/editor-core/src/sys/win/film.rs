//! Files of video and sound, written with Windows' encoders: what a stream is
//! like, its pieces, and what puts them into a file.

use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
  CODECAPI_AVEncMPVDefaultBPictureCount, IMFAttributes, IMFDXGIDeviceManager, IMFMediaType,
  IMFSample, IMFSinkWriter, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
  MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
  MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
  MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_TRANSFER_FUNCTION,
  MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES, MF_MT_YUV_MATRIX,
  MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
  MF_SINK_WRITER_DISABLE_THROTTLING, MFAudioFormat_AAC, MFAudioFormat_MP3, MFAudioFormat_PCM,
  MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
  MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFNominalRange_16_235,
  MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
  MFVideoPrimaries_BT709, MFVideoTransFunc_709, MFVideoTransferMatrix_BT709,
  eAVEncH264VProfile_High,
};
use windows::core::{GUID, HSTRING, Result};

use super::reader::TICKS;
use crate::mix::RATE;
use crate::model::Us;

/// Frames a second are written as a fraction of this: 29.97 is 29970/1000.
const PER: u64 = 1000;

fn media_type(major: &GUID, subtype: &GUID) -> Result<IMFMediaType> {
  // SAFETY: plain creation and settings.
  unsafe {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
    t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
    Ok(t)
  }
}

/// How pictures are written.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
  /// Both even.
  pub size: (u32, u32),
  pub fps: f32,
  /// Bits a second.
  pub bits: u32,
  pub hevc: bool,
  /// With all that H.264 can do, which every player knows by now, and not
  /// only the little that is quick to write: better at the same size.
  pub fine: bool,
}

/// Of a stream of pictures: as it is in the file, and as it is given (NV12).
///
/// # Errors
/// If Windows' media parts aren't there.
pub fn video_types(p: &Picture) -> Result<(IMFMediaType, IMFMediaType)> {
  let subtype = if p.hevc {
    MFVideoFormat_HEVC
  } else {
    MFVideoFormat_H264
  };
  let size = (u64::from(p.size.0) << 32) | u64::from(p.size.1);
  let rate = (u64::from((p.fps * PER as f32).round() as u32) << 32) | PER;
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
    out.SetUINT32(&MF_MT_AVG_BITRATE, p.bits)?;
    if p.fine && !p.hevc {
      out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
    }
    Ok((out, input))
  }
}

/// What Windows' own encoder is asked for: no pictures made of later ones, or
/// the file begins a picture late.
///
/// # Errors
/// If Windows' media parts aren't there.
pub fn in_order() -> Result<IMFAttributes> {
  // SAFETY: plain creation and a setting.
  unsafe {
    let mut with: Option<IMFAttributes> = None;
    MFCreateAttributes(&raw mut with, 1)?;
    let with = with.ok_or_else(windows::core::Error::empty)?;
    with.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
    Ok(with)
  }
}

/// Of a stream of sound: as it is in the file (AAC, or MP3), and as it is
/// given (16 bits, two channels, [`RATE`]).
///
/// # Errors
/// If Windows' media parts aren't there.
pub fn sound_types(mp3: bool, bits: u32) -> Result<(IMFMediaType, IMFMediaType)> {
  // SAFETY: settings of types made here.
  unsafe {
    let (subtype, bytes) = if mp3 {
      (MFAudioFormat_MP3, 320_000 / 8)
    } else {
      (MFAudioFormat_AAC, bits / 8)
    };
    let out = media_type(&MFMediaType_Audio, &subtype)?;
    out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
    out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
    if mp3 {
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

/// A piece of a stream, and when it is.
///
/// # Errors
/// If there is no memory for it.
pub fn sample(bytes: &[u8], at: Us, long: Us) -> Result<IMFSample> {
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

/// Sound as it is given.
#[must_use]
pub fn pcm16(floats: &[f32]) -> Vec<u8> {
  floats
    .iter()
    .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
    .collect()
}

/// What writes a file, of the kind its name says. With the graphics card's
/// encoder if there is one to use, or with Windows' own. What is written as
/// it happens isn't made to wait for a stream that has nothing yet.
///
/// # Errors
/// If the file can't be made, or Windows' media parts aren't there.
pub fn writer(to: &Path, card: Option<&IMFDXGIDeviceManager>, live: bool) -> Result<IMFSinkWriter> {
  // SAFETY: plain creation and settings.
  unsafe {
    let mut with: Option<IMFAttributes> = None;
    MFCreateAttributes(&raw mut with, 3)?;
    let with = with.ok_or_else(windows::core::Error::empty)?;
    let hardware = u32::from(card.is_some());
    with.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hardware)?;
    if live {
      with.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    }
    if let Some(card) = card {
      with.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, card)?;
    }
    MFCreateSinkWriterFromURL(&HSTRING::from(to.as_os_str()), None, &with)
  }
}
