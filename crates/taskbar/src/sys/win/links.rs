//! What the PC is connected with, and how it spends its power: looked at on a
//! thread that is there only while somebody looks.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use async_channel::Sender as Events;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio as Device, RadioAccessStatus, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{
  GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::core::{GUID, HSTRING, PCSTR, Result, s, w};

use crate::sys::{Event, Links, Mode, Radio};

const LOOK: Duration = Duration::from_secs(2);

enum Order {
  Radio(Radio, bool),
  Mode(Mode),
}

/// Tells of it for as long as this is there.
pub struct Linked(Sender<Order>);

impl Linked {
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (orders, todo) = channel();
    // Nobody waits for its end: Windows may take its time to answer.
    std::thread::Builder::new()
      .name("taskbar-links".into())
      .spawn(move || {
        // SAFETY: COM for this thread, for as long as it lives.
        unsafe {
          let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        serve(&todo, &events);
        // SAFETY: as above.
        unsafe { CoUninitialize() };
      })?;
    Ok(Self(orders))
  }

  pub fn turn(&self, radio: Radio, on: bool) {
    let _ = self.0.send(Order::Radio(radio, on));
  }

  pub fn run_at(&self, mode: Mode) {
    let _ = self.0.send(Order::Mode(mode));
  }
}

fn serve(todo: &Receiver<Order>, events: &Events<Event>) {
  // What is known at once goes first: devices take longer.
  let mut now = Links {
    network: network(),
    mode: mode(),
    ..Links::default()
  };
  let tell = |now: &Links| events.try_send(Event::Links(now.clone())).is_ok();
  if !tell(&now) {
    return;
  }
  loop {
    now = look();
    if !tell(&now) {
      return;
    }
    match todo.recv_timeout(LOOK) {
      Ok(Order::Radio(radio, on)) => {
        if turn(radio, on).is_err() {
          super::open_page(match radio {
            Radio::Wifi => "ms-settings:network-wifi",
            Radio::Bluetooth => "ms-settings:bluetooth",
          });
        }
      }
      Ok(Order::Mode(mode)) => run_at(mode),
      Err(RecvTimeoutError::Timeout) => {}
      Err(RecvTimeoutError::Disconnected) => return,
    }
  }
}

fn look() -> Links {
  let radios = radios().unwrap_or_default();
  let is = |kind| {
    let mut all = radios.iter().filter(|(k, _)| *k == kind);
    let first = all.next()?;
    Some(first.1 || all.any(|(_, on)| *on))
  };
  let bluetooth = is(RadioKind::Bluetooth);
  Links {
    network: network(),
    wifi: is(RadioKind::WiFi),
    bluetooth,
    devices: if bluetooth == Some(true) {
      devices()
    } else {
      Vec::new()
    },
    mode: mode(),
  }
}

/// The network's name, as Windows calls it: that of the Wi-Fi, too.
fn network() -> Option<String> {
  let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
  let name = profile.ProfileName().ok()?.to_string();
  Some(name).filter(|n| !n.is_empty())
}

fn all_radios() -> Result<Vec<Device>> {
  Ok(Device::GetRadiosAsync()?.get()?.into_iter().collect())
}

fn radios() -> Result<Vec<(RadioKind, bool)>> {
  let each = all_radios()?.into_iter().filter_map(|r| {
    let state = r.State().ok()?;
    // Switched off with a key, or without a driver: not ours to say.
    let known = state == RadioState::On || state == RadioState::Off;
    known.then_some((r.Kind().ok()?, state == RadioState::On))
  });
  Ok(each.collect())
}

/// Windows may have the user decide whether programs can do that.
fn turn(radio: Radio, on: bool) -> Result<()> {
  let refused = || windows::core::Error::from(windows::Win32::Foundation::E_ACCESSDENIED);
  if Device::RequestAccessAsync()?.get()? != RadioAccessStatus::Allowed {
    return Err(refused());
  }
  let kind = match radio {
    Radio::Wifi => RadioKind::WiFi,
    Radio::Bluetooth => RadioKind::Bluetooth,
  };
  let state = if on { RadioState::On } else { RadioState::Off };
  for r in all_radios()? {
    if r.Kind()? == kind && r.SetStateAsync(state)?.get()? != RadioAccessStatus::Allowed {
      return Err(refused());
    }
  }
  Ok(())
}

/// What is connected over Bluetooth, of both its kinds.
fn devices() -> Vec<String> {
  let on = BluetoothConnectionStatus::Connected;
  let kinds = [
    BluetoothDevice::GetDeviceSelectorFromConnectionStatus(on),
    BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(on),
  ];
  let named = |selector: &HSTRING| -> Result<Vec<String>> {
    let found = DeviceInformation::FindAllAsyncAqsFilter(selector)?.get()?;
    let names = found
      .into_iter()
      .filter_map(|d| Some(d.Name().ok()?.to_string()));
    Ok(names.filter(|n| !n.is_empty()).collect())
  };
  let mut all = Vec::new();
  for name in kinds
    .into_iter()
    .flatten()
    .flat_map(|s| named(&s).unwrap_or_default())
  {
    if !all.contains(&name) {
      all.push(name);
    }
  }
  all
}

const EFFICIENT: GUID = GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a);
const BALANCED: GUID = GUID::zeroed();
const PERFORMANCE: GUID = GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238);

/// A function of `powrprof.dll`: an older Windows has none of these, and
/// linked to them we would not start there.
fn power(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
  // SAFETY: Windows' own file, from its own folder. It stays loaded.
  unsafe {
    let file = LoadLibraryExW(w!("powrprof.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
    GetProcAddress(file, name)
  }
}

fn is_plugged() -> bool {
  let mut now = SYSTEM_POWER_STATUS::default();
  // SAFETY: writes the record. 0: it runs on the battery.
  unsafe { GetSystemPowerStatus(&raw mut now) }.is_err() || now.ACLineStatus != 0
}

/// None where Windows has no such choice.
fn mode() -> Option<Mode> {
  let get = power(if is_plugged() {
    s!("PowerGetUserConfiguredACPowerMode")
  } else {
    s!("PowerGetUserConfiguredDCPowerMode")
  })?;
  let mut now = GUID::zeroed();
  // SAFETY: both are `DWORD (GUID *)`, as documented, and write the one.
  let failed = unsafe {
    let get: unsafe extern "system" fn(*mut GUID) -> u32 = std::mem::transmute(get);
    get(&raw mut now)
  };
  match now {
    _ if failed != 0 => None,
    EFFICIENT => Some(Mode::Efficient),
    BALANCED => Some(Mode::Balanced),
    PERFORMANCE => Some(Mode::Performance),
    _ => None,
  }
}

/// For how the PC is powered now: Windows keeps one for each.
fn run_at(mode: Mode) {
  let set = power(if is_plugged() {
    s!("PowerSetUserConfiguredACPowerMode")
  } else {
    s!("PowerSetUserConfiguredDCPowerMode")
  });
  let to = match mode {
    Mode::Efficient => EFFICIENT,
    Mode::Balanced => BALANCED,
    Mode::Performance => PERFORMANCE,
  };
  if let Some(set) = set {
    // SAFETY: both are `DWORD (const GUID *)`, as documented. Refused, the
    // next look shows what it is.
    unsafe {
      let set: unsafe extern "system" fn(*const GUID) -> u32 = std::mem::transmute(set);
      set(&raw const to);
    }
  }
}
