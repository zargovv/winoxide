//! Actions, as this user or through one UAC prompt.

use std::process::Command;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
  CloseHandle, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER,
  ERROR_PATH_NOT_FOUND, FILETIME, HANDLE, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Threading::{
  GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes, IsProcessCritical, OpenProcess,
  PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
  SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
  ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{BOOL, Error, HRESULT, HSTRING, PCWSTR, w};

use super::{processes, services, startup, windows_dir};
use crate::ProcId;
use crate::action::{Action, Failure, Reason, command_line};

const DENIED: &str = "Windows denied access";
/// Windows Explorer is given so long to start again by itself.
const BY_ITSELF: Duration = Duration::from_secs(3);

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

impl From<Error> for Failure {
  fn from(e: Error) -> Self {
    Self {
      message: explain(&e),
      needs_admin: e.code() == ERROR_ACCESS_DENIED.to_hresult(),
      code: WIN32_ERROR::from_error(&e).map_or(1, |code| code.0),
    }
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
        if let Err(f) = end(*id) {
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
    Action::RestartShell(id) => restart_shell(*id),
    Action::Service { name, verb } => services::control(name, *verb),
    Action::Startup {
      scope,
      name,
      enable,
    } => startup::set(*scope, name, *enable).map_err(Failure::from),
  }
}

/// Windows Explorer is the desktop and the taskbar too. Ended by somebody,
/// it mostly doesn't start again by itself.
fn restart_shell(id: ProcId) -> Result<(), Failure> {
  end(id)?;
  let ended = Instant::now();
  while ended.elapsed() < BY_ITSELF {
    std::thread::sleep(Duration::from_millis(100));
    if processes::shell().is_some_and(|now| now != id.pid) {
      return Ok(());
    }
  }
  let program = std::path::Path::new(&windows_dir()).join("explorer.exe");
  let started = Command::new(program).spawn();
  started
    .map(drop)
    .map_err(|e| Failure::plain(format!("Windows Explorer didn't start again: {e}")))
}

fn end(id: ProcId) -> Result<(), Failure> {
  // SAFETY: the handle lives as long as it is used.
  unsafe {
    if id.pid == GetCurrentProcessId() {
      return Err(Reason::Ourselves.into());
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
      Err(e) => return Err(e.into()),
    };
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    GetProcessTimes(process.0, created, exited, kernel, user)?;
    let created = i64::from(created.dwHighDateTime) << 32 | i64::from(created.dwLowDateTime);
    if created != id.created {
      return Ok(()); // It ended, and its id went to another.
    }
    let mut critical = BOOL::default();
    IsProcessCritical(process.0, &raw mut critical)?;
    if critical.as_bool() {
      return Err(Reason::Critical.into());
    }
    match TerminateProcess(process.0, 1) {
      Ok(()) => Ok(()),
      // It may have ended by itself just now, which is refused the same way.
      Err(_) if WaitForSingleObject(process.0, 0) == WAIT_OBJECT_0 => Ok(()),
      Err(e) => Err(e.into()),
    }
  }
}

/// Does it in a copy of this program with admin rights, after Windows asked
/// the user. Waits for it: never call this on the window's thread.
///
/// # Errors
/// If the user said no, or it failed there as well.
pub fn perform_elevated(action: &Action) -> Result<(), Failure> {
  let exe = settings::ours::file().map_err(|e| Failure::plain(e.to_string()))?;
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
      return Err(Failure::plain(if said_no {
        "Canceled".into()
      } else {
        explain(&e)
      }));
    }
    let process = Handle(info.hProcess);
    // A service may take its 20 seconds to stop and 20 more to start.
    if WaitForSingleObject(process.0, 60_000) != WAIT_OBJECT_0 {
      return Err(Failure::plain("It is taking too long"));
    }
    let mut code = 1u32;
    GetExitCodeProcess(process.0, &raw mut code).map_err(|e| Failure::plain(explain(&e)))?;
    code
  };
  if code == 0 { Ok(()) } else { Err(told(code)) }
}

/// What the elevated copy ended with, in words.
fn told(code: u32) -> Failure {
  if let Some(reason) = Reason::of(code) {
    return reason.into();
  }
  if code == ERROR_ACCESS_DENIED.0 {
    return Failure::plain("Windows refused this even with admin rights");
  }
  let known = (2..0x1_0000).contains(&code);
  let words = known.then(|| explain(&Error::from_hresult(HRESULT::from_win32(code))));
  let words = words.filter(|w| !w.is_empty());
  Failure::plain(words.unwrap_or_else(|| "It failed with admin rights too".into()))
}

/// Opens one of Windows' own tools, or a search in the browser. May wait for
/// them: never call this on the window's thread.
///
/// # Errors
/// If Windows can't open it.
pub fn open(place: &super::super::Place) -> Result<(), Failure> {
  ask_for(&place.target(), "", false).map_err(Failure::from)
}

/// Runs a line as typed: a program with what it is told, a document, a
/// folder or an address. May wait: never call this on the window's thread.
///
/// # Errors
/// If there is no such thing, or the user or Windows said no.
pub fn run(line: &str, as_admin: bool) -> Result<(), Failure> {
  let line = expanded(line);
  let is_there = |path: &str| std::path::Path::new(path).exists();
  let Some((what, told)) = crate::line::split(&line, is_there) else {
    return Ok(());
  };
  ask_for(&what, &told, as_admin).map_err(|e| {
    let code = e.code();
    if code == ERROR_CANCELLED.to_hresult() {
      Failure::plain("Canceled")
    } else if code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult()
    {
      Failure::plain(format!("Windows can\u{2019}t find \u{201C}{what}\u{201D}"))
    } else {
      Failure::plain(explain(&e))
    }
  })
}

/// With the values of the variables in it, such as `%APPDATA%`.
fn expanded(line: &str) -> String {
  let line = HSTRING::from(line);
  // SAFETY: fills a buffer of the size given; the size it needs comes first.
  unsafe {
    let mut out = vec![0u16; ExpandEnvironmentStringsW(&line, None) as usize];
    ExpandEnvironmentStringsW(&line, Some(&mut out));
    super::text(&out)
  }
}

fn ask_for(what: &str, told: &str, as_admin: bool) -> Result<(), Error> {
  let (file, told) = (HSTRING::from(what), HSTRING::from(told));
  let home = HSTRING::from(std::env::var("USERPROFILE").unwrap_or_default());
  let mut info = SHELLEXECUTEINFOW {
    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
    // The thread ends right after this. What is wrong is said in our window.
    fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
    lpVerb: if as_admin {
      w!("runas")
    } else {
      PCWSTR::null()
    },
    lpFile: PCWSTR(file.as_ptr()),
    lpParameters: PCWSTR(told.as_ptr()),
    lpDirectory: PCWSTR(home.as_ptr()),
    nShow: SW_SHOWNORMAL.0,
    ..Default::default()
  };
  // SAFETY: what `info` points to outlives the call.
  unsafe {
    let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
    let opened = ShellExecuteExW(&raw mut info);
    if initialized {
      CoUninitialize();
    }
    opened
  }
}
