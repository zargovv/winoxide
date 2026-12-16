//! Whether there is a network, and over what. Windows tells when that changes.

use async_channel::Sender as Events;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
  CancelMibChangeNotify2, GetBestInterface, GetIfEntry2, GetNetworkConnectivityHint, MIB_IF_ROW2,
  MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE, NotifyIpInterfaceChange,
  NotifyNetworkConnectivityHintChange,
};
use windows::Win32::Networking::WinSock::{
  AF_UNSPEC, NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintConstrainedInternetAccess,
  NetworkConnectivityLevelHintInternetAccess, NetworkConnectivityLevelHintLocalAccess,
  NetworkConnectivityLevelHintUnknown,
};

use crate::sys::{Event, Net};

/// Any address far away: only the way there is asked for, nothing is sent.
const FAR: u32 = 0x0808_0808;
const WIFI: u32 = 71;

fn now() -> Net {
  let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
  // SAFETY: each writes into the one record handed over.
  unsafe {
    if GetNetworkConnectivityHint(&raw mut hint).is_err() {
      return Net::default();
    }
    let level = hint.ConnectivityLevel;
    let mut index = 0;
    let mut row = MIB_IF_ROW2::default();
    let wifi = GetBestInterface(FAR, &raw mut index) == 0 && {
      row.InterfaceIndex = index;
      GetIfEntry2(&raw mut row).is_ok() && row.Type == WIFI
    };
    Net {
      wifi,
      there: level == NetworkConnectivityLevelHintInternetAccess
        || level == NetworkConnectivityLevelHintConstrainedInternetAccess
        || level == NetworkConnectivityLevelHintLocalAccess
        || level == NetworkConnectivityLevelHintUnknown,
      internet: level != NetworkConnectivityLevelHintLocalAccess,
    }
  }
}

/// Tells about the network, for as long as this is there.
pub struct Network {
  told: Vec<HANDLE>,
  /// What the callbacks are given.
  events: *mut Events<Event>,
}

impl Network {
  #[must_use]
  pub fn start(events: Events<Event>) -> Self {
    let events = Box::into_raw(Box::new(events));
    let mut told = Vec::new();
    let context = Some(events.cast_const().cast());
    // SAFETY: the sender lives until both are canceled, in `drop`. The first
    // calls back at once.
    unsafe {
      let mut handle = HANDLE::default();
      if NotifyNetworkConnectivityHintChange(Some(hinted), context, true, &raw mut handle).is_ok() {
        told.push(handle);
      }
      let mut handle = HANDLE::default();
      if NotifyIpInterfaceChange(AF_UNSPEC, Some(moved), context, false, &raw mut handle).is_ok() {
        told.push(handle);
      }
    }
    Self { told, events }
  }
}

// SAFETY: from any thread, both may be canceled, and the sender freed after
// that; nothing else is done with them.
unsafe impl Send for Network {}

impl Drop for Network {
  fn drop(&mut self) {
    // SAFETY: canceling waits for callbacks under way, so nobody has the
    // sender after that.
    unsafe {
      for handle in self.told.drain(..) {
        let _ = CancelMibChangeNotify2(handle);
      }
      drop(Box::from_raw(self.events));
    }
  }
}

unsafe extern "system" fn hinted(
  context: *const core::ffi::c_void,
  _: NL_NETWORK_CONNECTIVITY_HINT,
) {
  // SAFETY: the sender from `start`.
  let events = unsafe { &*context.cast::<Events<Event>>() };
  let _ = events.try_send(Event::Network(now()));
}

unsafe extern "system" fn moved(
  context: *const core::ffi::c_void,
  _: *const MIB_IPINTERFACE_ROW,
  _: MIB_NOTIFICATION_TYPE,
) {
  // SAFETY: the sender from `start`.
  let events = unsafe { &*context.cast::<Events<Event>>() };
  let _ = events.try_send(Event::Network(now()));
}
