//! What a device of sound hears, each on a thread of its own: what the
//! computer plays, whatever the program, or the microphone. When the user
//! chooses another device for sound, that one is heard from then on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use editor_core::Us;
use windows::Win32::Media::Audio::{
  AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_SHAREMODE_SHARED,
  AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
  AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient, IMMDevice,
  IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::{Error, Result};

use super::now;
use crate::sound::RATE;

/// How much Windows keeps for us, in hundreds of nanoseconds.
const KEPT: i64 = 5_000_000;
/// How often it is looked for new sound, and for another device.
const LOOK: Duration = Duration::from_millis(10);
const DEVICE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug)]
pub enum From {
  Computer,
  Microphone,
  /// A made-up tone of that pitch.
  Tone(f32),
}

pub struct Heard {
  /// By the computer's clock ([`now`]).
  pub at: Us,
  pub sound: Vec<f32>,
}

/// Hears for as long as this is kept.
pub struct Ear {
  pub heard: Receiver<Heard>,
  stop: Arc<AtomicBool>,
}

impl Ear {
  /// Waits until the device is open: some take a moment.
  ///
  /// # Errors
  /// If there is no such device, or Windows doesn't let us hear it.
  pub fn open(from: From) -> Result<Self> {
    let (tell, heard) = mpsc::channel();
    let (opened, opening) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    std::thread::Builder::new()
      .name("recorder-ear".into())
      .spawn(move || {
        // SAFETY: this thread's own apartment.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if let From::Tone(pitch) = from {
          let _ = opened.send(Ok(()));
          return tone(pitch, &tell, &stopped);
        }
        let mut device = Device::open(from);
        let _ = opened.send(device.as_ref().map(drop).map_err(Clone::clone));
        if device.is_err() {
          return;
        }
        while !stopped.load(Ordering::Relaxed) {
          let on = device.as_mut().ok().map(|d| d.listen(&tell, &stopped));
          if on != Some(Then::Again) {
            return;
          }
          // Pulled out, or another one was chosen.
          device = Device::open(from);
          while device.is_err() && !stopped.load(Ordering::Relaxed) {
            std::thread::sleep(DEVICE);
            device = Device::open(from);
          }
        }
      })
      .map_err(|_| Error::empty())?;
    opening.recv().map_err(|_| Error::empty())??;
    Ok(Self { heard, stop })
  }
}

impl Drop for Ear {
  fn drop(&mut self) {
    self.stop.store(true, Ordering::Relaxed);
  }
}

#[derive(PartialEq, Eq)]
enum Then {
  /// With the device there is now.
  Again,
  Stop,
}

struct Device {
  from: From,
  devices: IMMDeviceEnumerator,
  id: String,
  client: IAudioClient,
  capture: IAudioCaptureClient,
}

/// The one the user chose for everything.
fn chosen(devices: &IMMDeviceEnumerator, from: From) -> Result<(IMMDevice, String)> {
  let flow = if matches!(from, From::Computer) {
    eRender
  } else {
    eCapture
  };
  // SAFETY: the name is copied before it is freed.
  unsafe {
    let device = devices.GetDefaultAudioEndpoint(flow, eConsole)?;
    let id = device.GetId()?;
    let name = String::from_utf16_lossy(id.as_wide());
    CoTaskMemFree(Some(id.0.cast()));
    Ok((device, name))
  }
}

impl Device {
  fn open(from: From) -> Result<Self> {
    // SAFETY: Windows' audio, used on this thread only.
    unsafe {
      let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
      let (device, id) = chosen(&devices, from)?;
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
      let mut how = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
      if matches!(from, From::Computer) {
        how |= AUDCLNT_STREAMFLAGS_LOOPBACK;
      }
      client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        how,
        KEPT,
        0,
        &raw const format,
        None,
      )?;
      let capture = client.GetService()?;
      client.Start()?;
      Ok(Self {
        from,
        devices,
        id,
        client,
        capture,
      })
    }
  }

  fn listen(&mut self, tell: &Sender<Heard>, stop: &AtomicBool) -> Then {
    let mut looked = Instant::now();
    while !stop.load(Ordering::Relaxed) {
      loop {
        match self.next() {
          Ok(Some(heard)) => {
            if tell.send(heard).is_err() {
              return Then::Stop;
            }
          }
          Ok(None) => break,
          Err(_) => return Then::Again,
        }
      }
      if looked.elapsed() > DEVICE {
        looked = Instant::now();
        if chosen(&self.devices, self.from).is_ok_and(|(_, id)| id != self.id) {
          return Then::Again;
        }
      }
      std::thread::sleep(LOOK);
    }
    Then::Stop
  }

  /// What waits first. None if nothing does.
  fn next(&self) -> Result<Option<Heard>> {
    // SAFETY: the buffer has as many frames of two floats as is said, and is
    // copied before it is given back.
    unsafe {
      if self.capture.GetNextPacketSize()? == 0 {
        return Ok(None);
      }
      let mut data = std::ptr::null_mut();
      let (mut frames, mut flags, mut at) = (0, 0, 0);
      self.capture.GetBuffer(
        &raw mut data,
        &raw mut frames,
        &raw mut flags,
        None,
        Some(&raw mut at),
      )?;
      let long = frames as usize * 2;
      let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
      let mut sound = vec![0.0f32; long];
      if !silent {
        std::ptr::copy_nonoverlapping(data, sound.as_mut_ptr().cast::<u8>(), long * 4);
      }
      self.capture.ReleaseBuffer(frames)?;
      let unsure = flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0;
      let at = if unsure { now() } else { (at / 10) as Us };
      Ok(Some(Heard { at, sound }))
    }
  }
}

impl Drop for Device {
  fn drop(&mut self) {
    // SAFETY: our own client.
    let _ = unsafe { self.client.Stop() };
  }
}

fn tone(pitch: f32, tell: &Sender<Heard>, stop: &AtomicBool) {
  let began = now();
  let mut told: i64 = 0;
  while !stop.load(Ordering::Relaxed) {
    let to = (now() - began) * i64::from(RATE) / 1_000_000;
    let wave = |n: i64| {
      let turns = n as f64 * f64::from(pitch) / f64::from(RATE);
      let v = (turns.fract() * std::f64::consts::TAU).sin() as f32 * 0.25;
      [v, v]
    };
    let sound = (told..to).flat_map(wave).collect();
    let at = began + told * 1_000_000 / i64::from(RATE);
    if tell.send(Heard { at, sound }).is_err() {
      return;
    }
    told = to;
    std::thread::sleep(LOOK);
  }
}
