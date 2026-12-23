//! Windows services: the list, and starting and stopping one.

use std::time::{Duration, Instant};

use windows::Win32::System::Services::{
  CloseServiceHandle, ControlService, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW,
  OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_ENUM_PROCESS_INFO, SC_HANDLE,
  SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE, SC_STATUS_PROCESS_INFO,
  SERVICE_CONTROL_CONTINUE, SERVICE_CONTROL_STOP, SERVICE_PAUSE_CONTINUE, SERVICE_PAUSED,
  SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATE_ALL, SERVICE_STATUS,
  SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED,
  SERVICE_WIN32, StartServiceW,
};
use windows::core::{HSTRING, PCWSTR, Result};

use super::text_at;
use crate::action::{Failure, Reason, Verb};
use crate::{Service, ServiceState};

/// A service handle that closes itself.
struct Handle(SC_HANDLE);

impl Drop for Handle {
  fn drop(&mut self) {
    // SAFETY: opened by us and closed once.
    let _ = unsafe { CloseServiceHandle(self.0) };
  }
}

pub fn list() -> Vec<Service> {
  match try_list() {
    Ok(list) => list,
    Err(e) => {
      eprintln!("could not list services: {e}");
      Vec::new()
    }
  }
}

fn try_list() -> Result<Vec<Service>> {
  // SAFETY: the buffer goes with its length; the records and the text they
  // point to are read while it lives.
  unsafe {
    let manager = Handle(OpenSCManagerW(
      None,
      None,
      SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
    )?);
    let mut out = Vec::new();
    let mut resume = 0u32;
    // `u64`s keep the records aligned; 256 KB is the most one call takes.
    let mut buf = vec![0u64; 32 * 1024];
    loop {
      let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
      let (mut needed, mut count) = (0u32, 0u32);
      let listed = EnumServicesStatusExW(
        manager.0,
        SC_ENUM_PROCESS_INFO,
        SERVICE_WIN32,
        SERVICE_STATE_ALL,
        Some(bytes),
        &raw mut needed,
        &raw mut count,
        Some(&raw mut resume),
        PCWSTR::null(),
      );
      let records = std::slice::from_raw_parts(
        buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
        count as usize,
      );
      out.extend(records.iter().map(|r| Service {
        name: text_at(r.lpServiceName.0),
        title: text_at(r.lpDisplayName.0),
        state: match r.ServiceStatusProcess.dwCurrentState {
          SERVICE_RUNNING => ServiceState::Running,
          SERVICE_STOPPED => ServiceState::Stopped,
          SERVICE_PAUSED => ServiceState::Paused,
          _ => ServiceState::Between,
        },
        pid: r.ServiceStatusProcess.dwProcessId,
      }));
      // An error with something listed means there is more to ask for.
      match listed {
        Ok(()) => break,
        Err(e) if count == 0 => return Err(e),
        Err(_) => {}
      }
    }
    out.sort_by_key(|s| s.title.to_lowercase());
    Ok(out)
  }
}

pub fn control(name: &str, verb: Verb) -> std::result::Result<(), Failure> {
  let run = || -> Result<bool> {
    // SAFETY: handles live as long as they are used.
    unsafe {
      let manager = Handle(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
      let access = SERVICE_QUERY_STATUS
        | if verb == Verb::Stop { 0 } else { SERVICE_START }
        | if verb == Verb::Start { 0 } else { SERVICE_STOP };
      let service = Handle(OpenServiceW(manager.0, &HSTRING::from(name), access)?);
      if verb == Verb::Start && state(&service)? == SERVICE_PAUSED {
        let access = SERVICE_QUERY_STATUS | SERVICE_PAUSE_CONTINUE;
        let service = Handle(OpenServiceW(manager.0, &HSTRING::from(name), access)?);
        let mut status = SERVICE_STATUS::default();
        ControlService(service.0, SERVICE_CONTROL_CONTINUE, &raw mut status)?;
        return wait(&service, SERVICE_RUNNING);
      }
      if verb != Verb::Start && state(&service)? != SERVICE_STOPPED {
        let mut status = SERVICE_STATUS::default();
        ControlService(service.0, SERVICE_CONTROL_STOP, &raw mut status)?;
        if !wait(&service, SERVICE_STOPPED)? {
          return Ok(false);
        }
      }
      if verb != Verb::Stop {
        StartServiceW(service.0, None)?;
        return wait(&service, SERVICE_RUNNING);
      }
      Ok(true)
    }
  };
  match run() {
    Ok(true) => Ok(()),
    Ok(false) => Err(Reason::NoAnswer.into()),
    Err(e) => Err(e.into()),
  }
}

fn state(service: &Handle) -> Result<SERVICE_STATUS_CURRENT_STATE> {
  let mut status = SERVICE_STATUS_PROCESS::default();
  let mut needed = 0u32;
  // SAFETY: the structure's own bytes.
  unsafe {
    let bytes = std::slice::from_raw_parts_mut(
      (&raw mut status).cast::<u8>(),
      size_of::<SERVICE_STATUS_PROCESS>(),
    );
    QueryServiceStatusEx(
      service.0,
      SC_STATUS_PROCESS_INFO,
      Some(bytes),
      &raw mut needed,
    )?;
  }
  Ok(status.dwCurrentState)
}

/// Whether the service reached `wanted` within 20 seconds.
fn wait(service: &Handle, wanted: SERVICE_STATUS_CURRENT_STATE) -> Result<bool> {
  let until = Instant::now() + Duration::from_secs(20);
  loop {
    if state(service)? == wanted {
      return Ok(true);
    }
    if Instant::now() > until {
      return Ok(false);
    }
    std::thread::sleep(Duration::from_millis(150));
  }
}
