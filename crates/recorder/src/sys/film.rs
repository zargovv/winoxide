//! The file a recording goes into. Pictures stay on the graphics card all the
//! way: it cuts the part out, turns it into what encoders take, and encodes
//! it.

use std::mem::ManuallyDrop;

use editor_core::Us;
use editor_core::sys::win::film::{self, pcm16, sample, sound_types, video_types};
use editor_core::sys::win::reader::TICKS;
use windows::Win32::Graphics::Direct3D11::{
  D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV,
  D3D11_TEXTURE2D_DESC, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
  D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
  D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
  D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
  D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice,
  ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
};
use windows::Win32::Graphics::Dxgi::Common::{
  DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
  DXGI_RATIONAL,
};
use windows::Win32::Media::MediaFoundation::{
  IMF2DBuffer, IMFAttributes, IMFDXGIBuffer, IMFMediaType, IMFSample, IMFSinkWriter,
  IMFVideoSampleAllocatorEx, MF_E_SAMPLEALLOCATOR_EMPTY, MF_SA_D3D11_BINDFLAGS, MFCreateAttributes,
  MFCreateVideoSampleAllocatorEx,
};
use windows::core::{Error, Interface as _, Result};

use super::screen::{Screen, rect};
use super::{Card, shape};
use crate::plan;
use crate::wire::{Area, Wish};

/// Pictures that wait for the encoder, at most. One more is left out.
const WAITING: u32 = 12;
/// An encoder that doesn't take the size only says so some pictures later.
const EARLY: u32 = 120;
/// Bits a second of the sound.
const SOUND: u32 = 192_000;

pub struct Film {
  writer: IMFSinkWriter,
  video: u32,
  sound: u32,
  blank: IMFVideoSampleAllocatorEx,
  cut: Cut,
  /// When in the recording the file begins: with its first picture.
  pub from: Option<Us>,
  written: u32,
  /// With the graphics card's encoder.
  on_card: bool,
}

impl Film {
  /// # Errors
  /// If the file can't be made, or the graphics card can't do it.
  pub fn new(wish: &Wish, card: &Card, screen: &Screen, on_card: bool) -> Result<Self> {
    let (part, size) = shape(wish);
    let writer = film::writer(&wish.to, on_card.then_some(card.manager), true)?;
    let (out, input) = video_types(&film::Picture {
      size,
      fps: wish.fps as f32,
      bits: plan::bits(size, wish.fps),
      hevc: false,
      fine: false,
    })?;
    // SAFETY: types made here, for a writer that lives for the calls.
    let (video, sound) = unsafe {
      let video = writer.AddStream(&out)?;
      writer.SetInputMediaType(video, &input, None)?;
      let (out, given) = sound_types(false, SOUND)?;
      let sound = writer.AddStream(&out)?;
      writer.SetInputMediaType(sound, &given, None)?;
      writer.BeginWriting()?;
      (video, sound)
    };
    Ok(Self {
      blank: blank(card, &input)?,
      cut: Cut::new(card, screen.size, part, size)?,
      writer,
      video,
      sound,
      from: None,
      written: 0,
      on_card,
    })
  }

  /// So little was written that the encoder may still turn out not to do it,
  /// and there is another.
  #[must_use]
  pub fn is_new(&self) -> bool {
    self.on_card && self.written < EARLY
  }

  /// Writes what the screen shows now. If the encoder is that far behind, or
  /// nothing was shown yet, the picture before stays longer.
  ///
  /// # Errors
  /// If the encoder, the graphics card or the disk fails.
  pub fn picture(&mut self, card: &Card, screen: &Screen, at: Us, long: Us) -> Result<()> {
    let Some(look) = screen.look()? else {
      return Ok(());
    };
    // SAFETY: a sample of this writer's stream; its texture is drawn before
    // it is given away.
    unsafe {
      let to = match self.blank.AllocateSample() {
        Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => return Ok(()),
        got => got?,
      };
      self.cut.draw(card, &look.texture, &to)?;
      drop(look);
      // Taken for empty otherwise, and refused.
      let buffer = to.GetBufferByIndex(0)?;
      let full = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
      buffer.SetCurrentLength(full)?;
      let from = *self.from.get_or_insert(at);
      to.SetSampleTime((at - from) * TICKS)?;
      to.SetSampleDuration(long * TICKS)?;
      self.writer.WriteSample(self.video, &to)?;
    }
    self.written += 1;
    Ok(())
  }

  /// Sound from a time on that isn't before the file begins.
  ///
  /// # Errors
  /// If the encoder or the disk fails.
  pub fn sound(&mut self, sound: &[f32], at: Us, long: Us) -> Result<()> {
    let s = sample(&pcm16(sound), at - self.from.unwrap_or(at), long)?;
    // SAFETY: a sample for the stream added for sound.
    unsafe { self.writer.WriteSample(self.sound, &s) }
  }

  /// Puts the file together.
  ///
  /// # Errors
  /// If the encoder or the disk fails.
  pub fn end(self) -> Result<()> {
    // SAFETY: all was written.
    unsafe { self.writer.Finalize() }
  }
}

/// Where the pictures for the encoder come from: each is used again once the
/// encoder is done with it.
fn blank(card: &Card, kind: &IMFMediaType) -> Result<IMFVideoSampleAllocatorEx> {
  // SAFETY: plain creation and settings; what is asked for is of the kind
  // that its place is.
  unsafe {
    let mut made: Option<IMFVideoSampleAllocatorEx> = None;
    let place = (&raw mut made).cast();
    MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, place)?;
    let made = made.ok_or_else(Error::empty)?;
    made.SetDirectXManager(card.manager)?;
    let mut with: Option<IMFAttributes> = None;
    MFCreateAttributes(&raw mut with, 1)?;
    let with = with.ok_or_else(Error::empty)?;
    let used = D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0;
    with.SetUINT32(&MF_SA_D3D11_BINDFLAGS, used as u32)?;
    made.InitializeSampleAllocatorEx(2, WAITING, &with, kind)?;
    Ok(made)
  }
}

/// Cuts a part out of the screen's picture, at the file's size and in the
/// file's colors.
struct Cut {
  device: ID3D11VideoDevice,
  context: ID3D11VideoContext1,
  kinds: ID3D11VideoProcessorEnumerator,
  by: ID3D11VideoProcessor,
  /// The screen's size it was made for.
  screen: (u32, u32),
  part: Area,
  size: (u32, u32),
}

impl Cut {
  fn new(card: &Card, screen: (u32, u32), part: Area, size: (u32, u32)) -> Result<Self> {
    let pace = DXGI_RATIONAL {
      Numerator: 60,
      Denominator: 1,
    };
    let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
      InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
      InputFrameRate: pace,
      InputWidth: screen.0,
      InputHeight: screen.1,
      OutputFrameRate: pace,
      OutputWidth: size.0,
      OutputHeight: size.1,
      Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    };
    // SAFETY: made with a device that lives for the calls.
    unsafe {
      let device: ID3D11VideoDevice = card.device.cast()?;
      let context: ID3D11VideoContext1 = card.device.GetImmediateContext()?.cast()?;
      let kinds = device.CreateVideoProcessorEnumerator(&raw const desc)?;
      let by = device.CreateVideoProcessor(&kinds, 0)?;
      context.VideoProcessorSetStreamAutoProcessingMode(&by, 0, false);
      context.VideoProcessorSetStreamColorSpace1(&by, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
      context.VideoProcessorSetOutputColorSpace1(&by, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
      Ok(Self {
        device,
        context,
        kinds,
        by,
        screen,
        part,
        size,
      })
    }
  }

  /// The part of a screen of the size it has now.
  fn aim(&self, now: (u32, u32)) {
    let from = Area {
      x: self.part.x.min(now.0 as i32 - 2).max(0),
      y: self.part.y.min(now.1 as i32 - 2).max(0),
      ..self.part
    };
    let from = Area {
      w: from.w.min(now.0 as i32 - from.x),
      h: from.h.min(now.1 as i32 - from.y),
      ..from
    };
    // What is left of it keeps its place and size in the picture.
    let by = |v: i32, to: u32, of: i32| (v * to as i32) / of.max(1);
    let to = Area {
      x: 0,
      y: 0,
      w: by(from.w, self.size.0, self.part.w),
      h: by(from.h, self.size.1, self.part.h),
    };
    let (from, to) = (rect(from), rect(to));
    // SAFETY: settings of our own processor.
    unsafe {
      let (c, by) = (&self.context, &self.by);
      c.VideoProcessorSetStreamSourceRect(by, 0, true, Some(&raw const from));
      c.VideoProcessorSetStreamDestRect(by, 0, true, Some(&raw const to));
    }
  }

  fn draw(&mut self, card: &Card, from: &ID3D11Texture2D, to: &IMFSample) -> Result<()> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: writes the description.
    unsafe { from.GetDesc(&raw mut desc) };
    let now = (desc.Width, desc.Height);
    if now != self.screen {
      *self = Self::new(card, now, self.part, self.size)?;
    }
    self.aim(now);
    // SAFETY: views of textures that live for the call; the view that the
    // stream holds is let go of after it.
    unsafe {
      let buffer: IMFDXGIBuffer = to.GetBufferByIndex(0)?.cast()?;
      let mut texture: Option<ID3D11Texture2D> = None;
      buffer.GetResource(&ID3D11Texture2D::IID, (&raw mut texture).cast())?;
      let texture = texture.ok_or_else(Error::empty)?;
      let out = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
          Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
        },
      };
      let mut drawn = None;
      self.device.CreateVideoProcessorOutputView(
        &texture,
        &self.kinds,
        &raw const out,
        Some(&raw mut drawn),
      )?;
      let drawn = drawn.ok_or_else(Error::empty)?;
      let seen = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
        FourCC: 0,
        ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
          Texture2D: D3D11_TEX2D_VPIV {
            MipSlice: 0,
            ArraySlice: 0,
          },
        },
      };
      let mut view = None;
      self.device.CreateVideoProcessorInputView(
        from,
        &self.kinds,
        &raw const seen,
        Some(&raw mut view),
      )?;
      let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
        Enable: true.into(),
        pInputSurface: ManuallyDrop::new(view),
        ..Default::default()
      };
      let done = self
        .context
        .VideoProcessorBlt(&self.by, &drawn, 0, std::slice::from_ref(&stream));
      ManuallyDrop::drop(&mut stream.pInputSurface);
      done
    }
  }
}
