//! The keyboard's layout: which there are, which one the window in front is
//! typed in with, and changing it. Each window may have its own.

use windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{
  GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDDISPLAYNAME, LOCALE_SNATIVELANGUAGENAME,
};
use windows::Win32::System::Registry::{
  HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW,
  RegOpenKeyExW,
};
use windows::Win32::UI::Input::Ime::ImmGetDefaultIMEWnd;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
  GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
  WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use super::{hwnd, text};
use crate::sys::{Layout, Layouts, registered, short};

const KEPT_IN: PCWSTR = w!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts");

/// What was found last. The names are only read again when the list changes.
#[derive(Default)]
pub struct Typing {
  ids: Vec<isize>,
  pub now: Layouts,
}

impl Typing {
  /// Looks again. True if it isn't as before. Asks no window anything.
  pub fn look(&mut self) -> bool {
    let before = self.now.clone();
    let ids = all();
    if ids != self.ids {
      self.now.all = ids.iter().map(|id| named(*id)).collect();
      self.now.at = 0;
      self.ids = ids;
    }
    // One of ours in front, or none, has nothing to say.
    if self.ids.len() > 1
      && let Some(at) = in_front().and_then(|id| self.ids.iter().position(|i| *i == id))
    {
      self.now.at = at;
    }
    self.now != before
  }

  pub fn is_a_choice(&self) -> bool {
    self.ids.len() > 1
  }
}

/// A layout's number: only its lower half counts.
fn id(layout: HKL) -> isize {
  layout.0 as isize as i32 as isize
}

fn all() -> Vec<isize> {
  let mut all = [HKL::default(); 64];
  // SAFETY: the list goes with its length.
  let n = unsafe { GetKeyboardLayoutList(Some(&mut all)) };
  all.iter().take(n.max(0) as usize).map(|l| id(*l)).collect()
}

/// The window that gets what is typed, on a thread, or in front of all.
fn focus(thread: u32) -> Option<HWND> {
  let mut info = GUITHREADINFO {
    cbSize: size_of::<GUITHREADINFO>() as u32,
    ..GUITHREADINFO::default()
  };
  // SAFETY: the record has its size. Windows knows it without asking.
  unsafe { GetGUIThreadInfo(thread, &raw mut info) }.ok()?;
  let all = [info.hwndFocus, info.hwndActive];
  all.into_iter().find(|h| !h.is_invalid())
}

fn in_front() -> Option<isize> {
  let window = focus(0)?;
  // SAFETY: asks Windows, not the window.
  unsafe {
    // A console's own thread doesn't know; that of its input window does.
    let input = ImmGetDefaultIMEWnd(window);
    let of = if input.is_invalid() { window } else { input };
    let mut process = 0;
    let thread = GetWindowThreadProcessId(of, Some(&raw mut process));
    if thread == 0 || process == std::process::id() {
      return None;
    }
    Some(id(GetKeyboardLayout(thread))).filter(|id| *id != 0)
  }
}

fn named(layout: isize) -> Layout {
  let language = layout as u32 & 0xFFFF;
  let own = locale(language, LOCALE_SNATIVELANGUAGENAME);
  let mut name = locale(language, LOCALE_SLOCALIZEDDISPLAYNAME);
  if let Some(keys) = registered(layout, by_id).and_then(|k| value(&k, w!("Layout Text"))) {
    name = format!("{name}, {keys}");
  }
  Layout {
    id: layout,
    short: short(&own),
    name,
  }
}

fn locale(language: u32, what: u32) -> String {
  let (mut name, mut said) = ([0u16; 85], [0u16; 128]);
  // SAFETY: each buffer goes with its length, and the name ends with a zero.
  unsafe {
    if LCIDToLocaleName(language, Some(&mut name), 0) == 0 {
      return String::new();
    }
    GetLocaleInfoEx(PCWSTR(name.as_ptr()), what, Some(&mut said));
  }
  text(&said)
}

/// A text of a registered layout.
fn value(layout: &str, what: PCWSTR) -> Option<String> {
  let key = HSTRING::from(format!(
    r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{layout}"
  ));
  let mut out = [0u16; 128];
  let mut len = size_of_val(&out) as u32;
  // SAFETY: the buffer goes with its length in bytes.
  let read = unsafe {
    RegGetValueW(
      HKEY_LOCAL_MACHINE,
      &key,
      what,
      RRF_RT_REG_SZ,
      None,
      Some(out.as_mut_ptr().cast()),
      Some(&raw mut len),
    )
  };
  (read == ERROR_SUCCESS).then(|| text(&out))
}

/// The registered layout with an id of its own, such as Dvorak's.
fn by_id(id: u16) -> Option<String> {
  let is = |name: &String| {
    let own = value(name, w!("Layout Id"));
    own.is_some_and(|own| u16::from_str_radix(&own, 16) == Ok(id))
  };
  let mut root = HKEY::default();
  // SAFETY: opened here and closed below; each name goes with its length.
  unsafe {
    let opened = RegOpenKeyExW(HKEY_LOCAL_MACHINE, KEPT_IN, None, KEY_READ, &raw mut root);
    if opened != ERROR_SUCCESS {
      return None;
    }
    let found = (0..)
      .map_while(|i| {
        let mut name = [0u16; 64];
        let mut len = name.len() as u32;
        let next = RegEnumKeyExW(
          root,
          i,
          Some(PWSTR(name.as_mut_ptr())),
          &raw mut len,
          None,
          None,
          None,
          None,
        );
        (next == ERROR_SUCCESS).then(|| text(&name))
      })
      .find(is);
    let _ = RegCloseKey(root);
    found
  }
}

/// Has a window typed in with another layout, as Windows' own switch does.
///
/// # Errors
/// In words for the user, if Windows doesn't let us.
pub fn type_with(window: isize, layout: isize) -> Result<(), String> {
  // SAFETY: only leaves a message with the one that is typed in.
  let asked = unsafe {
    let thread = GetWindowThreadProcessId(hwnd(window), None);
    let to = focus(thread).unwrap_or(hwnd(window));
    PostMessageW(
      Some(to),
      WM_INPUTLANGCHANGEREQUEST,
      WPARAM(0),
      LPARAM(layout),
    )
  };
  asked.map_err(|_| "The program in front runs as administrator. Win+Space works there.".into())
}
