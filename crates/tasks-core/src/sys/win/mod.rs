//! Windows. Each worker has its own thread, so a slow source (a file on a
//! sleeping disk, the performance counters) delays only its own figures.

mod act;
mod counters;
mod meta;
mod processes;
mod services;
mod startup;

use std::collections::HashSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use async_channel::Sender;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
  CreateMutexW, GetCurrentProcess, HIGH_PRIORITY_CLASS, SetPriorityClass,
};
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::Win32::UI::WindowsAndMessaging::{
  FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, PCWSTR, w};

pub use act::{open, perform, perform_elevated, reveal};

use crate::{Machine, Update};

const SECOND: Duration = Duration::from_secs(1);

/// Text up to its terminating zero.
fn text(units: &[u16]) -> String {
  let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
  String::from_utf16_lossy(&units[..end])
}

/// Text a system structure points to.
///
/// # Safety
/// `at` is null or points to zero-terminated text.
unsafe fn text_at(at: *const u16) -> String {
  if at.is_null() {
    return String::new();
  }
  // SAFETY: the caller's promise.
  unsafe { PCWSTR(at).to_string() }.unwrap_or_default()
}

fn machine() -> Machine {
  let mut dir = [0u16; 260];
  // SAFETY: plain calls filling buffers of the sizes given.
  let elevated = unsafe {
    GetSystemWindowsDirectoryW(Some(&mut dir));
    IsUserAnAdmin().as_bool()
  };
  let mut name = [0u16; 128];
  let mut size = size_of_val(&name) as u32;
  // SAFETY: `size` is the buffer's size in bytes.
  let found = unsafe {
    RegGetValueW(
      HKEY_LOCAL_MACHINE,
      w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
      w!("ProcessorNameString"),
      RRF_RT_REG_SZ,
      None,
      Some(name.as_mut_ptr().cast()),
      Some(&raw mut size),
    )
  };
  Machine {
    cpu_name: if found.is_ok() {
      text(&name).trim().to_string()
    } else {
      "Processor".into()
    },
    windows_dir: text(&dir),
    elevated,
  }
}

/// Runs `sample` about every `period` until the receiver is gone. A round
/// that took too long doesn't make the next ones hurry.
fn every(period: Duration, mut sample: impl FnMut() -> bool) {
  loop {
    let began = Instant::now();
    if !sample() {
      return;
    }
    std::thread::sleep(period.saturating_sub(began.elapsed()).max(period / 4));
  }
}

/// Starts the workers; they stop when the receiver is dropped.
pub fn start(updates: Sender<Update>) {
  // As Windows' own does: it must stay usable when everything else isn't.
  // SAFETY: a pseudo handle to this process.
  let raised = unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
  if let Err(e) = raised {
    eprintln!("could not raise the priority: {e}");
  }
  let (files, wanted) = mpsc::channel::<String>();
  let also_files = files.clone();
  let tx = updates.clone();
  std::thread::spawn(move || {
    if tx.send_blocking(Update::Machine(machine())).is_err() {
      return;
    }
    let mut sampler = processes::Sampler::new(files);
    every(SECOND, || {
      tx.send_blocking(Update::Snapshot(Box::new(sampler.sample())))
        .is_ok()
    });
  });
  let tx = updates.clone();
  std::thread::spawn(move || {
    for path in wanted {
      let meta = meta::read(&path);
      if tx.send_blocking(Update::Meta(path, meta)).is_err() {
        return;
      }
    }
  });
  let tx = updates.clone();
  std::thread::spawn(move || {
    let mut counters = counters::Counter::new();
    every(SECOND, || {
      tx.send_blocking(Update::Counters(Box::new(counters.sample())))
        .is_ok()
    });
  });
  std::thread::spawn(move || {
    let mut asked = HashSet::new();
    every(2 * SECOND, || {
      let startup = startup::list();
      for path in startup.iter().filter_map(|i| i.path.as_ref()) {
        if asked.insert(path.clone()) {
          // The worker only stops with the app.
          let _ = also_files.send(path.clone());
        }
      }
      updates
        .send_blocking(Update::Services(services::list()))
        .and_then(|()| updates.send_blocking(Update::Startup(startup)))
        .is_ok()
    });
  });
}

/// Whether this is the only run. If not, the other one's window (by `title`)
/// is brought forward.
#[must_use]
pub fn claim_single_run(title: &str) -> bool {
  // SAFETY: the handle is deliberately kept for the life of the process; the
  // rest are plain window calls.
  unsafe {
    let claimed = CreateMutexW(None, false, w!(r"Local\winoxide-tasks"));
    if claimed.is_err() || GetLastError() != ERROR_ALREADY_EXISTS {
      return true;
    }
    let Ok(window) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) else {
      return true;
    };
    if IsIconic(window).as_bool() {
      let _ = ShowWindow(window, SW_RESTORE);
    }
    let _ = SetForegroundWindow(window);
    false
  }
}
