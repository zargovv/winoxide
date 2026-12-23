//! Windows.

mod about;
#[expect(
  clippy::inline_always,
  clippy::ref_as_ptr,
  reason = "in what `implement` writes"
)]
mod did;
mod drag;
mod facts;
mod linger;
mod offers;
mod ops;
mod places;
mod watch;

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::MetadataExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
  DATE_LONGDATE, DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::Storage::FileSystem::{
  FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
  FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_SYSTEM, FindClose, FindFirstFileW,
  WIN32_FIND_DATAW,
};
use windows::Win32::System::LibraryLoader::{
  GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, ReleaseCapture, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{Error, HSTRING, PCSTR, PCWSTR, w};

use crate::job::Job;
use crate::looks::Look;
use crate::path::Held;

pub use about::{cluster, disk, is_blocked, mark, marks, on_disk, unblock, why};
pub use places::{ask, drives, places};
pub use watch::Watch;

pub fn without_console(command: &mut Command) {
  command.creation_flags(CREATE_NO_WINDOW.0);
}

/// Lets a process of ours bring its windows to the front.
pub fn let_lead(pid: u32) {
  // SAFETY: takes a number; refused if we aren't in front ourselves.
  let _ = unsafe { AllowSetForegroundWindow(pid) };
}

/// Gives up the mouse, for a helper to take over the drag. On the window's
/// thread.
pub fn let_go_of_pointer() {
  // SAFETY: no arguments; fails only if it wasn't held.
  let _ = unsafe { ReleaseCapture() };
}

/// Asks Windows to draw its dialogs dark in this process when the user's apps
/// are. Otherwise only parts of them are.
fn follow_dark_mode() {
  /// `SetPreferredAppMode`, which has no name to be found by. Other programs
  /// rely on it too; where it isn't there, the dialogs stay light.
  const SET_MODE: PCSTR = PCSTR(135 as *const u8);
  const FOLLOW: i32 = 1;
  // SAFETY: Windows' own library, from its own folder. The function has had
  // this number and shape since 1809, where it took the same 1 as "allow".
  unsafe {
    if let Ok(theme) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
      && let Some(set) = GetProcAddress(theme, SET_MODE)
    {
      let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
      set(FOLLOW);
    }
  }
}

/// Done while a helper is still idle, so that its job starts at once.
pub fn prepare_helper() {
  follow_dark_mode();
  // SAFETY: first COM call of the process, on its main thread.
  let _ = unsafe { OleInitialize(None) };
}

/// Does a job, for as long as it takes. Only in a helper process.
///
/// # Errors
/// In words for the user.
pub fn perform(job: &Job) -> Result<(), String> {
  match job {
    Job::Drag(paths) => drag::out(paths),
    Job::Offers { within, paths, all } => offers::serve(within, paths, *all),
    Job::Facts(path) => facts::serve(path),
    other => ops::perform(other),
  }
  .or_else(|e| {
    // They said so themselves.
    if canceled(&e) {
      Ok(())
    } else {
      Err(explain(&e))
    }
  })
}

/// The picture of a file, or its icon if it has none. Only in a process for it.
#[must_use]
pub fn look(path: &Path, side: u32) -> Option<Look> {
  facts::look(path, side).ok().flatten()
}

/// A folder with its names in the case the disk has them in, whichever they
/// were typed in. None if one of them can't be asked for.
#[must_use]
pub fn as_named(path: &Path) -> Option<PathBuf> {
  use std::path::{Component, Prefix};
  let mut out = PathBuf::new();
  for part in path.components() {
    match part {
      Component::Prefix(p) => match p.kind() {
        Prefix::Disk(disk) => out.push(format!("{}:", char::from(disk.to_ascii_uppercase()))),
        // The names of a server and its share aren't on a disk.
        _ => out.push(p.as_os_str()),
      },
      Component::Normal(name) => {
        let mut found = WIN32_FIND_DATAW::default();
        // SAFETY: the path and what is written to outlive the calls.
        unsafe {
          let search = FindFirstFileW(&wide(&out.join(name)), &raw mut found).ok()?;
          let _ = FindClose(search);
        }
        let len = found.cFileName.iter().position(|c| *c == 0)?;
        let real = OsString::from_wide(&found.cFileName[..len]);
        // Its short name was typed: that one is kept.
        let same = real.to_string_lossy().to_lowercase() == name.to_string_lossy().to_lowercase();
        out.push(if same { real.as_os_str() } else { name });
      }
      other => out.push(other),
    }
  }
  Some(out)
}

fn canceled(e: &Error) -> bool {
  /// `COPYENGINE_E_USER_CANCELLED`
  const COPY_CANCELED: u32 = 0x8027_0000;
  e.code() == ERROR_CANCELLED.to_hresult() || e.code().0 as u32 == COPY_CANCELED
}

fn explain(e: &Error) -> String {
  if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
    return "Windows denied access".into();
  }
  let text = e.message();
  let text = text.trim().trim_end_matches('.');
  if text.is_empty() {
    format!("Windows refused ({:#010x})", e.code().0)
  } else {
    text.to_string()
  }
}

/// The keys that change what a drop does, as they are now.
#[must_use]
pub fn held() -> Option<Held> {
  // SAFETY: reads the state of a key.
  let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0;
  Some(Held {
    control: down(VK_CONTROL),
    shift: down(VK_SHIFT),
  })
}

/// Whether it is a folder, and whether it is hidden. Links to folders count
/// as folders; nothing but the listing is read.
#[must_use]
pub fn traits(_path: &Path, meta: &std::fs::Metadata, _label: &str) -> (bool, bool) {
  let a = meta.file_attributes();
  (
    a & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
    a & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0,
  )
}

/// Whether what is in it is still in the cloud: reading it would fetch it.
#[must_use]
pub fn is_only_away(meta: &std::fs::Metadata) -> bool {
  let away = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
  meta.file_attributes() & away.0 != 0
}

fn is_away(path: &Path) -> bool {
  std::fs::symlink_metadata(path).is_ok_and(|m| is_only_away(&m))
}

/// A date and time the way the user's region writes them.
#[must_use]
pub fn when(t: SystemTime) -> String {
  let Some(local) = local(t) else {
    return String::new();
  };
  let (mut date, mut time) = ([0u16; 80], [0u16; 80]);
  // SAFETY: all buffers are ours and passed with their size.
  unsafe {
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_SHORTDATE,
      Some(&raw const local),
      PCWSTR::null(),
      Some(&mut date),
      PCWSTR::null(),
    );
    GetTimeFormatEx(
      PCWSTR::null(),
      TIME_NOSECONDS,
      Some(&raw const local),
      PCWSTR::null(),
      Some(&mut time),
    );
  }
  format!("{} {}", text(&date), text(&time))
}

/// Changes whenever anything is put on the clipboard. Doesn't open it.
#[must_use]
pub fn clipboard_turn() -> u32 {
  // SAFETY: no arguments.
  unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

/// The day it was where the user is, counted from 1970.
#[must_use]
pub fn day(t: SystemTime) -> Option<i64> {
  let l = local(t)?;
  let part = |n: u16| i64::from(n);
  Some(crate::groups::days(
    part(l.wYear),
    part(l.wMonth),
    part(l.wDay),
  ))
}

/// That day, written out as the user is used to.
#[must_use]
pub fn long_date(t: SystemTime) -> String {
  let Some(local) = local(t) else {
    return String::new();
  };
  let mut date = [0u16; 120];
  // SAFETY: the buffer is ours and passed with its size.
  unsafe {
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_LONGDATE,
      Some(&raw const local),
      PCWSTR::null(),
      Some(&mut date),
      PCWSTR::null(),
    );
  }
  text(&date)
}

fn local(t: SystemTime) -> Option<SYSTEMTIME> {
  /// From 1601, where Windows starts counting, to 1970.
  const EPOCH: u64 = 11_644_473_600;
  let since = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
  let ticks = (since.as_secs() + EPOCH) * 10_000_000;
  let file = FILETIME {
    dwLowDateTime: ticks as u32,
    dwHighDateTime: (ticks >> 32) as u32,
  };
  let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
  // SAFETY: both are ours.
  unsafe {
    FileTimeToSystemTime(&raw const file, &raw mut utc).ok()?;
    SystemTimeToTzSpecificLocalTime(None, &raw const utc, &raw mut local).ok()?;
  }
  Some(local)
}

/// Text up to its terminating zero.
fn text(units: &[u16]) -> String {
  let len = units.iter().position(|u| *u == 0).unwrap_or(units.len());
  String::from_utf16_lossy(&units[..len])
}

fn wide(path: &Path) -> HSTRING {
  HSTRING::from(path.as_os_str())
}

/// The window seen at a point of the screen, in its pixels: the whole window,
/// not a part of it. 0 where there is none.
#[must_use]
pub fn window_at(x: f32, y: f32) -> isize {
  use windows::Win32::Foundation::POINT;
  use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
  let at = POINT {
    x: x.round() as i32,
    y: y.round() as i32,
  };
  // SAFETY: only asks; the handles are not kept.
  unsafe {
    let hit = WindowFromPoint(at);
    if hit.is_invalid() {
      return 0;
    }
    GetAncestor(hit, GA_ROOT).0 as isize
  }
}
