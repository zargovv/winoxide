//! Windows' list of apps, and how a session ends.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
  AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
  TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Power::{IsPwrHibernateAllowed, SetSuspendState};
use windows::Win32::System::Shutdown::{
  EWX_HYBRID_SHUTDOWN, EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation,
  SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{
  BHID_EnumItems, IEnumShellItems, IShellItem, IShellItem2, SHCreateItemFromParsingName,
  SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface as _, PCWSTR, PWSTR, Result, w};

use crate::apps::{App, is_file};
use crate::sys::End;

/// All there are, as Windows' own Start has them. Takes a moment.
#[must_use]
pub fn apps() -> Vec<App> {
  icons::prepare();
  listed().unwrap_or_else(|e| {
    eprintln!("taskbar: no list of apps: {e}");
    Vec::new()
  })
}

fn listed() -> Result<Vec<App>> {
  let text = |text: PWSTR| {
    // SAFETY: Windows gave it to us, whole, to be freed.
    unsafe {
      let said = text.to_string().unwrap_or_default();
      CoTaskMemFree(Some(text.as_ptr().cast()));
      said
    }
  };
  let target = PKEY_Link_TargetParsingPath;
  let mut all = Vec::new();
  // SAFETY: plain COM calls on a thread with COM.
  unsafe {
    let place: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
    let each: IEnumShellItems = place.BindToHandler(None, &BHID_EnumItems)?;
    loop {
      let mut one = [None];
      if each.Next(&mut one, None).is_err() {
        break;
      }
      let [Some(item)] = one else { break };
      let (Ok(id), Ok(name)) = (
        item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING),
        item.GetDisplayName(SIGDN_NORMALDISPLAY),
      ) else {
        continue;
      };
      let program = item
        .cast::<IShellItem2>()
        .and_then(|i| i.GetString(&raw const target));
      all.push(App {
        id: text(id),
        name: text(name),
        program: program.map(text).unwrap_or_default(),
      });
    }
  }
  Ok(all)
}

/// Starts an app from the list with all rights. Windows asks the user.
///
/// # Errors
/// In words for the user.
pub fn launch_as_admin(id: &str) -> std::result::Result<(), String> {
  icons::prepare();
  let what = if is_file(id) {
    HSTRING::from(id)
  } else {
    HSTRING::from(format!(r"shell:AppsFolder\{id}"))
  };
  let none = PCWSTR::null();
  // SAFETY: the texts live through the call.
  let done = unsafe { ShellExecuteW(None, w!("runas"), &what, none, none, SW_SHOWNORMAL) };
  match done.0 as usize {
    // The user said no.
    5 => Ok(()),
    n if n <= 32 => Err(format!("Windows could not start it (error {n}).")),
    _ => Ok(()),
  }
}

/// Programs are asked whether they can end, and may say no, as from Windows'
/// own Start.
///
/// # Errors
/// In words for the user.
pub fn end_session(how: End) -> std::result::Result<(), String> {
  let why = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
  // SAFETY: documented calls about this session.
  let done = unsafe {
    match how {
      End::Lock => LockWorkStation(),
      End::SignOut => ExitWindowsEx(EWX_LOGOFF, why),
      End::Sleep | End::Hibernate => allowed().and_then(|()| {
        if SetSuspendState(how == End::Hibernate, false, false) {
          Ok(())
        } else {
          Err(windows::core::Error::from_win32())
        }
      }),
      End::Restart => allowed().and_then(|()| ExitWindowsEx(EWX_REBOOT, why)),
      End::ShutDown => {
        allowed().and_then(|()| ExitWindowsEx(EWX_SHUTDOWN | EWX_HYBRID_SHUTDOWN, why))
      }
    }
  };
  done.map_err(|e| e.message())
}

/// Whether hibernating is switched on (`powercfg /hibernate`) and the
/// computer can. Asks Windows' power settings: not on a window's thread.
#[must_use]
pub fn can_hibernate() -> bool {
  // SAFETY: a question without arguments.
  unsafe { IsPwrHibernateAllowed() }
}

/// Switches on the right every user has, but that must be asked for.
fn allowed() -> Result<()> {
  // SAFETY: the token is closed, and the records live through the calls.
  unsafe {
    let mut token = HANDLE::default();
    OpenProcessToken(
      GetCurrentProcess(),
      TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
      &raw mut token,
    )?;
    let mut rights = TOKEN_PRIVILEGES {
      PrivilegeCount: 1,
      ..TOKEN_PRIVILEGES::default()
    };
    rights.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    let luid = &raw mut rights.Privileges[0].Luid;
    let done = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, luid)
      .and_then(|()| AdjustTokenPrivileges(token, false, Some(&raw const rights), 0, None, None));
    let _ = CloseHandle(token);
    done
  }
}
