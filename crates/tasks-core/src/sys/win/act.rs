//! Actions, as this user or through one UAC prompt.

use windows::Win32::Foundation::{
  CloseHandle, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE,
  WAIT_OBJECT_0,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
  GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess,
  PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
  ILCreateFromPathW, ILFree, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
  SHOpenFolderAndSelectItems, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{BOOL, Error, HSTRING, PCWSTR, w};

use super::{services, startup};
use crate::ProcId;
use crate::action::{Action, Failure, command_line};

const DENIED: &str = "Windows denied access";

/// A handle that closes itself.
struct Handle(HANDLE);

impl Drop for Handle {
  fn drop(&mut self) {
    // SAFETY: opened by us and closed once.
    let _ = unsafe { CloseHandle(self.0) };
  }
}

/// An error in Windows' words, without its trailing punctuation.
pub fn explain(e: &Error) -> String {
  if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
    return DENIED.into();
  }
  e.message().trim().trim_end_matches('.').to_string()
}

fn failure(message: String) -> Failure {
  Failure {
    needs_admin: message == DENIED,
    message,
  }
}

/// Does it, waiting as long as it takes: never call this on the window's thread.
///
/// # Errors
/// Says what Windows refused, and whether admin rights may help.
pub fn perform(action: &Action) -> Result<(), Failure> {
  match action {
    Action::End(ids) => {
      let mut first = None;
      for id in ids {
        if let Err(message) = end(*id) {
          let f = failure(message);
          // A refusal that can be retried matters more than any other.
          if first
            .as_ref()
            .is_none_or(|p: &Failure| f.needs_admin && !p.needs_admin)
          {
            first = Some(f);
          }
        }
      }
      first.map_or(Ok(()), Err)
    }
    Action::Service { name, verb } => services::control(name, *verb).map_err(failure),
    Action::Startup {
      scope,
      name,
      enable,
    } => startup::set(*scope, name, *enable).map_err(|e| failure(explain(&e))),
  }
}

fn end(id: ProcId) -> Result<(), String> {
  // SAFETY: the handle lives as long as it is used.
  unsafe {
    if id.pid == GetCurrentProcessId() {
      return Err("Close this window to end Task Manager itself".into());
    }
    let opened = OpenProcess(
      PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
      false,
      id.pid,
    );
    let process = match opened {
      Ok(h) => Handle(h),
      // No such process: it has already ended.
      Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
      Err(e) => return Err(explain(&e)),
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    GetProcessTimes(process.0, created, exited, kernel, user).map_err(|e| explain(&e))?;
    let created = i64::from(created.dwHighDateTime) << 32 | i64::from(created.dwLowDateTime);
    if created != id.created {
      return Ok(()); // It ended, and its id went to another.
    }
    let mut critical = BOOL::default();
    IsProcessCritical(process.0, &raw mut critical).map_err(|e| explain(&e))?;
    if critical.as_bool() {
      return Err("Windows can't run without this process: ending it would crash the PC".into());
    }
    match TerminateProcess(process.0, 1) {
      Ok(()) => Ok(()),
      // It may have ended by itself just now, which is refused the same way.
      Err(_) if WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 => Ok(()),
      Err(e) => Err(explain(&e)),
    }
  }
}

/// Does it in a copy of this program with admin rights, after Windows asked
/// the user. Waits for it: never call this on the window's thread.
///
/// # Errors
/// If the user said no, or it failed there as well.
pub fn perform_elevated(action: &Action) -> Result<(), Failure> {
  let fail = |message: &str| Failure {
    message: message.into(),
    needs_admin: false,
  };
  let exe = std::env::current_exe().map_err(|e| fail(&e.to_string()))?;
  let file = HSTRING::from(exe.as_os_str());
  let args = HSTRING::from(command_line(&action.to_args()));
  let mut info = SHELLEXECUTEINFOW {
    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
    fMask: SEE_MASK_NOCLOSEPROCESS,
    lpVerb: w!("runas"),
    lpFile: PCWSTR(file.as_ptr()),
    lpParameters: PCWSTR(args.as_ptr()),
    nShow: SW_HIDE.0,
    ..SHELLEXECUTEINFOW::default()
  };
  // SAFETY: the text outlives the call, and the process handle is ours.
  let code = unsafe {
    if let Err(e) = ShellExecuteExW(&raw mut info) {
      let said_no = e.code() == ERROR_CANCELLED.to_hresult();
      return Err(fail(&if said_no {
        "Canceled".to_string()
      } else {
        explain(&e)
      }));
    }
    let process = Handle(info.hProcess);
    // A service may take its 20 seconds to stop and 20 more to start.
    if WaitForSingleObject(process.0, 60_000) != WAIT_OBJECT_0 {
      return Err(fail("It is taking too long"));
    }
    let mut code = 1u32;
    GetExitCodeProcess(process.0, &raw mut code).map_err(|e| fail(&explain(&e)))?;
    code
  };
  if code == 0 {
    Ok(())
  } else {
    Err(fail("Windows refused this even with admin rights"))
  }
}

/// Shows a file in its folder, in Explorer. May wait for Explorer: never
/// call this on the window's thread.
///
/// # Errors
/// If the file is gone or Explorer doesn't answer.
pub fn reveal(path: &str) -> Result<(), Failure> {
  // SAFETY: the list is freed once, after its use.
  unsafe {
    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
    let item = ILCreateFromPathW(&HSTRING::from(path));
    let shown = if item.is_null() {
      Err(failure("The file isn't there anymore".into()))
    } else {
      let shown = SHOpenFolderAndSelectItems(item, None, 0).map_err(|e| failure(explain(&e)));
      ILFree(Some(item));
      shown
    };
    if initialized {
      CoUninitialize();
    }
    shown
  }
}

/// Opens one of Windows' own tools, or a search in the browser. May wait for
/// them: never call this on the window's thread.
///
/// # Errors
/// If Windows can't open it.
pub fn open(place: &super::super::Place) -> Result<(), Failure> {
  let target = HSTRING::from(place.target());
  let mut info = SHELLEXECUTEINFOW {
    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
    // The thread ends right after this.
    fMask: SEE_MASK_NOASYNC,
    lpVerb: w!("open"),
    lpFile: PCWSTR(target.as_ptr()),
    nShow: SW_SHOWNORMAL.0,
    ..Default::default()
  };
  // SAFETY: what `info` points to outlives the call.
  unsafe {
    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
    let opened = ShellExecuteExW(&raw mut info).map_err(|e| failure(explain(&e)));
    if initialized {
      CoUninitialize();
    }
    opened
  }
}
