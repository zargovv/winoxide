//! Startup entries: the registry's `Run` keys and the Startup folders, with
//! the switches Windows keeps for them.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{
  HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_32KEY,
  KEY_WOW64_64KEY, REG_BINARY, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ,
  REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegEnumValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::{
  FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{HSTRING, PWSTR, Result};

use super::{text, text_at};
use crate::startup::{Scope, StartupItem, is_enabled, program, switch};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// An open registry key that closes itself.
struct Key(HKEY);

impl Drop for Key {
  fn drop(&mut self) {
    // SAFETY: opened by us and closed once.
    let _ = unsafe { RegCloseKey(self.0) };
  }
}

fn root(scope: Scope) -> HKEY {
  if scope.whole_machine() {
    HKEY_LOCAL_MACHINE
  } else {
    HKEY_CURRENT_USER
  }
}

fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
  let mut key = HKEY::default();
  // SAFETY: `key` receives the handle.
  let opened = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, access, &raw mut key) };
  (opened == ERROR_SUCCESS).then_some(Key(key))
}

fn values(key: &Key) -> Vec<(String, REG_VALUE_TYPE, Vec<u8>)> {
  let mut out = Vec::new();
  // The longest name Windows allows, and more than any command line.
  let mut name = vec![0u16; 16384];
  let mut data = vec![0u8; 65536];
  for i in 0.. {
    let (mut name_len, mut len) = (name.len() as u32, data.len() as u32);
    let mut kind = REG_VALUE_TYPE::default();
    // SAFETY: both buffers go with their lengths.
    let read = unsafe {
      RegEnumValueW(
        key.0,
        i,
        Some(PWSTR(name.as_mut_ptr())),
        &raw mut name_len,
        None,
        Some((&raw mut kind).cast()),
        Some(data.as_mut_ptr()),
        Some(&raw mut len),
      )
    };
    if read != ERROR_SUCCESS {
      break;
    }
    out.push((
      String::from_utf16_lossy(&name[..name_len as usize]),
      kind,
      data[..len as usize].to_vec(),
    ));
  }
  out
}

fn expand(command: &str) -> String {
  let mut out = vec![0u16; 8192];
  // SAFETY: the buffer goes with its length.
  let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(command), Some(&mut out)) };
  if n == 0 || n as usize > out.len() {
    return command.to_string();
  }
  text(&out)
}

pub fn list() -> Vec<StartupItem> {
  let mut out: Vec<StartupItem> = Scope::ALL.into_iter().flat_map(entries).collect();
  out.sort_by_key(|i| i.name.to_lowercase());
  out
}

fn entries(scope: Scope) -> Vec<StartupItem> {
  let switches = open(
    root(scope),
    &format!("{APPROVED}\\{}", scope.approved()),
    KEY_READ | KEY_WOW64_64KEY,
  )
  .map(|k| values(&k))
  .unwrap_or_default();
  let enabled = |name: &str| {
    let stored = switches.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name));
    is_enabled(stored.map(|(_, _, data)| data.as_slice()))
  };
  match scope {
    Scope::UserRun | Scope::MachineRun | Scope::MachineRun32 => {
      let view = if scope == Scope::MachineRun32 {
        KEY_WOW64_32KEY
      } else {
        KEY_WOW64_64KEY
      };
      let Some(key) = open(root(scope), RUN, KEY_READ | view) else {
        return Vec::new();
      };
      values(&key)
        .into_iter()
        .filter(|(name, kind, _)| !name.is_empty() && (*kind == REG_SZ || *kind == REG_EXPAND_SZ))
        .map(|(name, _, data)| {
          let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
          let command = expand(&text(&units));
          StartupItem {
            scope,
            enabled: enabled(&name),
            path: program(&command),
            name,
            command,
          }
        })
        .collect()
    }
    Scope::UserFolder | Scope::MachineFolder => folder(scope)
      .and_then(|dir| std::fs::read_dir(dir).ok())
      .into_iter()
      .flatten()
      .flatten()
      .filter(|f| !f.file_name().eq_ignore_ascii_case("desktop.ini"))
      .map(|f| {
        let name = f.file_name().to_string_lossy().into_owned();
        let path = f.path().to_string_lossy().into_owned();
        StartupItem {
          scope,
          enabled: enabled(&name),
          name,
          command: path.clone(),
          path: Some(path),
        }
      })
      .collect(),
  }
}

fn folder(scope: Scope) -> Option<String> {
  let id = if scope == Scope::UserFolder {
    FOLDERID_Startup
  } else {
    FOLDERID_CommonStartup
  };
  // SAFETY: the text returned is ours to free, once.
  unsafe {
    let path = SHGetKnownFolderPath(&raw const id, KF_FLAG_DEFAULT, None).ok()?;
    let text = text_at(path.0);
    CoTaskMemFree(Some(path.0.cast_const().cast()));
    Some(text)
  }
}

/// Turns an entry on or off, as Windows' own Task Manager does; the entry
/// itself is left as it is.
pub fn set(scope: Scope, name: &str, enable: bool) -> Result<()> {
  // SAFETY: no arguments.
  let now = unsafe { GetSystemTimeAsFileTime() };
  let now = u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime);
  let path = format!("{APPROVED}\\{}", scope.approved());
  let mut key = HKEY::default();
  // SAFETY: `key` receives the handle and is closed by its wrapper.
  unsafe {
    RegCreateKeyExW(
      root(scope),
      &HSTRING::from(path),
      None,
      None,
      REG_OPTION_NON_VOLATILE,
      KEY_SET_VALUE | KEY_WOW64_64KEY,
      None,
      &raw mut key,
      None,
    )
    .ok()?;
    let key = Key(key);
    RegSetValueExW(
      key.0,
      &HSTRING::from(name),
      None,
      REG_BINARY,
      Some(&switch(enable, now)),
    )
    .ok()
  }
}
