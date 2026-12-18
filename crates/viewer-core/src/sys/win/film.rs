//! Videos, with the player that is part of Windows: what browsers and Windows'
//! own apps use. It reads and decodes on the graphics card where that can, and
//! on the processor where it can't, plays the sound, and keeps both together.

use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::{
  CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngineClassFactory,
  IMFMediaEngineEx, IMFMediaEngineNotify, MF_ACCESSMODE_READ, MF_FILEFLAGS_NONE,
  MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED,
  MF_MEDIA_ENGINE_EVENT_ENDED, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
  MF_MEDIA_ENGINE_EVENT_PAUSE, MF_MEDIA_ENGINE_EVENT_PLAYING, MF_MEDIA_ENGINE_EVENT_SEEKED,
  MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE, MF_MEDIA_ENGINE_SEEK_MODE_NORMAL,
  MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_VERSION, MFARGB,
  MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateFile, MFSTARTUP_FULL, MFStartup,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, Error, HSTRING, Interface as _, Result};

use super::stage::{Shared, Stage};
use crate::fitted;
use crate::helper::{Voice, Word};
use crate::wire::{Facts, Kind, Said, Sound};

/// The window may still copy one while the next is drawn.
const SLOTS: usize = 3;
/// How often the time is told while nothing else happens.
const TELLS: Duration = Duration::from_millis(100);
/// A picture comes some time after it was asked for, such as by a jump while
/// it is paused.
const COMES: Duration = Duration::from_millis(600);
/// A picture comes before that much was played, in seconds.
const BLIND: f64 = 2.0;
pub const NO_CODEC: &str = "Windows has no codec for this video";

/// Hears what happens in a player.
#[expect(
  clippy::inline_always,
  clippy::ref_as_ptr,
  reason = "written by the macro that makes it an object of Windows'"
)]
mod ear {
  use std::sync::mpsc::Sender;

  use windows::Win32::Media::MediaFoundation::{IMFMediaEngineNotify, IMFMediaEngineNotify_Impl};
  use windows::core::{Result, implement};

  use crate::helper::Word;

  #[implement(IMFMediaEngineNotify)]
  pub(super) struct Ear {
    pub(super) n: u32,
    pub(super) words: Sender<Word>,
  }

  impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, _: usize, _: u32) -> Result<()> {
      // It may come after the file was put away, when nobody listens.
      let _ = self.words.send(Word::Happened(self.n, event));
      Ok(())
    }
  }
}

use ear::Ear;

/// What makes players. Windows' media part is started with it.
pub struct Films {
  factory: IMFMediaEngineClassFactory,
  manager: IMFDXGIDeviceManager,
}

impl Films {
  pub fn new(stage: &Stage) -> Result<Self> {
    let (mut token, mut manager) = (0, None);
    // SAFETY: COM is started on this thread; the objects free themselves.
    unsafe {
      MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
      MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
      let manager: IMFDXGIDeviceManager = manager.ok_or_else(Error::empty)?;
      manager.ResetDevice(&stage.device, token)?;
      let factory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
      Ok(Self { factory, manager })
    }
  }
}

pub struct Film {
  n: u32,
  engine: IMFMediaEngineEx,
  /// In its own pixels, as it is to be seen. None until that is known.
  full: Option<(u32, u32)>,
  room: (u32, u32),
  slots: Vec<Shared>,
  at: usize,
  told: Option<Instant>,
  /// Pictures may come until then, though it is paused.
  lively: Instant,
  /// Where to go once it is where it goes now.
  wanted: Option<(f64, bool)>,
  ended: bool,
  /// There was a picture.
  drew: bool,
}

impl Drop for Film {
  fn drop(&mut self) {
    // SAFETY: our own, and not used after that.
    let _ = unsafe { self.engine.Shutdown() };
  }
}

/// What came of something that happened.
pub enum Went {
  On,
  Failed(String),
}

impl Film {
  /// Starts to play a file.
  pub fn open(
    (n, path): (u32, &Path),
    films: &Films,
    room: (u32, u32),
    sound: Sound,
    repeat: bool,
    words: &Sender<Word>,
  ) -> Result<Self> {
    let ear: IMFMediaEngineNotify = Ear {
      n,
      words: words.clone(),
    }
    .into();
    // SAFETY: the objects free themselves, and are given to each other while
    // they are there.
    let engine = unsafe {
      let mut with: Option<IMFAttributes> = None;
      MFCreateAttributes(&raw mut with, 3)?;
      let with = with.ok_or_else(Error::empty)?;
      with.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &films.manager)?;
      with.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
      let format = DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32;
      with.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, format)?;
      let engine: IMFMediaEngineEx = films.factory.CreateInstance(0, &with)?.cast()?;
      // Opened here: as an address, some names would mean something else.
      let name = HSTRING::from(path.as_os_str());
      let file = MFCreateFile(
        MF_ACCESSMODE_READ,
        MF_OPENMODE_FAIL_IF_NOT_EXIST,
        MF_FILEFLAGS_NONE,
        &name,
      )?;
      engine.SetLoop(repeat)?;
      engine.SetSourceFromByteStream(&file, &BSTR::from_wide(&name))?;
      engine.Play()?;
      engine
    };
    let film = Self {
      n,
      engine,
      full: None,
      room,
      slots: Vec::new(),
      at: 0,
      told: None,
      lively: Instant::now(),
      wanted: None,
      ended: false,
      drew: false,
    };
    film.sound(sound);
    Ok(film)
  }

  pub fn sound(&self, sound: Sound) {
    // As it is heard: half the way is about half as loud.
    let volume = f64::from(sound.volume.clamp(0.0, 1.0)).powi(2);
    // SAFETY: settings of our own player.
    unsafe {
      let _ = self.engine.SetVolume(volume);
      let _ = self.engine.SetMuted(sound.muted);
    }
  }

  pub fn repeat(&self, on: bool) {
    // SAFETY: a setting of our own player.
    let _ = unsafe { self.engine.SetLoop(on) };
  }

  pub fn play(&mut self, on: bool) {
    // SAFETY: our own player.
    unsafe {
      let _ = if on {
        if self.ended {
          self.ended = false;
          let _ = self.engine.SetCurrentTime(0.0);
        }
        self.engine.Play()
      } else {
        self.engine.Pause()
      };
    }
    self.told = None;
    self.lively = Instant::now() + COMES;
  }

  /// Goes to a time. While it is on its way to another, only the last one
  /// asked for is kept: so it follows a hand that drags.
  pub fn seek(&mut self, to: f64, exact: bool) {
    self.ended = false;
    self.lively = Instant::now() + COMES;
    // SAFETY: our own player.
    unsafe {
      if self.engine.IsSeeking().as_bool() {
        self.wanted = Some((to, exact));
        return;
      }
      let how = if exact {
        MF_MEDIA_ENGINE_SEEK_MODE_NORMAL
      } else {
        MF_MEDIA_ENGINE_SEEK_MODE_APPROXIMATE
      };
      let _ = self.engine.SetCurrentTimeEx(to.max(0.0), how);
    }
  }

  pub fn room(&mut self, room: (u32, u32)) {
    self.room = room;
    let size = self.full.map(|full| fitted(full, room));
    if self.slots.first().map(|s| s.size) != size {
      // The next picture makes others.
      self.slots.clear();
      self.lively = Instant::now() + COMES;
    }
  }

  fn is_playing(&self) -> bool {
    // SAFETY: only asks our own player.
    unsafe { !self.engine.IsPaused().as_bool() && !self.engine.IsEnded().as_bool() }
  }

  /// Whether pictures may come.
  pub fn is_lively(&self) -> bool {
    self.full.is_some() && (self.is_playing() || self.lively > Instant::now())
  }

  /// Whether the screen is to stay on.
  pub fn is_watched(&self) -> bool {
    self.full.is_some() && self.is_playing()
  }

  pub fn happened(&mut self, event: u32, voice: &mut Voice) -> Went {
    let is = |e: windows::Win32::Media::MediaFoundation::MF_MEDIA_ENGINE_EVENT| event == e.0 as u32;
    if is(MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA) {
      return self.loaded(voice);
    }
    if is(MF_MEDIA_ENGINE_EVENT_ERROR) {
      // SAFETY: only asks our own player.
      let code = unsafe { self.engine.GetError().map(|e| e.GetErrorCode()) };
      let unknown = code.is_ok_and(|c| c == MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED.0 as u16);
      return Went::Failed(if unknown {
        NO_CODEC.into()
      } else {
        "This video is damaged, or can't be read".into()
      });
    }
    if is(MF_MEDIA_ENGINE_EVENT_SEEKED) {
      self.lively = Instant::now() + COMES;
      if let Some((to, exact)) = self.wanted.take() {
        self.seek(to, exact);
      }
    }
    if is(MF_MEDIA_ENGINE_EVENT_ENDED) {
      self.ended = true;
    }
    if self.is_blind() {
      return Went::Failed(NO_CODEC.into());
    }
    if is(MF_MEDIA_ENGINE_EVENT_PLAYING)
      || is(MF_MEDIA_ENGINE_EVENT_PAUSE)
      || is(MF_MEDIA_ENGINE_EVENT_ENDED)
      || is(MF_MEDIA_ENGINE_EVENT_SEEKED)
    {
      self.tell_time(voice);
    }
    Went::On
  }

  fn loaded(&mut self, voice: &mut Voice) -> Went {
    let (mut wide, mut tall, mut across, mut down) = (0, 0, 0, 0);
    // SAFETY: only asks our own player; the answers go to our own variables.
    let (sized, length, sound) = unsafe {
      let engine = &self.engine;
      let sized = engine.HasVideo().as_bool()
        && engine
          .GetNativeVideoSize(Some(&raw mut wide), Some(&raw mut tall))
          .is_ok();
      let _ = engine.GetVideoAspectRatio(Some(&raw mut across), Some(&raw mut down));
      (sized, engine.GetDuration(), engine.HasAudio().as_bool())
    };
    if !sized || wide == 0 || tall == 0 {
      return Went::Failed("There is no picture in this file that Windows can show".into());
    }
    // Some have pixels that aren't square.
    if across > 0 && down > 0 {
      let shape = f64::from(across) / f64::from(down);
      wide = (f64::from(tall) * shape).round().max(1.0) as u32;
    }
    self.full = Some((wide, tall));
    let length = if length.is_finite() {
      length.max(0.0)
    } else {
      0.0
    };
    voice.say(&Said::Is(
      self.n,
      Facts {
        kind: Kind::Video,
        size: (wide, tall),
        length,
        sound,
      },
    ));
    self.lively = Instant::now() + COMES;
    Went::On
  }

  /// Draws the next picture, if it is time for one, and tells the time.
  pub fn tick(&mut self, stage: &Stage, voice: &mut Voice) -> Result<()> {
    let mut when = 0;
    // SAFETY: our own player; the time goes to a variable of our own. Asked
    // directly, as "nothing new" is a success too.
    let new = unsafe {
      (windows::core::Interface::vtable(&self.engine)
        .base__
        .OnVideoStreamTick)(
        windows::core::Interface::as_raw(&self.engine),
        &raw mut when,
      )
    };
    new.ok()?;
    if new == S_OK
      && let Some(full) = self.full
    {
      self.draw(full, stage, voice)?;
    }
    if self.told.is_none_or(|t| t.elapsed() >= TELLS) {
      self.tell_time(voice);
    }
    Ok(())
  }

  fn draw(&mut self, full: (u32, u32), stage: &Stage, voice: &mut Voice) -> Result<()> {
    if self.slots.is_empty() {
      let size = fitted(full, self.room);
      for slot in 0..SLOTS {
        let mut texture = stage.texture(size)?;
        if let Some(handle) = texture.give() {
          voice.say(&Said::Texture {
            n: self.n,
            slot: slot as u8,
            handle,
            size,
          });
        }
        self.slots.push(texture);
      }
    }
    self.at = (self.at + 1) % self.slots.len();
    let slot = &self.slots[self.at];
    let to = RECT {
      left: 0,
      top: 0,
      right: slot.size.0 as i32,
      bottom: slot.size.1 as i32,
    };
    let black = MFARGB {
      rgbAlpha: 255,
      ..MFARGB::default()
    };
    let drawn = slot.draw(|texture| {
      // SAFETY: the texture is as large as is said.
      unsafe {
        self
          .engine
          .TransferVideoFrame(texture, None, &raw const to, Some(&raw const black))
      }
    })?;
    if drawn {
      self.drew = true;
      voice.say(&Said::Frame(self.n, self.at as u8));
    }
    Ok(())
  }

  /// The picture that is shown, as large as the video is, and its time.
  pub fn grab(&self, stage: &Stage) -> Result<(Vec<u8>, (u32, u32), f64)> {
    let size = self.full.filter(|_| self.drew).ok_or_else(Error::empty)?;
    let texture = stage.own(size)?;
    let to = RECT {
      left: 0,
      top: 0,
      right: size.0 as i32,
      bottom: size.1 as i32,
    };
    // SAFETY: the texture is as large as is said, and the player our own.
    let at = unsafe {
      self
        .engine
        .TransferVideoFrame(&texture, None, &raw const to, None)?;
      self.engine.GetCurrentTime()
    };
    let mut all = stage.read(&texture, size)?;
    // Some say nothing about it.
    for p in all.as_chunks_mut::<4>().0 {
      p[3] = 255;
    }
    Ok((all, size, at))
  }

  /// It plays, but nothing is ever seen: of some formats Windows reads the file
  /// and not the pictures, and doesn't say so.
  pub fn is_blind(&self) -> bool {
    // SAFETY: only asks our own player.
    let at = || unsafe { self.engine.GetCurrentTime() };
    self.full.is_some() && !self.drew && (self.ended || at() > BLIND)
  }

  fn tell_time(&mut self, voice: &mut Voice) {
    self.told = Some(Instant::now());
    // SAFETY: only asks our own player.
    let at = unsafe { self.engine.GetCurrentTime() };
    voice.say(&Said::Time {
      n: self.n,
      at: if at.is_finite() { at } else { 0.0 },
      playing: self.is_playing(),
    });
  }
}
