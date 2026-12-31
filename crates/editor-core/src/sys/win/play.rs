//! Plays the project's sound on the speakers the user chose for everything,
//! and keeps the time by it: pictures follow the sound.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
  AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
  AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
  MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::Result;

use super::reader::Sound;
use crate::mix::{Mixer, RATE, Stream, frames_to_us};
use crate::model::{Project, Source, Us};
use crate::wire::Said;

/// What is played, shared with the thread that plays it.
pub type Shared = Arc<Mutex<Project>>;

/// Playing, for as long as this is kept.
pub struct Playing {
  stop: Arc<AtomicBool>,
  clock: Arc<Clock>,
  thread: Option<JoinHandle<()>>,
}

/// Where playing is. The window is told from here: making a picture may take
/// a while, and the time goes on meanwhile.
struct Clock {
  at: AtomicI64,
  say: Sender<Said>,
}

impl Clock {
  fn set(&self, at: Us) {
    self.at.store(at, Ordering::Relaxed);
    let _ = self.say.send(Said::Clock(at));
  }
}

impl Playing {
  pub fn start(project: Shared, from: Us, say: Sender<Said>) -> Self {
    let stop = Arc::new(AtomicBool::new(false));
    let clock = Arc::new(Clock {
      at: AtomicI64::new(from),
      say,
    });
    let (s, c) = (stop.clone(), clock.clone());
    let thread = std::thread::Builder::new()
      .name("editor-sound".into())
      .spawn(move || {
        // SAFETY: this thread's own apartment.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // Checks keep quiet: time goes on without the speakers.
        let dry = std::env::var_os("EDITOR_DRY").is_some();
        if dry || speakers(&project, from, &s, &c).is_err() {
          // Without speakers, time goes on all the same.
          silent(c.at.load(Ordering::Relaxed), &s, &c);
        }
      })
      .ok();
    Self {
      stop,
      clock,
      thread,
    }
  }

  /// Where it is.
  #[must_use]
  pub fn at(&self) -> Us {
    self.clock.at.load(Ordering::Relaxed)
  }
}

impl Drop for Playing {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Relaxed);
    if let Some(t) = self.thread.take() {
      let _ = t.join();
    }
  }
}

fn silent(from: Us, stop: &AtomicBool, clock: &Clock) {
  let began = Instant::now();
  while !stop.load(Ordering::Relaxed) {
    std::thread::sleep(Duration::from_millis(10));
    let gone = began.elapsed().as_micros() as i64;
    clock.set(from + gone);
  }
}

#[must_use]
pub fn open_sound(s: &Source, stream: u8) -> Option<Box<dyn Stream>> {
  Sound::open(&s.path, stream)
    .ok()
    .map(|s| Box::new(s) as Box<dyn Stream>)
}

fn speakers(project: &Shared, from: Us, stop: &AtomicBool, clock: &Clock) -> Result<()> {
  // SAFETY: Windows' audio, used on this thread only; buffers are written
  // within what was asked for.
  unsafe {
    let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let format = WAVEFORMATEX {
      wFormatTag: 3, // IEEE float
      nChannels: 2,
      nSamplesPerSec: RATE,
      nAvgBytesPerSec: RATE * 8,
      nBlockAlign: 8,
      wBitsPerSample: 32,
      cbSize: 0,
    };
    // A tenth of a second ahead: a jump is heard soon after.
    client.Initialize(
      AUDCLNT_SHAREMODE_SHARED,
      AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
      1_000_000,
      0,
      &raw const format,
      None,
    )?;
    let size = client.GetBufferSize()?;
    let render: IAudioRenderClient = client.GetService()?;
    let mut mixer = Mixer::new(open_sound);
    let mut written: i64 = 0;
    let mut chunk = vec![0.0f32; size as usize * 2];
    client.Start()?;
    while !stop.load(Ordering::Relaxed) {
      let waiting = client.GetCurrentPadding()?;
      let free = size - waiting;
      if free > 0 {
        let at = from + frames_to_us(written);
        let out = &mut chunk[..free as usize * 2];
        {
          let p = project.lock().unwrap_or_else(PoisonError::into_inner);
          mixer.render(&p, at, out, 0.0);
        }
        let buffer = render.GetBuffer(free)?;
        std::ptr::copy_nonoverlapping(out.as_ptr().cast::<u8>(), buffer, out.len() * 4);
        render.ReleaseBuffer(free, 0)?;
        written += i64::from(free);
      }
      let heard = written - i64::from(client.GetCurrentPadding()?);
      clock.set(from + frames_to_us(heard));
      std::thread::sleep(Duration::from_millis(8));
    }
    let _ = client.Stop();
    Ok(())
  }
}
