//! Videos, with the player that is part of Windows: what browsers and Windows'
//! own apps use. It reads and decodes on the graphics card where that can, and
//! on the processor where it can't, plays the sound, and keeps both together.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use photos::fitted;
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
use windows::Win32::Media::MediaFoundation::{
  MF_MEDIA_ENGINE_AUDIOONLY, MF_MEDIA_ENGINE_READY_HAVE_METADATA, MF_MT_MAJOR_TYPE, MF_SD_LANGUAGE,
  MF_SD_STREAM_NAME, MFMediaType_Audio,
};
use windows::Win32::System::Com::StructuredStorage::{
  PropVariantClear, PropVariantToGUID, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::core::{BSTR, Error, HSTRING, Interface as _, Result};

use super::stage::{Shared, Stage};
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
/// A track of sound played beside is put back in step when it is this far
/// off, in seconds.
const ASTRAY: f64 = 0.12;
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

/// One more track of sound, played beside the video by a player of its own:
/// Windows' player hears one track of a file at a time.
struct Companion {
  engine: IMFMediaEngineEx,
  /// The player's number of the stream it plays.
  stream: u32,
  /// Its stream is chosen: the file was read far enough for that.
  ready: bool,
}

impl Drop for Companion {
  fn drop(&mut self) {
    // SAFETY: our own, and not used after that.
    let _ = unsafe { self.engine.Shutdown() };
  }
}

/// Plays a file from what Windows opens: as an address, some names would
/// mean something else.
///
/// # Safety
/// The player must be one that isn't shut down.
unsafe fn give_file(engine: &IMFMediaEngineEx, path: &Path) -> Result<()> {
  let name = HSTRING::from(path.as_os_str());
  // SAFETY: as the caller says; the file frees itself.
  unsafe {
    let file = MFCreateFile(
      MF_ACCESSMODE_READ,
      MF_OPENMODE_FAIL_IF_NOT_EXIST,
      MF_FILEFLAGS_NONE,
      &name,
    )?;
    engine.SetSourceFromByteStream(&file, &BSTR::from_wide(&name))
  }
}

/// Text a stream is said to have, if any.
///
/// # Safety
/// The player must be one that isn't shut down.
unsafe fn stream_text(
  engine: &IMFMediaEngineEx,
  stream: u32,
  key: &windows::core::GUID,
) -> Option<String> {
  // SAFETY: as the caller says; what is given is freed as it was made.
  unsafe {
    let mut value = engine.GetStreamAttribute(stream, key).ok()?;
    let text = PropVariantToStringAlloc(&raw const value).ok();
    let _ = PropVariantClear(&raw mut value);
    let text = text?;
    let out = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    out.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
  }
}

/// A file's tracks of sound: the player's numbers, and what each is called.
///
/// # Safety
/// The player must be one that isn't shut down, and the file's streams known.
unsafe fn sound_streams(engine: &IMFMediaEngineEx) -> Vec<(u32, String)> {
  // SAFETY: as the caller says; what is given is freed as it was made.
  unsafe {
    let count = engine.GetNumberOfStreams().unwrap_or(0).min(64);
    (0..count)
      .filter(|i| {
        let Ok(mut kind) = engine.GetStreamAttribute(*i, &MF_MT_MAJOR_TYPE) else {
          return false;
        };
        let major = PropVariantToGUID(&raw const kind);
        let _ = PropVariantClear(&raw mut kind);
        major.is_ok_and(|m| m == MFMediaType_Audio)
      })
      .map(|i| {
        let name = stream_text(engine, i, &MF_SD_STREAM_NAME)
          .or_else(|| stream_text(engine, i, &MF_SD_LANGUAGE))
          .unwrap_or_default();
        (i, name)
      })
      .collect()
  }
}

pub struct Film {
  n: u32,
  engine: IMFMediaEngineEx,
  path: PathBuf,
  sound: Sound,
  repeat: bool,
  /// The player's numbers of the file's tracks of sound.
  voices: Vec<u32>,
  /// Those heard beside the first one chosen.
  companions: Vec<Companion>,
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
      engine.SetLoop(repeat)?;
      give_file(&engine, path)?;
      engine.Play()?;
      engine
    };
    let mut film = Self {
      n,
      engine,
      path: path.to_path_buf(),
      sound,
      repeat,
      voices: Vec::new(),
      companions: Vec::new(),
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

  pub fn sound(&mut self, sound: Sound) {
    self.sound = sound;
    // As it is heard: half the way is about half as loud.
    let volume = f64::from(sound.volume.clamp(0.0, 1.0)).powi(2);
    let engines = std::iter::once(&self.engine).chain(self.companions.iter().map(|c| &c.engine));
    for engine in engines {
      // SAFETY: settings of our own players.
      unsafe {
        let _ = engine.SetVolume(volume);
        let _ = engine.SetMuted(sound.muted);
      }
    }
  }

  pub fn repeat(&mut self, on: bool) {
    self.repeat = on;
    let engines = std::iter::once(&self.engine).chain(self.companions.iter().map(|c| &c.engine));
    for engine in engines {
      // SAFETY: a setting of our own players.
      let _ = unsafe { engine.SetLoop(on) };
    }
  }

  /// Which tracks of sound are heard, a bit each: the first chosen by the
  /// video's own player, each of the others by one beside it.
  pub fn voices(&mut self, on: u32, films: &Films) {
    let chosen: Vec<u32> = self
      .voices
      .iter()
      .enumerate()
      .filter(|(i, _)| *i < 32 && on & (1 << i) != 0)
      .map(|(_, s)| *s)
      .collect();
    let Some((&first, rest)) = chosen.split_first() else {
      return;
    };
    self.hear(first);
    self.companions.retain(|c| rest.contains(&c.stream));
    for &stream in rest {
      if self.companions.iter().any(|c| c.stream == stream) {
        continue;
      }
      match self.companion(stream, films) {
        Ok(c) => self.companions.push(c),
        Err(e) => eprintln!("viewer: a track of sound can't be played beside: {e}"),
      }
    }
    self.sound(self.sound);
    self.follow();
  }

  /// The one track of sound the video's own player plays.
  fn hear(&self, voice: u32) {
    // SAFETY: settings of our own player.
    unsafe {
      let is_so = |s: u32| {
        let on = self.engine.GetStreamSelection(s);
        on.is_ok_and(|on| on.as_bool() == (s == voice))
      };
      if self.voices.iter().all(|s| is_so(*s)) {
        return;
      }
      for &s in &self.voices {
        let _ = self.engine.SetStreamSelection(s, s == voice);
      }
      let _ = self.engine.ApplyStreamSelections();
    }
  }

  fn companion(&self, stream: u32, films: &Films) -> Result<Companion> {
    // Nobody listens to what happens in it: it follows the video.
    let (words, _) = std::sync::mpsc::channel();
    let ear: IMFMediaEngineNotify = Ear { n: u32::MAX, words }.into();
    // SAFETY: the objects free themselves, and are given to each other while
    // they are there.
    let engine = unsafe {
      let mut with: Option<IMFAttributes> = None;
      MFCreateAttributes(&raw mut with, 1)?;
      let with = with.ok_or_else(Error::empty)?;
      with.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
      let flags = MF_MEDIA_ENGINE_AUDIOONLY.0 as u32;
      let engine: IMFMediaEngineEx = films.factory.CreateInstance(flags, &with)?.cast()?;
      engine.SetLoop(self.repeat)?;
      give_file(&engine, &self.path)?;
      engine
    };
    Ok(Companion {
      engine,
      stream,
      ready: false,
    })
  }

  /// Keeps the tracks played beside in step with the video.
  fn follow(&mut self) {
    // SAFETY: only our own players.
    unsafe {
      let at = self.engine.GetCurrentTime();
      let playing = self.is_playing();
      for c in &mut self.companions {
        let engine = &c.engine;
        if !c.ready {
          if engine.GetReadyState() < MF_MEDIA_ENGINE_READY_HAVE_METADATA.0 as u16 {
            continue;
          }
          for s in 0..engine.GetNumberOfStreams().unwrap_or(0) {
            let _ = engine.SetStreamSelection(s, s == c.stream);
          }
          let _ = engine.ApplyStreamSelections();
          c.ready = true;
        }
        if at.is_finite()
          && !engine.IsSeeking().as_bool()
          && (engine.GetCurrentTime() - at).abs() > ASTRAY
        {
          let _ = engine.SetCurrentTime(at);
        }
        let going = !engine.IsPaused().as_bool() && !engine.IsEnded().as_bool();
        if playing && !going {
          let _ = engine.Play();
        } else if !playing && going {
          let _ = engine.Pause();
        }
      }
    }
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
    self.follow();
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
    self.follow();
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
    // SAFETY: the file's streams are known now.
    let streams = unsafe { sound_streams(&self.engine) };
    self.voices = streams.iter().map(|(s, _)| *s).collect();
    // Windows begins with one of its own choice: the second in files its own
    // writer made, such as Shutter's.
    if let Some(&first) = self.voices.first() {
      self.hear(first);
    }
    if streams.len() > 1 {
      let names = streams.into_iter().map(|(_, name)| name).collect();
      voice.say(&Said::Voices(self.n, names));
    }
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
      self.follow();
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
