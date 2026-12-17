//! Hears the shortcut that opens our Task Manager, for as long as it is
//! there. Nothing is set in Windows: gone, for whatever reason, the shortcut
//! opens Windows' own again.
//!
//! Most shortcuts Windows gives to whoever asks (`RegisterHotKey`). Its own
//! Ctrl+Shift+Esc it doesn't, so only for that one is there a hook on the
//! keyboard. It keeps nothing but that press. With the window of an
//! administrator's program in front, Windows doesn't tell us of keys. Then its
//! own opens.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use gpui::{Keystroke, Modifiers};
use lithe::Shortcut;
use plugin::Home;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
  GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
  MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, SendInput, UnregisterHotKey, VIRTUAL_KEY,
  VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CallNextHookEx, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
  PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY,
  WM_KEYUP, WM_QUIT, WM_SYSKEYUP,
};

use crate::summon::{Does, OWED, Press};

/// No keyboard has it, and Windows does nothing with it.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const HOTKEY: i32 = 1;
/// To the thread: a field started or stopped listening for a shortcut.
const LISTENING: u32 = WM_APP + 1;

/// The thread that listens, or 0.
static THREAD: AtomicU32 = AtomicU32::new(0);

struct Ear {
  app: &'static str,
  home: Arc<dyn Home>,
  press: Press,
  /// Windows tells of [`NOTHING`] with Ctrl and Shift, and lets us come in
  /// front with that.
  hotkey: bool,
}

impl Ear {
  fn open(&self) {
    self.home.open(self.app, false);
  }
}

thread_local! {
  static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}

pub struct Summon {
  thread: Option<JoinHandle<()>>,
  id: u32,
}

impl Summon {
  /// Opens `app` whenever `shortcut` is pressed.
  ///
  /// # Errors
  /// If there can be no thread for it, or Windows doesn't let us listen.
  pub fn start(
    app: &'static str,
    shortcut: &Shortcut,
    home: Arc<dyn Home>,
  ) -> std::io::Result<Self> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ear = Ear {
      app,
      home,
      press: Press::default(),
      hotkey: false,
    };
    let windows_own = *shortcut == Shortcut::parse(tasks::USUAL);
    let shortcut = shortcut.clone();
    // A thread for itself: with the hook, Windows waits for its answer with
    // every key that is pressed anywhere.
    let thread = std::thread::Builder::new()
      .name("summon".into())
      .spawn(move || {
        let mut msg = MSG::default();
        // SAFETY: about this thread only: it is heard while all else is busy,
        // or Windows goes on without its answer. Then has Windows make its
        // queue.
        unsafe {
          let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
          let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
        }
        EAR.set(Some(ear));
        if windows_own {
          hook(&tx);
        } else {
          register(&shortcut, &tx);
        }
        EAR.set(None);
      })?;
    let id = rx.recv().ok().flatten();
    let id = id.ok_or(std::io::ErrorKind::PermissionDenied)?;
    THREAD.store(id, Ordering::SeqCst);
    keys::on_listening(|| tell(THREAD.load(Ordering::SeqCst), LISTENING));
    Ok(Self {
      thread: Some(thread),
      id,
    })
  }
}

impl Drop for Summon {
  fn drop(&mut self) {
    THREAD.store(0, Ordering::SeqCst);
    tell(self.id, WM_QUIT);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

fn tell(thread: u32, what: u32) {
  if thread != 0 {
    // SAFETY: only leaves a message. It has a queue, or we wouldn't have its
    // id.
    unsafe {
      let _ = PostThreadMessageW(thread, what, WPARAM(0), LPARAM(0));
    }
  }
}

type Ready = std::sync::mpsc::Sender<Option<u32>>;

/// Sleeps until the thread is to end, and calls `on` with every message.
fn attend(on: impl Fn(u32)) {
  let mut msg = MSG::default();
  // SAFETY: this thread's own queue.
  while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
    on(msg.message);
  }
}

fn open() {
  EAR.with_borrow(|e| {
    if let Some(e) = e {
      e.open();
    }
  });
}

/// A shortcut Windows gives away. While a field listens, it is the field's.
fn register(shortcut: &Shortcut, ready: &Ready) {
  // SAFETY: of this thread, which gives it back below.
  let take = || unsafe {
    keys::chord(shortcut).is_some_and(|(mods, key)| RegisterHotKey(None, HOTKEY, mods, key).is_ok())
  };
  let leave = || unsafe {
    let _ = UnregisterHotKey(None, HOTKEY);
  };
  if !take() {
    let _ = ready.send(None);
    return;
  }
  if keys::is_listening() {
    leave();
  }
  // SAFETY: a plain query.
  let _ = ready.send(Some(unsafe { GetCurrentThreadId() }));
  attend(|message| match message {
    WM_HOTKEY => open(),
    LISTENING => {
      leave();
      if !keys::is_listening() {
        take();
      }
    }
    _ => {}
  });
  leave();
}

/// Windows' own Ctrl+Shift+Esc.
fn hook(ready: &Ready) {
  let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
  // SAFETY: a hook and a hotkey of this thread, both gone below.
  let (hook, hotkey) = unsafe {
    let module = GetModuleHandleW(None).ok().map(Into::into);
    let hotkey = RegisterHotKey(None, HOTKEY, mods, u32::from(NOTHING.0)).is_ok();
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), module, 0);
    let _ = ready.send(hook.is_ok().then(|| GetCurrentThreadId()));
    (hook, hotkey)
  };
  if lithe::platform::env_flag("WINOXIDE_TRACE") {
    eprintln!("summon: hook {}, hotkey {hotkey}", hook.is_ok());
  }
  EAR.with_borrow_mut(|e| {
    if let Some(e) = e {
      e.hotkey = hotkey;
    }
  });
  if hook.is_ok() {
    attend(|message| {
      if message == WM_HOTKEY {
        open();
      }
    });
  }
  // SAFETY: as above.
  unsafe {
    let _ = hook.map(|h: HHOOK| UnhookWindowsHookEx(h));
    if hotkey {
      let _ = UnregisterHotKey(None, HOTKEY);
    }
  }
}

/// Ctrl and Shift are down, and no other that would make it another shortcut.
fn whole() -> bool {
  // SAFETY: a plain query.
  let down = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
  down(VK_CONTROL) && down(VK_SHIFT) && ![VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down)
}

/// Whether the shortcut may be ours right now.
fn ours() -> bool {
  keys::is_listening() || OWED.ask(Instant::now())
}

unsafe extern "system" fn heard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if code >= 0 {
    // SAFETY: Windows hands over a whole structure for the call's time.
    let key = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) }.vkCode;
    if key == u32::from(VK_ESCAPE.0) {
      let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
      let does = EAR.with(|e| {
        let mut e = e.try_borrow_mut().ok()?;
        let press = &mut e.as_mut()?.press;
        Some(if up {
          press.up()
        } else {
          press.down(Instant::now(), whole(), ours)
        })
      });
      if does == Some(Does::Open) {
        pressed();
      }
      if matches!(does, Some(Does::Open | Does::Keep)) {
        return LRESULT(1);
      }
    }
  }
  // SAFETY: the others get it as it came.
  unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn pressed() {
  if keys::is_listening() {
    let modifiers = Modifiers {
      control: true,
      shift: true,
      ..Modifiers::default()
    };
    return keys::feed(&Keystroke {
      modifiers,
      key: "escape".into(),
      key_char: None,
    });
  }
  let hotkey = EAR.with_borrow(|e| e.as_ref().is_some_and(|e| e.hotkey));
  // Windows lets only who was pressed for come in front: have it press a
  // hotkey of ours. It also makes Ctrl and Shift a shortcut, rather than the
  // two keys that may switch the keyboard's language.
  if !(instead() && hotkey) {
    open();
  }
}

fn instead() -> bool {
  let one = |flags: KEYBD_EVENT_FLAGS| INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: NOTHING,
        dwFlags: flags,
        ..KEYBDINPUT::default()
      },
    },
  };
  let all = [one(KEYBD_EVENT_FLAGS(0)), one(KEYEVENTF_KEYUP)];
  // SAFETY: the list goes with the size of its parts.
  let sent = unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
  sent as usize == all.len()
}
