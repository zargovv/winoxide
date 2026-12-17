//! What is paired over Bluetooth, and connecting what plays sound. Windows
//! has an official way for that kind only (`KSPROPSETID_BtAudio`): the others
//! connect by themselves as they are switched on.

use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Foundation::IReference;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Media::Audio::{
  DEVICE_STATE, IDeviceTopology, IMMDeviceEnumerator, MMDeviceEnumerator, eAll,
};
use windows::Win32::Media::KernelStreaming::{
  IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT,
  KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET, KSPROPSETID_BtAudio,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
  CoUninitialize, STGM_READ,
};
use windows::core::{GUID, HSTRING, Interface as _, Result};
use windows_collections::IIterable;

use crate::sys::Paired;

const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const CONNECTED: &str = "System.Devices.Aep.IsConnected";

/// All of it: what is connected first, then what can be.
pub fn paired() -> Vec<Paired> {
  let sounds = sounds().unwrap_or_default();
  let kinds = [
    BluetoothDevice::GetDeviceSelectorFromPairingState(true),
    BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
  ];
  let mut all: Vec<Paired> = Vec::new();
  for one in kinds
    .into_iter()
    .flatten()
    .flat_map(|s| found(&s).unwrap_or_default())
  {
    let can = sounds.iter().any(|(id, _)| *id == one.id);
    // Some are there in both ways.
    if let Some(same) = all
      .iter_mut()
      .find(|p| p.id == one.id || p.name == one.name)
    {
      same.connected |= one.connected;
      same.can |= can;
    } else {
      all.push(Paired { can, ..one });
    }
  }
  all.sort_by_cached_key(|p| (!p.connected, !p.can, p.name.to_lowercase()));
  all
}

fn found(selector: &HSTRING) -> Result<Vec<Paired>> {
  let wanted = [CONTAINER, CONNECTED].map(HSTRING::from);
  let wanted: IIterable<HSTRING> = wanted.to_vec().into();
  let there =
    DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(selector, &wanted)?.get()?;
  let each = there.into_iter().filter_map(|d| {
    let name = d.Name().ok()?.to_string();
    let known = d.Properties().ok()?;
    let id: IReference<GUID> = known.Lookup(&CONTAINER.into()).ok()?.cast().ok()?;
    let connected = known.Lookup(&CONNECTED.into()).ok();
    let connected = connected.and_then(|c| c.cast::<IReference<bool>>().ok()?.Value().ok());
    (!name.is_empty()).then_some(Paired {
      id: id.Value().ok()?.to_u128(),
      name,
      connected: connected.unwrap_or(false),
      can: false,
    })
  });
  Ok(each.collect())
}

/// The drivers of Bluetooth devices that play or record, by their device.
fn sounds() -> Result<Vec<(u128, IKsControl)>> {
  let mut all = Vec::new();
  // SAFETY: plain COM calls on a thread with COM; the text is freed.
  unsafe {
    let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    // Those that aren't connected, too: 15 is all states.
    let ends = devices.EnumAudioEndpoints(eAll, DEVICE_STATE(15))?;
    for i in 0..ends.GetCount()? {
      let driver = || -> Result<Option<(u128, IKsControl)>> {
        let end = ends.Item(i)?;
        let plug = end.Activate::<IDeviceTopology>(CLSCTX_ALL, None)?;
        let name = plug.GetConnector(0)?.GetDeviceIdConnectedTo()?;
        let id = name.to_hstring();
        CoTaskMemFree(Some(name.as_ptr().cast()));
        // All that is on this bus is called so.
        if !id.to_string_lossy().to_lowercase().contains(r"\\?\bth") {
          return Ok(None);
        }
        let key = PKEY_Device_ContainerId;
        let container = end.OpenPropertyStore(STGM_READ)?;
        let container = container.GetValue(&raw const key)?;
        let container = PropVariantToGUID(&raw const container)?;
        let control = devices.GetDevice(&id)?.Activate(CLSCTX_ALL, None)?;
        Ok(Some((container.to_u128(), control)))
      };
      if let Ok(Some(one)) = driver() {
        all.push(one);
      }
    }
  }
  Ok(all)
}

/// Asks the drivers of a device to connect it, or to let go of it. That may
/// take seconds, and whether it worked is seen by the next look.
pub fn connect(id: u128, on: bool) {
  let asked = move || {
    // SAFETY: COM for this thread, for as long as it lives.
    unsafe {
      let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let what = if on {
      KSPROPERTY_ONESHOT_RECONNECT
    } else {
      KSPROPERTY_ONESHOT_DISCONNECT
    };
    let what = KSIDENTIFIER {
      Anonymous: KSIDENTIFIER_0 {
        Anonymous: KSIDENTIFIER_0_0 {
          Set: KSPROPSETID_BtAudio,
          Id: what.0 as u32,
          Flags: KSPROPERTY_TYPE_GET,
        },
      },
    };
    for (_, driver) in sounds()
      .unwrap_or_default()
      .iter()
      .filter(|(i, _)| *i == id)
    {
      let mut got = 0;
      // SAFETY: the request lives through the call and has no answer.
      let done = unsafe {
        let size = size_of_val(&what) as u32;
        driver.KsProperty(&raw const what, size, std::ptr::null_mut(), 0, &raw mut got)
      };
      if let Err(e) = done {
        eprintln!("taskbar: a Bluetooth device was not asked: {e}");
      }
    }
    // SAFETY: as above.
    unsafe { CoUninitialize() };
  };
  let thread = std::thread::Builder::new().name("taskbar-connect".into());
  if let Err(e) = thread.spawn(asked) {
    eprintln!("taskbar: no thread to connect with: {e}");
  }
}
