//! The volume, of all that plays and of each program. Windows tells when the
//! first changes. The programs are only looked at while somebody does.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::Sender as Events;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback};
use windows::Win32::Media::Audio::{
  AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
  IMMDeviceEnumerator, IMMNotificationClient, ISimpleAudioVolume, MMDeviceEnumerator, eConsole,
  eRender,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
  CoUninitialize, STGM_READ,
};
use windows::core::{Interface as _, Result};

use told::{Devices, Level};

use crate::sys::{Event, Mixer, SYSTEM, Voice, Volume};

/// How often the programs are looked at while the panel is open.
const LOOK: Duration = Duration::from_millis(400);

enum Order {
  Step(f32),
  Mute,
  Set(f32),
  /// Of one program.
  Voice(String, f32),
  Hush(String, bool),
  /// Somebody looks at the programs, or no longer does.
  Watch(bool),
  /// Another device plays the sound now.
  Device,
  Changed,
  Stop,
}

/// The volume of what plays the sound, for as long as this is there.
pub struct Sound {
  orders: Sender<Order>,
  thread: Option<JoinHandle<()>>,
}

impl Sound {
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (orders, todo) = channel();
    let tell = orders.clone();
    let thread = std::thread::Builder::new()
      .name("taskbar-sound".into())
      .spawn(move || {
        // SAFETY: COM for this thread, for as long as it lives.
        unsafe {
          let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
          if let Err(e) = serve(&todo, &tell, &events) {
            eprintln!("taskbar: no volume: {e}");
          }
          CoUninitialize();
        }
      })?;
    Ok(Self {
      orders,
      thread: Some(thread),
    })
  }

  pub fn step(&self, by: f32) {
    let _ = self.orders.send(Order::Step(by));
  }

  pub fn mute(&self) {
    let _ = self.orders.send(Order::Mute);
  }

  pub fn set(&self, to: f32) {
    let _ = self.orders.send(Order::Set(to));
  }

  pub fn set_voice(&self, id: &str, to: f32) {
    let _ = self.orders.send(Order::Voice(id.into(), to));
  }

  pub fn hush(&self, id: &str, on: bool) {
    let _ = self.orders.send(Order::Hush(id.into(), on));
  }

  /// Whether to tell of the programs that play sound.
  pub fn watch(&self, on: bool) {
    let _ = self.orders.send(Order::Watch(on));
  }
}

impl Drop for Sound {
  fn drop(&mut self) {
    let _ = self.orders.send(Order::Stop);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

/// Windows calls these from threads of its own.
#[expect(
  clippy::inline_always,
  clippy::ref_as_ptr,
  reason = "in what `implement` writes"
)]
mod told {
  use std::sync::mpsc::Sender;

  use windows::Win32::Foundation::PROPERTYKEY;
  use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
  };
  use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMNotificationClient,
    IMMNotificationClient_Impl, eConsole, eRender,
  };
  use windows::core::{PCWSTR, Result, implement};

  use super::Order;

  #[implement(IAudioEndpointVolumeCallback)]
  pub(super) struct Level(pub(super) Sender<Order>);

  impl IAudioEndpointVolumeCallback_Impl for Level_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
      let _ = self.0.send(Order::Changed);
      Ok(())
    }
  }

  #[implement(IMMNotificationClient)]
  pub(super) struct Devices(pub(super) Sender<Order>);

  impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
      Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
      Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
      Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
      if flow == eRender && role == eConsole {
        let _ = self.0.send(Order::Device);
      }
      Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
      Ok(())
    }
  }
}

/// What plays the sound.
struct Output {
  device: IMMDevice,
  volume: IAudioEndpointVolume,
}

/// A program, and all it plays sound with.
type Line = (Voice, Vec<ISimpleAudioVolume>);

/// # Safety
/// On a thread with COM.
unsafe fn serve(
  todo: &Receiver<Order>,
  tell: &Sender<Order>,
  events: &Events<Event>,
) -> Result<()> {
  // SAFETY: plain COM calls; what is registered is taken back below.
  unsafe {
    let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let devices: IMMNotificationClient = Devices(tell.clone()).into();
    all.RegisterEndpointNotificationCallback(&devices)?;
    let level: IAudioEndpointVolumeCallback = Level(tell.clone()).into();
    let find = || -> Option<Output> {
      let device = all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
      let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
      volume.RegisterControlChangeNotify(&level).ok()?;
      Some(Output { device, volume })
    };
    let mut output = find();
    let mut last = None;
    let mut lines: Vec<Line> = Vec::new();
    let mut mixer = Mixer::default();
    // When the programs are looked at next, if somebody wants to know.
    let mut next: Option<Instant> = None;
    loop {
      let is = output.as_ref().and_then(|o| read(&o.volume).ok());
      if last != Some(is) {
        last = Some(is);
        let _ = events.send_blocking(Event::Volume(is));
      }
      if next.is_some_and(|at| at <= Instant::now()) {
        lines = output.as_ref().map(|o| voices(o)).unwrap_or_default();
        let now = Mixer {
          device: output.as_ref().and_then(|o| name(o).ok()),
          voices: lines.iter().map(|(v, _)| v.clone()).collect(),
        };
        if now != mixer {
          mixer = now.clone();
          let _ = events.send_blocking(Event::Mixer(now));
        }
        next = Some(Instant::now() + LOOK);
      }
      let order = match next {
        Some(at) => match todo.recv_timeout(at.saturating_duration_since(Instant::now())) {
          Err(RecvTimeoutError::Timeout) => continue,
          order => order.ok(),
        },
        None => todo.recv().ok(),
      };
      match (order, &output) {
        (None | Some(Order::Stop), _) => break,
        (Some(Order::Watch(on)), _) => next = on.then(Instant::now),
        (Some(Order::Device), _) => {
          if let Some(o) = output.take() {
            let _ = o.volume.UnregisterControlChangeNotify(&level);
          }
          output = find();
          next = next.map(|_| Instant::now());
        }
        (Some(Order::Voice(id, to)), _) => {
          for line in of(&lines, &id) {
            let _ = line.SetMasterVolume(to.clamp(0.0, 1.0), std::ptr::null());
            let _ = line.SetMute(false, std::ptr::null());
          }
        }
        (Some(Order::Hush(id, on)), _) => {
          for line in of(&lines, &id) {
            let _ = line.SetMute(on, std::ptr::null());
          }
          next = next.map(|_| Instant::now());
        }
        (Some(order), Some(o)) => {
          if let Some(is) = is {
            turn(&o.volume, is, &order);
          }
        }
        (Some(_), None) => {}
      }
    }
    if let Some(o) = output {
      let _ = o.volume.UnregisterControlChangeNotify(&level);
    }
    all.UnregisterEndpointNotificationCallback(&devices)
  }
}

fn of<'a>(lines: &'a [Line], id: &str) -> impl Iterator<Item = &'a ISimpleAudioVolume> {
  let line = lines.iter().find(|(v, _)| v.id == id);
  line.into_iter().flat_map(|(_, all)| all)
}

/// Changes the volume of all.
///
/// # Safety
/// On a thread with COM.
unsafe fn turn(volume: &IAudioEndpointVolume, is: Volume, order: &Order) {
  let (to, muted) = match order {
    Order::Step(by) => (is.level + by, is.muted && *by <= 0.0),
    Order::Set(to) => (*to, is.muted && *to <= 0.0),
    Order::Mute => (is.level, !is.muted),
    _ => return,
  };
  // SAFETY: plain COM calls.
  unsafe {
    if (to - is.level).abs() > f32::EPSILON {
      let _ = volume.SetMasterVolumeLevelScalar(to.clamp(0.0, 1.0), std::ptr::null());
    }
    if muted != is.muted {
      let _ = volume.SetMute(muted, std::ptr::null());
    }
  }
}

/// How the user knows the device: "Speakers (Realtek Audio)".
///
/// # Safety
/// On a thread with COM.
unsafe fn name(output: &Output) -> Result<String> {
  // SAFETY: plain COM calls; the text is freed once it is copied.
  unsafe {
    let store = output.device.OpenPropertyStore(STGM_READ)?;
    let value = store.GetValue(&PKEY_Device_FriendlyName)?;
    let text = PropVariantToStringAlloc(&raw const value)?;
    let name = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0.cast()));
    Ok(name)
  }
}

/// The programs that play sound, or could at once: those Windows' own mixer
/// shows.
///
/// # Safety
/// On a thread with COM.
unsafe fn voices(output: &Output) -> Vec<Line> {
  let mut lines: Vec<Line> = Vec::new();
  // SAFETY: plain COM calls.
  unsafe {
    let all = output
      .device
      .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None);
    let Ok(all) = all.and_then(|all| all.GetSessionEnumerator()) else {
      return lines;
    };
    for i in 0..all.GetCount().unwrap_or(0) {
      if let Ok((voice, volume)) = session(&all.GetSession(i).and_then(|s| s.cast())) {
        // A program may play with several at once. It is one to the user.
        match lines.iter_mut().find(|(v, _)| v.id == voice.id) {
          Some((_, all)) => all.push(volume),
          None => lines.push((voice, vec![volume])),
        }
      }
    }
  }
  lines
}

/// # Safety
/// On a thread with COM.
unsafe fn session(of: &Result<IAudioSessionControl2>) -> Result<(Voice, ISimpleAudioVolume)> {
  // SAFETY: plain COM calls.
  unsafe {
    let of = of.as_ref().map_err(Clone::clone)?;
    if of.GetState()? == AudioSessionStateExpired {
      return Err(windows::Win32::Foundation::E_ABORT.into());
    }
    let volume: ISimpleAudioVolume = of.cast()?;
    let id = if of.IsSystemSoundsSession().0 == 0 {
      SYSTEM.to_string()
    } else {
      let process = of.GetProcessId()?;
      let program = super::watch::program(process);
      if program.is_empty() {
        format!("process {process}")
      } else {
        program
      }
    };
    let voice = Voice {
      id,
      volume: Volume {
        level: volume.GetMasterVolume()?,
        muted: volume.GetMute()?.as_bool(),
      },
    };
    Ok((voice, volume))
  }
}

/// # Safety
/// On a thread with COM.
unsafe fn read(d: &IAudioEndpointVolume) -> Result<Volume> {
  // SAFETY: plain COM calls.
  unsafe {
    Ok(Volume {
      level: d.GetMasterVolumeLevelScalar()?,
      muted: d.GetMute()?.as_bool(),
    })
  }
}
