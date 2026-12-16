//! What a click does to windows and programs. None of it waits for the
//! window it is about, but starting a program may take its time.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
  VIRTUAL_KEY, VK_A, VK_LWIN, VK_N,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
  EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
  PostMessageW, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
  SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindowAsync, WM_CLOSE,
  WS_EX_NOACTIVATE, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use super::hwnd;
use crate::sys::Panel;

/// A click on the bar leaves the focus where it is. On its own thread.
pub fn keep_out_of_focus(id: isize) {
  // SAFETY: a style of our own window.
  unsafe {
    let now = GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd(id), GWL_EXSTYLE, now | WS_EX_NOACTIVATE.0 as isize);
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

pub fn forward(id: isize) {
  // SAFETY: asks for it; a window that is gone is an error we ignore.
  unsafe {
    if IsIconic(hwnd(id)).as_bool() {
      let _ = ShowWindowAsync(hwnd(id), SW_RESTORE);
    }
    let _ = SetForegroundWindow(hwnd(id));
  }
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

/// Starts an app: one from the Store by its id, others by their program.
///
/// # Errors
/// In words for the user.
pub fn launch(app: &str, program: &str) -> Result<(), String> {
  let from_store = app.contains('!');
  let what = if from_store {
    HSTRING::from(format!(r"shell:AppsFolder\{app}"))
  } else {
    HSTRING::from(program)
  };
  let folder = program.rsplit_once('\\').map_or("", |(folder, _)| folder);
  let folder = HSTRING::from(if from_store { "" } else { folder });
  icons::prepare();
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
  let with = match panel {
    Panel::Start => None,
    Panel::QuickSettings => Some(VK_A),
    Panel::Notifications => Some(VK_N),
  };
  let down = [Some(VK_LWIN), with].into_iter().flatten();
  let up = [with, Some(VK_LWIN)].into_iter().flatten();
  let keys: Vec<INPUT> = down
    .map(|k| key(k, KEYBD_EVENT_FLAGS(0)))
    .chain(up.map(|k| key(k, KEYEVENTF_KEYUP)))
    .collect();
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
        ..KEYBDINPUT::default()
      },
    },
  }
}
