//! Icons that were there before our tray. Programs are asked to add theirs
//! again, but some don't listen, such as Spotify: those that started first
//! would be missing until they start anew. Windows remembers every icon it has
//! ever shown, for its settings, and says of a given one whether it is there
//! now. All of that is only read. What it doesn't tell is how such an icon is
//! pressed.

use std::collections::HashMap;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Diagnostics::ToolHelp::{
  CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
  HKEY, HKEY_CURRENT_USER, KEY_READ, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
  RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
use windows::Win32::UI::WindowsAndMessaging::{
  EnumWindows, FindWindowExW, GW_OWNER, GetWindow, GetWindowTextLengthW, HWND_MESSAGE,
  IsWindowVisible,
};
use windows::core::{BOOL, GUID, HSTRING, PCWSTR, PWSTR};

use super::watch::{process_of, program};
use crate::notice::Lost;

const ALL: &str = r"Control Panel\NotifyIconSettings";
/// No picture of an icon is larger.
const MOST: usize = 256 * 1024;

/// The icons Windows' tray has and `known` doesn't: that is asked by window,
/// number and id. Waits for Explorer and the disk.
pub(super) fn lost(known: impl Fn(u32, u32, Option<[u8; 16]>) -> bool) -> Vec<Lost> {
  let running = running();
  let mut out = Vec::new();
  for kept in kept() {
    let Some(windows) = running.get(&kept.name) else {
      continue;
    };
    let held = windows.iter().find(|(window, _)| {
      let short = window.0 as usize as u32;
      let guid = kept.guid.map(bytes);
      !known(short, kept.uid, guid) && is_there(*window, &kept)
    });
    if let Some((window, path)) = held {
      out.push(Lost {
        window: window.0 as usize as u32,
        uid: kept.uid,
        guid: kept.guid.map(bytes),
        process: process_of(*window),
        program: path.clone(),
        tip: kept.tip(),
        icon: kept.picture(),
      });
    }
  }
  out
}

/// All windows on the desktop, from the front.
fn windows() -> Vec<HWND> {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Vec` below, alive for the whole enumeration.
    unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(h);
    BOOL(1)
  }
  let mut all: Vec<HWND> = Vec::new();
  // SAFETY: the callback only adds to `all`.
  let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
  all
}

/// Some window of a program, for as long as it runs.
pub(super) fn window_of(process: u32) -> Option<HWND> {
  let mut all = everything().into_iter();
  all.find(|h| process_of(*h) == process)
}

/// The window the user sees of a program, if there is one.
pub(super) fn seen_of(process: u32) -> Option<HWND> {
  // SAFETY: plain queries.
  let seen = |h: &HWND| unsafe {
    let owned = GetWindow(*h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
    IsWindowVisible(*h).as_bool() && !owned && GetWindowTextLengthW(*h) > 0
  };
  let mut all = windows().into_iter();
  all.find(|h| process_of(*h) == process && seen(h))
}

/// All windows there are, also those that are never shown.
fn everything() -> Vec<HWND> {
  let mut all = windows();
  let mut last = None;
  // SAFETY: plain queries.
  while let Ok(next) =
    unsafe { FindWindowExW(Some(HWND_MESSAGE), last, PCWSTR::null(), PCWSTR::null()) }
  {
    all.push(next);
    last = Some(next);
    if all.len() > 20_000 {
      break;
    }
  }
  all
}

/// All windows by the file name of their program. Windows' and our own icons
/// are not among the lost.
fn running() -> HashMap<String, Vec<(HWND, String)>> {
  let all = everything();
  let names = names();
  let mut programs: HashMap<u32, String> = HashMap::new();
  let mut out: HashMap<String, Vec<(HWND, String)>> = HashMap::new();
  for window in all {
    let process = process_of(window);
    let path = programs.entry(process).or_insert_with(|| {
      // An administrator's tells its name only.
      let path = program(process);
      let name = || names.get(&process).cloned().unwrap_or_default();
      if path.is_empty() { name() } else { path }
    });
    let name = file_name(path);
    if process != std::process::id() && !name.is_empty() && name != "explorer.exe" {
      out.entry(name).or_default().push((window, path.clone()));
    }
  }
  out
}

/// The file name of every program that runs.
fn names() -> HashMap<u32, String> {
  let mut out = HashMap::new();
  let mut one = PROCESSENTRY32W {
    dwSize: size_of::<PROCESSENTRY32W>() as u32,
    ..PROCESSENTRY32W::default()
  };
  // SAFETY: the list is closed here; the record says its size.
  unsafe {
    let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
      return out;
    };
    let mut next = Process32FirstW(all, &raw mut one);
    while next.is_ok() {
      let name = one.szExeFile.iter().take_while(|u| **u != 0);
      let name: Vec<u16> = name.copied().collect();
      out.insert(one.th32ProcessID, String::from_utf16_lossy(&name));
      next = Process32NextW(all, &raw mut one);
    }
    let _ = CloseHandle(all);
  }
  out
}

fn file_name(path: &str) -> String {
  path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

fn is_there(window: HWND, kept: &Kept) -> bool {
  let which = NOTIFYICONIDENTIFIER {
    cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
    hWnd: window,
    uID: kept.uid,
    guidItem: kept.guid.unwrap_or_default(),
  };
  // SAFETY: a query with a whole structure.
  unsafe { Shell_NotifyIconGetRect(&raw const which) }.is_ok()
}

/// As it lies in memory, which is how programs send it.
fn bytes(id: GUID) -> [u8; 16] {
  let mut out = [0; 16];
  out[..4].copy_from_slice(&id.data1.to_le_bytes());
  out[4..6].copy_from_slice(&id.data2.to_le_bytes());
  out[6..8].copy_from_slice(&id.data3.to_le_bytes());
  out[8..].copy_from_slice(&id.data4);
  out
}

/// An icon Windows has shown at some time.
struct Kept {
  key: HSTRING,
  name: String,
  uid: u32,
  guid: Option<GUID>,
}

impl Kept {
  fn tip(&self) -> String {
    text(&self.key, "InitialTooltip").unwrap_or_default()
  }

  fn picture(&self) -> Option<icons::Icon> {
    let png = value(&self.key, "IconSnapshot", RRF_RT_REG_BINARY)?;
    // Its width is in its head.
    let side = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    // SAFETY: paired with the call below; the picture is gone by then.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let picture = super::media::decoded(&png, side.clamp(16, 256));
    if com {
      // SAFETY: as above.
      unsafe { CoUninitialize() };
    }
    let picture = picture.ok()?;
    Some(icons::Icon {
      side: picture.side,
      bgra: picture.bgra,
    })
  }
}

fn kept() -> Vec<Kept> {
  let mut out = Vec::new();
  let mut all = HKEY::default();
  // SAFETY: closed below; every buffer goes with its size.
  unsafe {
    let path = HSTRING::from(ALL);
    if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &raw mut all).is_err() {
      return out;
    }
    for at in 0.. {
      let mut name = [0u16; 256];
      let mut len = name.len() as u32;
      let buffer = Some(PWSTR(name.as_mut_ptr()));
      let next = RegEnumKeyExW(all, at, buffer, &raw mut len, None, None, None, None);
      if next.is_err() {
        break;
      }
      let name = String::from_utf16_lossy(&name[..len as usize]);
      out.extend(one(&HSTRING::from(format!(r"{ALL}\{name}"))));
    }
    let _ = RegCloseKey(all);
  }
  out
}

fn one(key: &HSTRING) -> Option<Kept> {
  let guid = text(key, "IconGuid");
  let guid = guid.and_then(|g| GUID::try_from(g.trim_matches(['{', '}'])).ok());
  let uid = value(key, "UID", RRF_RT_REG_DWORD)
    .and_then(|v| Some(u32::from_le_bytes(v.get(..4)?.try_into().ok()?)));
  if uid.is_none() && guid.is_none() {
    return None;
  }
  Some(Kept {
    key: key.clone(),
    // Its folder may be written as an id.
    name: file_name(&text(key, "ExecutablePath")?),
    uid: uid.unwrap_or(0),
    guid,
  })
}

fn text(key: &HSTRING, name: &str) -> Option<String> {
  let bytes = value(key, name, RRF_RT_REG_SZ)?;
  let units = bytes.as_chunks::<2>().0.iter();
  let units = units
    .map(|u| u16::from_le_bytes(*u))
    .take_while(|u| *u != 0);
  Some(String::from_utf16_lossy(&units.collect::<Vec<_>>()))
}

fn value(key: &HSTRING, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
  let name = HSTRING::from(name);
  let mut size = 0u32;
  let ask = |to: Option<*mut core::ffi::c_void>, size: &mut u32| {
    // SAFETY: the buffer, where there is one, is as large as `size` says.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &name, kind, None, to, Some(size)) }
  };
  ask(None, &mut size).is_ok().then_some(())?;
  let mut out = vec![0u8; (size as usize).min(MOST)];
  size = out.len() as u32;
  ask(Some(out.as_mut_ptr().cast()), &mut size)
    .is_ok()
    .then_some(())?;
  out.truncate(size as usize);
  Some(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  /// By hand, on a real desktop: every icon that could be found.
  #[test]
  #[ignore = "needs a desktop with programs in the tray"]
  fn it_finds_what_windows_shows() {
    let start = std::time::Instant::now();
    let all = lost(|_, _, _| false);
    for l in &all {
      let side = l.icon.as_ref().map(|i| i.side);
      println!("{} uid {} picture {side:?}", file_name(&l.program), l.uid);
    }
    println!("{} in {} ms", all.len(), start.elapsed().as_millis());
  }
}
