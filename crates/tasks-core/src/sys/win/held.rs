//! Asks Windows' Restart Manager, which installers ask the same thing, which
//! processes have a file open. Nothing is closed or restarted.

use std::path::Path;

use windows::Win32::Foundation::{ERROR_MORE_DATA, WIN32_ERROR};
use windows::Win32::System::RestartManager::{
  CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::ProcId;
use crate::action::Failure;
use crate::held::{Found, files};

/// A session that ends itself: there are only 64 of them.
struct Session(u32);

impl Drop for Session {
  fn drop(&mut self) {
    // SAFETY: started by us and ended once.
    let _ = unsafe { RmEndSession(self.0) };
  }
}

/// Who has the file open, or any file in the folder. May wait for the disk:
/// never call this on the window's thread.
///
/// # Errors
/// If there is no such file, or Windows doesn't say.
pub fn who_has(path: &Path) -> Result<Found, Failure> {
  let (files, more) = files(path).map_err(|_| Failure::plain("There is nothing at this path"))?;
  let names: Vec<HSTRING> = files.iter().map(|f| HSTRING::from(f.as_os_str())).collect();
  let names: Vec<PCWSTR> = names.iter().map(|n| PCWSTR(n.as_ptr())).collect();
  let checked = |code: WIN32_ERROR| code.ok().map_err(Failure::from);
  // SAFETY: names and buffers outlive the calls, and are as large as is said.
  unsafe {
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    checked(RmStartSession(
      &raw mut session,
      None,
      PWSTR(key.as_mut_ptr()),
    ))?;
    let session = Session(session);
    if !names.is_empty() {
      checked(RmRegisterResources(session.0, Some(&names), None, None))?;
    }
    let mut list = Vec::<RM_PROCESS_INFO>::new();
    // Others may open it between two calls.
    for _ in 0..5 {
      let (mut needed, mut count, mut reasons) = (0, list.len() as u32, 0);
      let into = (!list.is_empty()).then_some(list.as_mut_ptr());
      let said = RmGetList(
        session.0,
        &raw mut needed,
        &raw mut count,
        into,
        &raw mut reasons,
      );
      if said != ERROR_MORE_DATA {
        checked(said)?;
        list.truncate(count as usize);
        break;
      }
      list.resize(needed as usize + 4, RM_PROCESS_INFO::default());
    }
    let by = list.iter().filter(|p| p.Process.dwProcessId != 0).map(|p| {
      let began = p.Process.ProcessStartTime;
      ProcId {
        pid: p.Process.dwProcessId,
        created: i64::from(began.dwHighDateTime) << 32 | i64::from(began.dwLowDateTime),
      }
    });
    Ok(Found {
      by: by.collect(),
      more,
    })
  }
}
