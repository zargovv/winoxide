//! What a click does to windows and programs. None of it waits for the
//! window it is about, but starting a program may take its time.

use lithe::platform::desktop;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
  VIRTUAL_KEY, VK_A, VK_K, VK_L, VK_LCONTROL, VK_LWIN, VK_N, VK_P, VK_V,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
  EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
  LWA_ALPHA, PostMessageW, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE,
  SWP_NOSIZE, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
  ShowWindowAsync, WM_CLOSE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use super::hwnd;
use crate::apps::goes_by_id;
use crate::sys::Panel;

/// A click on the bar leaves the focus where it is. On its own thread.
pub fn keep_out_of_focus(id: isize) {
  // SAFETY: a style of our own window.
  unsafe {
    let now = GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd(id), GWL_EXSTYLE, now | WS_EX_NOACTIVATE.0 as isize);
  }
}

/// From now on clicks go to what is behind it. On its own thread.
pub fn let_through(id: isize) {
  // SAFETY: a style of our own window.
  unsafe {
    let now = GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE);
    let through = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
    SetWindowLongPtrW(hwnd(id), GWL_EXSTYLE, now | through);
    // Only with these is it still drawn.
    let _ = SetLayeredWindowAttributes(hwnd(id), COLORREF(0), 255, LWA_ALPHA);
  }
}

/// Puts a new bar under what else of ours is on top: it may have been switched
/// on from a menu that is still open.
pub fn under_ours(id: isize, bars: &[isize]) {
  unsafe extern "system" fn each(h: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the `Vec` below, alive for the whole enumeration.
    unsafe { &mut *(data.0 as *mut Vec<HWND>) }.push(h);
    BOOL(1)
  }
  let mut all: Vec<HWND> = Vec::new();
  // SAFETY: the callback only adds to `all`; the rest asks about windows and
  // changes the order of one of our own.
  unsafe {
    let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
    // The frontmost first, so the last one is the lowest.
    let lowest = all.into_iter().rfind(|h| {
      let (at, mut process) = (h.0 as isize, 0);
      GetWindowThreadProcessId(*h, Some(&raw mut process));
      let top = GetWindowLongPtrW(*h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
      let ours = process == std::process::id() && at != id && !bars.contains(&at);
      ours && top && IsWindowVisible(*h).as_bool()
    });
    if lowest.is_some() {
      let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
      let _ = SetWindowPos(hwnd(id), lowest, 0, 0, 0, 0, keep);
    }
  }
}

pub fn forward(id: isize) -> bool {
  // SAFETY: asks for it; a window that is gone is an error we ignore.
  unsafe {
    if IsIconic(hwnd(id)).as_bool() {
      let _ = ShowWindowAsync(hwnd(id), SW_RESTORE);
    }
    if !SetForegroundWindow(hwnd(id)).as_bool() {
      return false;
    }
  }
  desktop::stay_over(id);
  true
}

pub fn minimize(id: isize) {
  // SAFETY: as above.
  unsafe {
    let _ = ShowWindowAsync(hwnd(id), SW_MINIMIZE);
  }
}

/// Asks a window to close, as its own button does: it may ask back.
///
/// # Errors
/// In words for the user, if Windows doesn't let us.
pub fn close(id: isize) -> Result<(), String> {
  // SAFETY: only leaves a message.
  let asked = unsafe { PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
  asked.map_err(|_| "It runs as administrator, so only it can close itself.".into())
}

/// Whether Windows' list of apps has one by this id. The thread must be
/// prepared for the shell.
fn is_listed(app: &str) -> bool {
  let place = HSTRING::from(format!(r"shell:AppsFolder\{app}"));
  // SAFETY: the text lives through the call.
  unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&place, None) }.is_ok()
}

/// Starts an app: by its id where Windows' list has it, which knows how it is
/// meant to be started, others by their program.
///
/// # Errors
/// In words for the user.
pub fn launch(app: &str, program: &str) -> Result<(), String> {
  icons::prepare();
  if app.is_empty() && program.is_empty() {
    return Err("It isn't where it was. It may have been moved or removed.".into());
  }
  let by_id =
    goes_by_id(app, program) && (program.is_empty() || app.contains('!') || is_listed(app));
  let what = if by_id {
    HSTRING::from(format!(r"shell:AppsFolder\{app}"))
  } else {
    HSTRING::from(program)
  };
  let folder = program.rsplit_once('\\').map_or("", |(folder, _)| folder);
  let folder = HSTRING::from(if by_id { "" } else { folder });
  // SAFETY: the texts live through the call.
  let done = unsafe {
    ShellExecuteW(
      None,
      w!("open"),
      &what,
      PCWSTR::null(),
      &folder,
      SW_SHOWNORMAL,
    )
  };
  // A number above 32 means that it went well.
  match done.0 as usize {
    0..=3 => Err("It isn't where it was. It may have been moved or removed.".into()),
    // The user said no to its question.
    5 => Ok(()),
    n if n <= 32 => Err(format!("Windows could not start it (error {n}).")),
    _ => Ok(()),
  }
}

/// Presses the shortcut Windows has for one of its panels.
pub fn open_panel(panel: Panel) {
  press(match panel {
    Panel::Start => &[VK_LWIN],
    Panel::QuickSettings => &[VK_LWIN, VK_A],
    Panel::Notifications => &[VK_LWIN, VK_N],
    Panel::Cast => &[VK_LWIN, VK_K],
    Panel::Project => &[VK_LWIN, VK_P],
    Panel::Captions => &[VK_LWIN, VK_LCONTROL, VK_L],
  });
}

/// Where the user picks what plays the sound. Windows lets no other program do
/// that, but has had a shortcut for it since the second Windows 11.
pub fn pick_output() {
  if build() >= 22621 {
    press(&[VK_LWIN, VK_LCONTROL, VK_V]);
  } else {
    open_page("ms-settings:sound");
  }
}

/// Opens a page of Windows' settings, by its address there.
pub fn open_page(page: &str) {
  icons::prepare();
  let page = HSTRING::from(page);
  // SAFETY: the texts live through the call.
  unsafe {
    let nothing = PCWSTR::null();
    ShellExecuteW(None, w!("open"), &page, nothing, nothing, SW_SHOWNORMAL);
  }
}

/// Which Windows this is.
fn build() -> u32 {
  let mut text = [0u16; 16];
  let mut len = size_of_val(&text) as u32;
  // SAFETY: the buffer goes with its length.
  let read = unsafe {
    RegGetValueW(
      HKEY_LOCAL_MACHINE,
      w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
      w!("CurrentBuildNumber"),
      RRF_RT_REG_SZ,
      None,
      Some(text.as_mut_ptr().cast()),
      Some(&raw mut len),
    )
  };
  let known = read.is_ok().then(|| super::text(&text).parse().ok());
  known.flatten().unwrap_or(0)
}

/// By this we know the keys we press ourselves.
pub(super) const OURS: usize = 0x5758_4B59;

/// Presses these keys together.
fn press(all: &[VIRTUAL_KEY]) {
  let down = all.iter().map(|k| key(*k, KEYBD_EVENT_FLAGS(0)));
  let up = all.iter().rev().map(|k| key(*k, KEYEVENTF_KEYUP));
  let keys: Vec<INPUT> = down.chain(up).collect();
  // SAFETY: whole records, with their size.
  unsafe {
    SendInput(&keys, size_of::<INPUT>() as i32);
  }
}

fn key(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
  INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: key,
        dwFlags: flags,
        dwExtraInfo: OURS,
        ..KEYBDINPUT::default()
      },
    },
  }
}
