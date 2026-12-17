//! The Windows key opens our Start: only pressed by itself, and only while
//! this is there and asked to. Every shortcut with it stays as it is, and
//! nothing in Windows is set: gone, for whatever reason, the key opens
//! Windows' own again.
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
  GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
  KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOD_NOREPEAT, MOD_WIN, RegisterHotKey, SendInput,
  UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
  SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYUP, WM_QUIT,
  WM_SYSKEYUP,
};

use super::act::OURS;
use crate::lone::{Lone, Others};
use crate::sys::Event;

/// No keyboard has it, and Windows does nothing with it.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const HOTKEY: i32 = 1;

/// A press is for us now.
static ASKED: AtomicBool = AtomicBool::new(false);

struct Ear {
  lone: Lone,
  events: Events<Event>,
  /// Windows tells of [`NOTHING`] with the Windows key, and lets us come in
  /// front with that.
  hotkey: bool,
  /// It was pressed by itself, and that is on its way.
  due: bool,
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

  /// Whether presses are for us now.
  pub fn ask(on: bool) {
    ASKED.store(on, Ordering::Relaxed);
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
    let hotkey = RegisterHotKey(None, HOTKEY, MOD_WIN | MOD_NOREPEAT, u32::from(NOTHING.0));
    EAR.set(Some(Ear {
      lone: Lone::default(),
      events,
      hotkey: hotkey.is_ok(),
      due: false,
    }));
    let module = GetModuleHandleW(None).ok().map(Into::into);
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), module, 0);
    let _ = ready.send(hook.is_ok().then(|| GetCurrentThreadId()));
    if let Ok(hook) = hook {
      while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_HOTKEY {
          EAR.with_borrow_mut(|e| {
            if let Some(e) = e
              && std::mem::take(&mut e.due)
            {
              let _ = e.events.try_send(Event::Start);
            }
          });
        }
      }
      let _ = UnhookWindowsHookEx(hook);
    }
    if hotkey.is_ok() {
      let _ = UnregisterHotKey(None, HOTKEY);
    }
    EAR.set(None);
  }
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

/// The key comes up for Windows as well, but with another pressed before: it
/// was a shortcut then, and opens nothing.
fn instead(key: u16) -> bool {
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
  let all = [
    one(NOTHING, KEYBD_EVENT_FLAGS(0)),
    one(NOTHING, KEYEVENTF_KEYUP),
    one(VIRTUAL_KEY(key), KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
  ];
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
    // What was sent by ourselves isn't the user's.
    let alone = k.dwExtraInfo != OURS
      && EAR.with(|e| {
        let Ok(mut e) = e.try_borrow_mut() else {
          return false;
        };
        e.as_mut().is_some_and(|e| e.lone.key(key, up, others))
      });
    if alone && ASKED.load(Ordering::Relaxed) && taken(key) {
      return LRESULT(1);
    }
  }
  // SAFETY: the others get it as it came.
  unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Opens ours, unless Windows can't be kept from opening its own: never both.
fn taken(key: u16) -> bool {
  // Before it is sent: the answer may be there at once.
  EAR.with_borrow_mut(|e| {
    if let Some(e) = e {
      e.due = e.hotkey;
    }
  });
  let sent = instead(key);
  EAR.with_borrow_mut(|e| {
    let Some(e) = e else { return };
    if !sent {
      e.due = false;
    } else if !e.hotkey {
      let _ = e.events.try_send(Event::Start);
    }
  });
  sent
}
