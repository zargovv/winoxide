mod summon;

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
  CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HWND, LPARAM, LRESULT,
  WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
  HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
  RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
  CreateMutexW, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
  PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
  ASFW_ANY, AllowSetForegroundWindow, CREATESTRUCTW, CreateWindowExW, DefWindowProcW,
  DispatchMessageW, FindWindowExW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HWND_MESSAGE,
  MSG, RegisterClassW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetWindowLongPtrW, WINDOW_EX_STYLE,
  WINDOW_STYLE, WM_COPYDATA, WM_NCCREATE, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, w};

pub use summon::Summon;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where Windows' own switch for the entry is (Settings, Task Manager).
const APPROVED: PCWSTR =
  w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("Winoxide");

/// The run that is there may be busy starting itself.
const PATIENCE: Duration = Duration::from_secs(5);
/// Marks our messages, so that a stray one isn't read.
const WISH: usize = 0x57_49_53_48;

/// Set for checks: a run apart from the one in use, under this name.
fn apart() -> Option<String> {
  std::env::var("WINOXIDE_APART").ok()
}

/// Whether this is the only run. If not, the other one is given `wish`, and
/// calls its `again` with it.
pub fn claim_single_run(
  wish: Option<&[OsString]>,
  again: impl Fn(Vec<OsString>) + Send + 'static,
) -> bool {
  let name = format!("Winoxide{}", apart().unwrap_or_default());
  let mutex = HSTRING::from(format!(r"Local\{name}"));
  // SAFETY: the mutex is deliberately kept for the life of the process.
  let claimed = unsafe { CreateMutexW(None, false, &mutex) };
  // SAFETY: reads what the call above left.
  let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
  if claimed.is_err() || !taken {
    let heard = std::thread::Builder::new()
      .name("wishes".into())
      .spawn(move || listen(&name, Box::new(again)));
    if let Err(e) = heard {
      eprintln!("a second start won't be heard: {e}");
    }
    return true;
  }
  if let Some(wish) = wish {
    tell(&name, wish);
  }
  false
}

/// Arguments as one text: none can hold a zero.
fn pack(args: &[OsString]) -> Vec<u16> {
  let mut out = Vec::new();
  for arg in args {
    out.extend(arg.encode_wide());
    out.push(0);
  }
  out
}

fn unpack(text: &[u16]) -> Vec<OsString> {
  let args = text.split_inclusive(|u| *u == 0);
  args
    .map(|a| OsString::from_wide(a.strip_suffix(&[0]).unwrap_or(a)))
    .collect()
}

fn tell(class: &str, wish: &[OsString]) {
  let class = HSTRING::from(class);
  let began = Instant::now();
  let window = loop {
    // SAFETY: looks for a window by its class.
    let found = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, &class, PCWSTR::null()) };
    match found {
      Ok(window) => break window,
      Err(_) if began.elapsed() > PATIENCE => return,
      Err(_) => std::thread::sleep(Duration::from_millis(50)),
    }
  };
  let text = pack(wish);
  let data = COPYDATASTRUCT {
    dwData: WISH,
    cbData: size_of_val(text.as_slice()) as u32,
    lpData: text.as_ptr().cast_mut().cast(),
  };
  // SAFETY: lets the other run come forward in our place, then hands it the
  // text, which outlives the call.
  unsafe {
    let _ = AllowSetForegroundWindow(ASFW_ANY);
    SendMessageTimeoutW(
      window,
      WM_COPYDATA,
      WPARAM(0),
      LPARAM(&raw const data as isize),
      SMTO_ABORTIFHUNG,
      2000,
      None,
    );
  }
}

type Again = Box<dyn Fn(Vec<OsString>)>;

/// Waits for the wishes of later starts, on a window nobody sees.
fn listen(class: &str, again: Again) {
  let class = HSTRING::from(class);
  let again = Box::into_raw(Box::new(again));
  // SAFETY: our own class, window and message loop, all on this thread;
  // `again` stays for the life of the process.
  unsafe {
    let module = GetModuleHandleW(None).unwrap_or_default().into();
    RegisterClassW(&WNDCLASSW {
      lpfnWndProc: Some(hear),
      hInstance: module,
      lpszClassName: PCWSTR(class.as_ptr()),
      ..WNDCLASSW::default()
    });
    let made = CreateWindowExW(
      WINDOW_EX_STYLE::default(),
      &class,
      PCWSTR::null(),
      WINDOW_STYLE::default(),
      0,
      0,
      0,
      0,
      Some(HWND_MESSAGE),
      None,
      Some(module),
      Some(again.cast_const().cast()),
    );
    if let Err(e) = made {
      eprintln!("a second start won't be heard: {e}");
      return;
    }
    let mut message = MSG::default();
    while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
      DispatchMessageW(&raw const message);
    }
  }
}

unsafe extern "system" fn hear(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  // SAFETY: the system's promises about each message; what is kept with the
  // window is the `Again` given when it was made.
  unsafe {
    if message == WM_NCCREATE {
      let made = &*(lp.0 as *const CREATESTRUCTW);
      SetWindowLongPtrW(window, GWLP_USERDATA, made.lpCreateParams as isize);
    }
    if message == WM_COPYDATA {
      let data = &*(lp.0 as *const COPYDATASTRUCT);
      let again = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Again;
      if data.dwData == WISH && !again.is_null() {
        let len = data.cbData as usize / 2;
        // Copied byte by byte: nothing says how the text is aligned.
        let mut text = vec![0u16; len];
        if len > 0 {
          let to = text.as_mut_ptr().cast::<u8>();
          std::ptr::copy_nonoverlapping(data.lpData.cast::<u8>(), to, len * 2);
        }
        (*again)(unpack(&text));
        return LRESULT(1);
      }
    }
    DefWindowProcW(window, message, wp, lp)
  }
}

/// Starts this program again, as something else.
pub fn start_ourselves(args: &[&str]) -> std::io::Result<()> {
  Command::new(std::env::current_exe()?)
    .args(args)
    // A script is played once.
    .env_remove("WINOXIDE_DEMO")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()
    .map(|_| ())
}

/// Waits until a process has ended, and says how. None if it can't be told.
pub fn wait_for(process: u32) -> Option<u32> {
  // SAFETY: the handle is opened and closed here.
  unsafe {
    let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    let process = OpenProcess(access, false, process).ok()?;
    let mut code = 0;
    let ended = WaitForSingleObject(process, INFINITE) == WAIT_OBJECT_0
      && GetExitCodeProcess(process, &raw mut code).is_ok();
    let _ = CloseHandle(process);
    ended.then_some(code)
  }
}

fn ours() -> PathBuf {
  std::env::current_exe().unwrap_or_default()
}

/// What our entry in the `Run` key says, if there is one.
fn entry() -> Option<String> {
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
  read.ok().ok()?;
  let text = String::from_utf16_lossy(&command[..len as usize / 2]);
  Some(text.trim_end_matches('\0').to_string())
}

/// Whether Windows starts us when the user signs in.
pub fn startup() -> bool {
  entry().is_some_and(|c| super::starts(&c, &ours().to_string_lossy())) && !switched_off()
}

/// Winoxide used to be a launcher with another file name. If that was to
/// start with Windows, from this same folder, we do instead. Windows' own
/// switch for the entry stays as it is.
pub fn carry_startup_over() {
  let ours = ours();
  if entry().is_some_and(|c| super::starts_the_old_launcher(&c, &ours.to_string_lossy()))
    && let Err(e) = write_entry()
  {
    eprintln!("still starts the old launcher with Windows: {e}");
  }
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
  write_entry()
}

fn write_entry() -> Result<(), String> {
  let command = format!("\"{}\" {}", ours().display(), crate::wish::AT_STARTUP);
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

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn what_is_handed_on_arrives_as_it_was() {
    for args in [vec![], vec!["--open", "explorer", r"C:\a b\é"], vec![""]] {
      let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
      assert_eq!(unpack(&pack(&args)), args);
    }
  }
}
