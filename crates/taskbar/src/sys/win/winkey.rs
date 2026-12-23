//! The Windows key opens our Start: only pressed by itself, and only while
//! this is there and asked to. With a number it is for the apps on our bar,
//! where Windows would count those on its own, which isn't seen. Every other
//! shortcut with it stays as it is, and nothing in Windows is set: gone, for
//! whatever reason, all of it is Windows' again.
//!
//! With the window of an administrator's program in front, Windows doesn't
//! tell us of keys. Then its own Start opens.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use async_channel::Sender as Events;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
  KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
  RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_LWIN,
  VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
  SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYUP, WM_QUIT,
  WM_SYSKEYUP,
};

use super::act::OURS;
use crate::lone::{Digit, Digits, Lone, Others};
use crate::sys::Event;

/// No keyboard has it, and Windows does nothing with it.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const HOTKEYS: [(i32, HOT_KEY_MODIFIERS); 2] = [
  (1, MOD_WIN),
  (2, HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_SHIFT.0)),
];

/// A press is for us now: by itself, and with a number.
static ASKED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

struct Ear {
  lone: Lone,
  digits: Digits,
  events: Events<Event>,
  /// Windows tells of [`NOTHING`] with the Windows key, and lets us come in
  /// front with that.
  hotkey: bool,
  /// What was pressed, while that is on its way.
  due: Option<Event>,
}

thread_local! {
  static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}

/// Listens for as long as it is there.
pub struct WinKey {
  thread: Option<JoinHandle<()>>,
  id: u32,
}

impl WinKey {
  /// # Errors
  /// If there can be no thread for it, or Windows doesn't let us listen.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (tx, rx) = std::sync::mpsc::channel();
    // A thread for itself: Windows waits for its answer with every key that is
    // pressed anywhere.
    let thread = std::thread::Builder::new()
      .name("taskbar-key".into())
      .spawn(move || serve(events, &tx))?;
    let id = rx.recv().ok().flatten();
    Ok(Self {
      id: id.ok_or(std::io::ErrorKind::PermissionDenied)?,
      thread: Some(thread),
    })
  }

  /// Whether presses are for us now: by itself, and with a number.
  pub fn ask(start: bool, digits: bool) {
    for (asked, on) in ASKED.iter().zip([start, digits]) {
      asked.store(on, Ordering::Relaxed);
    }
  }
}

impl Drop for WinKey {
  fn drop(&mut self) {
    // SAFETY: asks our own thread to end. It has a queue, or we wouldn't have
    // its id.
    unsafe {
      let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

fn serve(events: Events<Event>, ready: &std::sync::mpsc::Sender<Option<u32>>) {
  // SAFETY: a hook and a hotkey of this thread, both gone below.
  unsafe {
    let mut msg = MSG::default();
    super::hurry();
    // Has Windows make the queue.
    let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
    let hotkeys = HOTKEYS.map(|(id, with)| {
      RegisterHotKey(None, id, with | MOD_NOREPEAT, u32::from(NOTHING.0)).is_ok()
    });
    EAR.set(Some(Ear {
      lone: Lone::default(),
      digits: Digits::default(),
      events,
      hotkey: hotkeys == [true; 2],
      due: None,
    }));
    let module = GetModuleHandleW(None).ok().map(Into::into);
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), module, 0);
    let _ = ready.send(hook.is_ok().then(|| GetCurrentThreadId()));
    if let Ok(hook) = hook {
      while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_HOTKEY {
          EAR.with_borrow_mut(|e| {
            if let Some(e) = e
              && let Some(due) = e.due.take()
            {
              let _ = e.events.try_send(due);
            }
          });
        }
      }
      let _ = UnhookWindowsHookEx(hook);
    }
    for ((id, _), there) in HOTKEYS.into_iter().zip(hotkeys) {
      if there {
        let _ = UnregisterHotKey(None, id);
      }
    }
    EAR.set(None);
  }
}

/// Until the key that is told of now.
fn held(key: u16) -> bool {
  // SAFETY: a plain query.
  unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

fn others() -> Others {
  // SAFETY: plain queries. All are asked: that clears what was.
  let state = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) };
  let keys = [VK_CONTROL, VK_MENU, VK_SHIFT].map(state);
  let buttons = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].map(state);
  Others {
    down: keys.iter().chain(&buttons).any(|s| *s < 0),
    pressed: buttons.iter().any(|s| *s & 1 != 0),
  }
}

/// The Windows key is down with nothing or Shift, as for a number. Whether
/// Shift is.
fn with() -> Option<bool> {
  let down = |key: VIRTUAL_KEY| held(key.0);
  let windows = down(VK_LWIN) || down(VK_RWIN);
  (windows && !down(VK_CONTROL) && !down(VK_MENU)).then(|| down(VK_SHIFT))
}

/// Another key is pressed with the Windows key: it was a shortcut then, and
/// opens nothing when it comes up. Which it does here at once, if it is told.
fn instead(up: Option<u16>) -> bool {
  let one = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: key,
        dwFlags: flags,
        dwExtraInfo: OURS,
        ..KEYBDINPUT::default()
      },
    },
  };
  let mut all = vec![
    one(NOTHING, KEYBD_EVENT_FLAGS(0)),
    one(NOTHING, KEYEVENTF_KEYUP),
  ];
  all.extend(up.map(|key| one(VIRTUAL_KEY(key), KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY)));
  // SAFETY: the list goes with the size of its parts.
  let sent = unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
  sent as usize == all.len()
}

unsafe extern "system" fn heard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if code >= 0 {
    // SAFETY: Windows hands over a whole structure for the call's time.
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
    let key = k.vkCode as u16;
    let [start, digits] = [&ASKED[0], &ASKED[1]].map(|a| a.load(Ordering::Relaxed));
    // What was sent by ourselves isn't the user's.
    let (alone, digit) = EAR.with(|e| {
      let e = e.try_borrow_mut().ok().filter(|_| k.dwExtraInfo != OURS);
      let Some(mut e) = e else {
        return (false, Digit::No);
      };
      e.as_mut().map_or((false, Digit::No), |e| {
        let alone = e.lone.key(key, up, held, others);
        let with = || with().filter(|_| digits);
        (alone, e.digits.key(key, up, k.time, with))
      })
    });
    let kept = match digit {
      Digit::No => alone && start && taken(Event::Start, Some(key)),
      Digit::Ours => true,
      Digit::Press(at, shift) => taken(Event::Digit(at, shift), None),
    };
    if kept {
      return LRESULT(1);
    }
  }
  // SAFETY: the others get it as it came.
  unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Does what is ours, unless Windows can't be kept from doing its own: never
/// both.
fn taken(what: Event, up: Option<u16>) -> bool {
  // Before it is sent: the answer may be there at once.
  EAR.with_borrow_mut(|e| {
    if let Some(e) = e {
      e.due = Some(what);
    }
  });
  let sent = instead(up);
  EAR.with_borrow_mut(|e| {
    let Some(e) = e else { return };
    if !sent {
      e.due = None;
    } else if !e.hotkey
      && let Some(due) = e.due.take()
    {
      let _ = e.events.try_send(due);
    }
  });
  sent
}
