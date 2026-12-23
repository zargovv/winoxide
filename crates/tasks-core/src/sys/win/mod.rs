//! Windows. Each worker has its own thread, so a slow source (a file on a
//! sleeping disk, the performance counters) delays only its own figures.

mod act;
mod counters;
mod held;
mod meta;
mod processes;
mod services;
mod startup;

use std::collections::HashSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use async_channel::Sender;
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
  GetCurrentProcess, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
};
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::core::{PCWSTR, w};

pub use act::{open, perform, perform_elevated, run};
pub use held::who_has;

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

fn windows_dir() -> String {
  let mut dir = [0u16; 260];
  // SAFETY: fills a buffer of the size given.
  unsafe { GetSystemWindowsDirectoryW(Some(&mut dir)) };
  text(&dir)
}

fn machine() -> Machine {
  // SAFETY: a plain query.
  let elevated = unsafe { IsUserAnAdmin() }.as_bool();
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
    windows_dir: windows_dir(),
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

/// As Windows' own does: while it is open it must stay usable when everything
/// else isn't. The priority is the whole program's, so it is given back.
pub fn urgent(on: bool) {
  let class = if on {
    HIGH_PRIORITY_CLASS
  } else {
    NORMAL_PRIORITY_CLASS
  };
  // SAFETY: a pseudo handle to this process.
  if let Err(e) = unsafe { SetPriorityClass(GetCurrentProcess(), class) } {
    eprintln!("could not change the priority: {e}");
  }
}

/// Starts the workers; they stop when the receiver is dropped.
pub fn start(updates: Sender<Update>) {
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
