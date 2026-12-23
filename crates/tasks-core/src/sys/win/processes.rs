//! The one-second snapshot: processes, processors, memory and windows.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::time::Instant;

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::{
  HWND, LPARAM, NTSTATUS, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetActiveProcessorGroupCount;
use windows::Win32::UI::WindowsAndMessaging::{
  EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetShellWindow, GetWindow,
  GetWindowLongW, GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow,
  IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PWSTR, w};

use super::text;
use crate::rates::{CoreRates, Rates};
use crate::{Memory, ProcId, Snapshot, WindowInfo, parse};

const PROCESSES: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(5);
const PROCESSORS: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(8);
/// A process's path by its id, without opening it: protected ones answer too.
const PROCESS_PATH: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);

#[link(name = "ntdll")]
unsafe extern "system" {
  /// Like the one without "Ex", with something more to go by.
  fn NtQuerySystemInformationEx(
    class: SYSTEM_INFORMATION_CLASS,
    by: *const c_void,
    by_len: u32,
    out: *mut c_void,
    len: u32,
    used: *mut u32,
  ) -> NTSTATUS;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorTimes {
  idle: i64,
  /// Includes the idle time.
  kernel: i64,
  user: i64,
  dpc: i64,
  interrupt: i64,
  interrupts: u32,
}

#[repr(C)]
struct PathQuery {
  pid: usize,
  path: UNICODE_STRING,
}

pub struct Sampler {
  /// `u64`s, so that the records in it are aligned.
  buf: Vec<u64>,
  rates: Rates,
  cores: CoreRates,
  /// Found or not, each process's path is asked for once.
  paths: HashMap<ProcId, Option<String>>,
  /// Device names and the drive letters they go by.
  drives: Vec<(String, String)>,
  asked: HashSet<String>,
  files: Sender<String>,
}

impl Sampler {
  /// Paths seen for the first time are sent to `files`.
  pub fn new(files: Sender<String>) -> Self {
    Self {
      buf: vec![0; 1 << 17],
      rates: Rates::default(),
      cores: CoreRates::default(),
      paths: HashMap::new(),
      drives: drives(),
      asked: HashSet::new(),
      files,
    }
  }

  pub fn sample(&mut self) -> Snapshot {
    let cores = self.cores.advance(processor_times());
    let raw = self.processes();
    let procs = self.rates.advance(raw, cores.len().max(1), Instant::now());
    let alive: HashSet<ProcId> = procs.iter().map(|p| p.raw.id).collect();
    self.paths.retain(|id, _| alive.contains(id));
    for id in alive {
      if !self.paths.contains_key(&id) {
        let path = self.path(id.pid);
        if let Some(p) = &path
          && self.asked.insert(p.clone())
        {
          // The worker only stops with the app.
          let _ = self.files.send(p.clone());
        }
        self.paths.insert(id, path);
      }
    }
    Snapshot {
      paths: self
        .paths
        .iter()
        .filter_map(|(id, p)| Some((*id, p.clone()?)))
        .collect(),
      procs,
      windows: windows(),
      shell: shell(),
      cpu: cores.iter().sum::<f32>() / cores.len().max(1) as f32,
      cores,
      memory: memory(),
      // SAFETY: no arguments.
      uptime_secs: unsafe { GetTickCount64() } / 1000,
    }
  }

  fn processes(&mut self) -> Vec<crate::RawProc> {
    // Processes may start between the call that says how much room is
    // needed and the next, hence more than one retry.
    for _ in 0..6 {
      let size = self.buf.len() * 8;
      let mut needed = 0u32;
      // SAFETY: the buffer is `size` bytes long.
      let status = unsafe {
        NtQuerySystemInformation(
          PROCESSES,
          self.buf.as_mut_ptr().cast(),
          size as u32,
          &raw mut needed,
        )
      };
      if status.is_ok() {
        let base = self.buf.as_ptr();
        let filled = (needed as usize).min(size);
        // SAFETY: `filled` initialized bytes of the buffer, only read.
        let bytes = unsafe { std::slice::from_raw_parts(base.cast::<u8>(), filled) };
        return parse::processes(bytes, base as u64);
      }
      if status != STATUS_INFO_LENGTH_MISMATCH {
        eprintln!("could not list processes: {status:?}");
        break;
      }
      self
        .buf
        .resize((needed as usize + 65536).max(size * 2) / 8, 0);
    }
    Vec::new()
  }

  fn path(&self, pid: u32) -> Option<String> {
    let mut units = vec![0u16; 1024];
    let mut query = PathQuery {
      pid: pid as usize,
      path: UNICODE_STRING {
        Length: 0,
        MaximumLength: (units.len() * 2) as u16,
        Buffer: PWSTR(units.as_mut_ptr()),
      },
    };
    // SAFETY: `query` and the text buffer it points to outlive the call.
    let status = unsafe {
      NtQuerySystemInformation(
        PROCESS_PATH,
        (&raw mut query).cast::<c_void>(),
        size_of::<PathQuery>() as u32,
        std::ptr::null_mut(),
      )
    };
    if status.is_err() || query.path.Length == 0 {
      return None;
    }
    units.truncate(usize::from(query.path.Length) / 2);
    let device_path = String::from_utf16_lossy(&units);
    Some(with_letter(&device_path, &self.drives).unwrap_or(device_path))
  }
}

/// `\Device\HarddiskVolume3\x` as `C:\x`.
fn with_letter(path: &str, drives: &[(String, String)]) -> Option<String> {
  drives.iter().find_map(|(device, letter)| {
    let rest = path.strip_prefix(device.as_str())?;
    rest.starts_with('\\').then(|| format!("{letter}{rest}"))
  })
}

fn drives() -> Vec<(String, String)> {
  // SAFETY: no arguments.
  let mask = unsafe { GetLogicalDrives() };
  (0..26u8)
    .filter(|i| mask & (1 << i) != 0)
    .filter_map(|i| {
      let letter = format!("{}:", char::from(b'A' + i));
      let mut target = [0u16; 512];
      // SAFETY: the buffer's length goes with it.
      let n = unsafe { QueryDosDeviceW(&HSTRING::from(&letter), Some(&mut target)) };
      (n > 0).then(|| (text(&target), letter))
    })
    .collect()
}

/// Windows has processors in groups of up to 64, and tells of one at a time.
fn processor_times() -> Vec<(i64, i64)> {
  // SAFETY: a plain query.
  let groups = unsafe { GetActiveProcessorGroupCount() }.max(1);
  (0..groups).flat_map(times_of).collect()
}

fn times_of(group: u16) -> Vec<(i64, i64)> {
  let mut times = [ProcessorTimes::default(); 256];
  let mut used = 0u32;
  // SAFETY: the sizes given are the array's and the number's.
  let status = unsafe {
    NtQuerySystemInformationEx(
      PROCESSORS,
      (&raw const group).cast(),
      size_of::<u16>() as u32,
      times.as_mut_ptr().cast(),
      size_of_val(&times) as u32,
      &raw mut used,
    )
  };
  if status.is_err() {
    return Vec::new();
  }
  times
    .iter()
    .take(used as usize / size_of::<ProcessorTimes>())
    .map(|t| (t.idle, t.kernel + t.user))
    .collect()
}

fn memory() -> Memory {
  let mut info = PERFORMANCE_INFORMATION::default();
  let size = size_of::<PERFORMANCE_INFORMATION>() as u32;
  // SAFETY: the structure and its own size.
  if unsafe { GetPerformanceInfo(&raw mut info, size) }.is_err() {
    return Memory::default();
  }
  let bytes = |pages: usize| pages as u64 * info.PageSize as u64;
  Memory {
    total: bytes(info.PhysicalTotal),
    available: bytes(info.PhysicalAvailable),
    cached: bytes(info.SystemCache),
    committed: bytes(info.CommitTotal),
    commit_limit: bytes(info.CommitLimit),
    paged_pool: bytes(info.KernelPaged),
    nonpaged_pool: bytes(info.KernelNonpaged),
  }
}

/// The process of the desktop, which is Windows Explorer's.
pub(super) fn shell() -> Option<u32> {
  let mut process = 0;
  // SAFETY: writes one number.
  unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&raw mut process)) };
  (process != 0).then_some(process)
}

/// The windows a person would call an app, by process. Nothing here sends
/// the windows a message, so a hung one can't hold us up.
fn windows() -> HashMap<u32, WindowInfo> {
  unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `found` is the map below, which outlives the enumeration.
    let found = unsafe { &mut *(found.0 as *mut HashMap<u32, WindowInfo>) };
    if let Some((pid, info)) = app_window(window) {
      let entry = found.entry(pid).or_insert_with(|| info.clone());
      entry.hung |= info.hung;
    }
    true.into()
  }
  let mut found = HashMap::new();
  // SAFETY: `visit` runs only during the call.
  let all = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut found) as isize)) };
  if let Err(e) = all {
    eprintln!("could not list windows: {e}");
  }
  found
}

fn app_window(window: HWND) -> Option<(u32, WindowInfo)> {
  // SAFETY: calls on a window that may be gone by now, in which case each
  // fails; buffers go with their sizes.
  unsafe {
    if !IsWindowVisible(window).as_bool()
      || GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid())
      || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
    {
      return None;
    }
    let mut cloaked = 0u32;
    let asked = DwmGetWindowAttribute(
      window,
      DWMWA_CLOAKED,
      (&raw mut cloaked).cast(),
      size_of::<u32>() as u32,
    );
    if asked.is_ok() && cloaked != 0 {
      return None;
    }
    let mut title = [0u16; 256];
    if InternalGetWindowText(window, &mut title) <= 0 {
      return None;
    }
    let mut class = [0u16; 64];
    GetClassNameW(window, &mut class);
    let class = text(&class);
    if class == "Progman" {
      return None;
    }
    // A store app's frame belongs to another process than the app.
    let owner = if class == "ApplicationFrameWindow" {
      FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None).unwrap_or(window)
    } else {
      window
    };
    let mut pid = 0;
    GetWindowThreadProcessId(owner, Some(&raw mut pid));
    (pid != 0).then(|| {
      (
        pid,
        WindowInfo {
          title: text(&title),
          hung: IsHungAppWindow(window).as_bool(),
        },
      )
    })
  }
}
