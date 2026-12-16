//! The clock, the battery and the volume. The volume tells when it changes.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

use async_channel::Sender as Events;
use windows::Win32::Globalization::{
  DATE_LONGDATE, DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback};
use windows::Win32::Media::Audio::{
  IMMDeviceEnumerator, IMMNotificationClient, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::core::{PCWSTR, Result};

use told::{Devices, Level};

use crate::sys::{Event, Now, Volume};

/// The time and the battery right now.
#[must_use]
pub fn now() -> Now {
  let (mut time, mut date, mut day) = ([0u16; 80], [0u16; 80], [0u16; 80]);
  let mut power = SYSTEM_POWER_STATUS::default();
  // SAFETY: buffers with their lengths; the user's own format and zone.
  let known = unsafe {
    GetTimeFormatEx(
      PCWSTR::null(),
      TIME_NOSECONDS,
      None,
      PCWSTR::null(),
      Some(&mut time),
    );
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_SHORTDATE,
      None,
      PCWSTR::null(),
      Some(&mut date),
      PCWSTR::null(),
    );
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_LONGDATE,
      None,
      PCWSTR::null(),
      Some(&mut day),
      PCWSTR::null(),
    );
    GetSystemPowerStatus(&raw mut power).is_ok()
  };
  // 128: there is none; 255: not known.
  let has = known && power.BatteryFlag & 128 == 0 && power.BatteryLifePercent <= 100;
  Now {
    time: super::text(&time),
    date: super::text(&date),
    day: super::text(&day),
    battery: has.then_some((power.BatteryLifePercent, power.ACLineStatus == 1)),
  }
}

enum Order {
  Step(f32),
  Mute,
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
    let find = || -> Option<IAudioEndpointVolume> {
      let device = all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
      let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
      volume.RegisterControlChangeNotify(&level).ok()?;
      Some(volume)
    };
    let mut device = find();
    let mut last = None;
    loop {
      let is = device.as_ref().and_then(|d| read(d).ok());
      if last != Some(is) {
        last = Some(is);
        let _ = events.send_blocking(Event::Volume(is));
      }
      let Ok(order) = todo.recv() else { break };
      match (order, &device) {
        (Order::Step(by), Some(d)) => {
          if let Some(is) = is {
            let to = (is.level + by).clamp(0.0, 1.0);
            let _ = d.SetMasterVolumeLevelScalar(to, std::ptr::null());
            if is.muted && by > 0.0 {
              let _ = d.SetMute(false, std::ptr::null());
            }
          }
        }
        (Order::Mute, Some(d)) => {
          if let Some(is) = is {
            let _ = d.SetMute(!is.muted, std::ptr::null());
          }
        }
        (Order::Device, _) => {
          if let Some(d) = device.take() {
            let _ = d.UnregisterControlChangeNotify(&level);
          }
          device = find();
        }
        (Order::Stop, _) => break,
        (Order::Changed | Order::Step(_) | Order::Mute, _) => {}
      }
    }
    if let Some(d) = device {
      let _ = d.UnregisterControlChangeNotify(&level);
    }
    all.UnregisterEndpointNotificationCallback(&devices)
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
