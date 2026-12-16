use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows::Win32::Foundation::{
  CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HWND, LPARAM,
  WAIT_OBJECT_0,
};
use windows::Win32::System::Registry::{
  HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
  RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
  CreateEventW, INFINITE, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
  QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
  ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GetWindowTextW, GetWindowThreadProcessId,
  IsIconic, IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use crate::apps::{App, Found};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where Windows' own switch for the entry is (Settings, Task Manager).
const APPROVED: PCWSTR =
  w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Winoxide");

/// Whether this is the only run. If not, the other one is told, and it calls
/// its `again`.
pub fn claim_single_run(again: impl Fn() + Send + 'static) -> bool {
  // A scripted run is apart from the one in use.
  let name = if std::env::var_os("LAUNCHER_DEMO").is_some() {
    w!(r"Local\winoxide-launcher-demo")
  } else {
    w!(r"Local\winoxide-launcher")
  };
  // SAFETY: the event is deliberately kept for the life of the process.
  let event = unsafe { CreateEventW(None, false, false, name) };
  // SAFETY: reads what the call above left.
  let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
  let Ok(event) = event else {
    return true;
  };
  if taken {
    // SAFETY: lets the other run come forward in our place, then wakes it.
    unsafe {
      let _ = AllowSetForegroundWindow(ASFW_ANY);
      let _ = SetEvent(event);
    }
    return false;
  }
  let event = event.0 as isize;
  std::thread::spawn(move || {
    let event = windows::Win32::Foundation::HANDLE(event as *mut _);
    // SAFETY: waits on our own event, which is never closed.
    while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
      again();
    }
  });
  true
}

fn ours() -> PathBuf {
  std::env::current_exe().unwrap_or_default()
}

/// The apps as they are now.
pub fn look() -> Vec<Found> {
  let ours = ours();
  App::ALL
    .into_iter()
    .map(|app| {
      let program = app.beside(&ours).filter(|p| p.is_file());
      let shown = program.as_deref();
      Found {
        app,
        open: shown.is_some_and(|p| window_of(app, p).is_some()),
        icon: shown.and_then(|p| icons::of_program(&p.to_string_lossy())),
        program,
      }
    })
    .collect()
}

/// Brings the app's window forward, or starts it: if it has none, or if a
/// `new` one is asked for.
pub fn launch(app: App, new: bool) -> Result<(), String> {
  let program = app
    .beside(&ours())
    .ok_or("the launcher was renamed, so it can't tell what is beside it")?;
  if !new && let Some(window) = window_of(app, &program) {
    // SAFETY: plain window calls that don't wait for the other program.
    unsafe {
      if IsIconic(window).as_bool() {
        let _ = ShowWindowAsync(window, SW_RESTORE);
      }
      let _ = SetForegroundWindow(window);
    }
    return Ok(());
  }
  let started = Command::new(&program)
    .current_dir(program.parent().unwrap_or(Path::new(".")))
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|e| e.to_string())?;
  // SAFETY: the click was ours; what it started may take the foreground.
  let _ = unsafe { AllowSetForegroundWindow(started.id()) };
  Ok(())
}

/// The window in front among those of `app`. Told by its title *and* its
/// program: a web page may have any title.
fn window_of(app: App, program: &Path) -> Option<HWND> {
  struct Search<'a> {
    title: &'a str,
    program: &'a Path,
    found: Option<HWND>,
  }
  extern "system" fn each(window: HWND, to: LPARAM) -> BOOL {
    // SAFETY: the pointer given to `EnumWindows` below, which is waiting.
    let search = unsafe { &mut *(to.0 as *mut Search) };
    let mut text = [0u16; 512];
    // SAFETY: the system keeps titles itself: no other program is asked.
    let (shown, n) = unsafe {
      (
        IsWindowVisible(window).as_bool(),
        GetWindowTextW(window, &mut text),
      )
    };
    let title = String::from_utf16_lossy(&text[..n.max(0) as usize]);
    if shown && title.ends_with(search.title) && is_run_by(window, search.program) {
      search.found = Some(window);
    }
    BOOL::from(search.found.is_none())
  }
  let mut search = Search {
    title: app.title(),
    program,
    found: None,
  };
  // SAFETY: `search` outlives the call. Stopping early reports an error.
  let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut search as isize)) };
  search.found
}

fn is_run_by(window: HWND, program: &Path) -> bool {
  let mut id = 0;
  let mut path = vec![0u16; 1024];
  let mut len = path.len() as u32;
  // SAFETY: the buffer goes with its length; the handle is closed once.
  unsafe {
    GetWindowThreadProcessId(window, Some(&raw mut id));
    let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else {
      return false;
    };
    let read = QueryFullProcessImageNameW(
      process,
      PROCESS_NAME_WIN32,
      PWSTR(path.as_mut_ptr()),
      &raw mut len,
    );
    let _ = CloseHandle(process);
    if read.is_err() {
      return false;
    }
  }
  String::from_utf16_lossy(&path[..len as usize]).eq_ignore_ascii_case(&program.to_string_lossy())
}

/// Whether Windows starts us when the user signs in.
pub fn startup() -> bool {
  let mut command = vec![0u16; 2048];
  let mut len = (command.len() * 2) as u32;
  // SAFETY: the buffer goes with its length in bytes.
  let read = unsafe {
    RegGetValueW(
      HKEY_CURRENT_USER,
      RUN,
      NAME,
      RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
      None,
      Some(command.as_mut_ptr().cast()),
      Some(&raw mut len),
    )
  };
  if read.is_err() {
    return false;
  }
  let command = String::from_utf16_lossy(&command[..len as usize / 2]);
  super::starts(&command, &ours().to_string_lossy()) && !switched_off()
}

/// Whether the user turned the entry off in Windows itself.
fn switched_off() -> bool {
  let mut switch = [0u8; 12];
  let mut len = switch.len() as u32;
  // SAFETY: the buffer goes with its length.
  let read = unsafe {
    RegGetValueW(
      HKEY_CURRENT_USER,
      APPROVED,
      NAME,
      RRF_RT_REG_BINARY,
      None,
      Some(switch.as_mut_ptr().cast()),
      Some(&raw mut len),
    )
  };
  read.is_ok() && switch[0] & 1 == 1
}

/// Adds our own entry to the programs this user starts with, or takes it out.
pub fn set_startup(on: bool) -> Result<(), String> {
  // Either way the old switch goes: it belongs to an entry that is no more.
  // SAFETY: one value of our own name.
  unsafe {
    let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
  }
  if !on {
    // SAFETY: as above.
    let gone = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
    if gone == ERROR_FILE_NOT_FOUND {
      return Ok(());
    }
    return gone.ok().map_err(|e| e.message());
  }
  let command = format!("\"{}\" {}", ours().display(), super::AT_STARTUP);
  let command = HSTRING::from(command);
  // With the zero that ends it, in bytes.
  let len = (command.len() as u32 + 1) * 2;
  // SAFETY: the text is as long as said.
  unsafe {
    RegSetKeyValueW(
      HKEY_CURRENT_USER,
      RUN,
      NAME,
      REG_SZ.0,
      Some(command.as_ptr().cast()),
      len,
    )
  }
  .ok()
  .map_err(|e| e.message())
}
