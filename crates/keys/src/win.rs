//! Windows' names for shortcuts, and whether it would let us have one.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use gpui::Modifiers;
use lithe::Shortcut;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
  HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
  KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
  SendInput, UnregisterHotKey, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
  GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
};

use crate::Heard;

/// A number for the trial that nothing else of ours has.
const TRIAL: i32 = 0x5452;

/// What `RegisterHotKey` takes for a shortcut.
#[must_use]
pub fn chord(shortcut: &Shortcut) -> Option<(HOT_KEY_MODIFIERS, u32)> {
  let chord = shortcut.chords.first()?;
  let Modifiers {
    control,
    alt,
    shift,
    platform,
    ..
  } = chord.mods;
  let held = [
    (control, MOD_CONTROL),
    (alt, MOD_ALT),
    (shift, MOD_SHIFT),
    (platform, MOD_WIN),
  ];
  let mut mods = MOD_NOREPEAT;
  for (_, m) in held.into_iter().filter(|(on, _)| *on) {
    mods |= m;
  }
  Some((mods, u32::from(crate::code(&chord.key)?)))
}

/// Whether nobody has a shortcut, Windows included. Returns at once.
#[must_use]
pub fn is_free(shortcut: &Shortcut) -> bool {
  let Some((mods, key)) = chord(shortcut) else {
    return true;
  };
  // SAFETY: asked for by this thread, and given back at once.
  unsafe {
    let free = RegisterHotKey(None, TRIAL, mods, key).is_ok();
    if free {
      let _ = UnregisterHotKey(None, TRIAL);
    }
    free
  }
}

const HOTKEY: i32 = 1;
/// To the threads: a field started or stopped listening for a shortcut.
const LISTENING: u32 = WM_APP + 1;
/// No keyboard has it, and Windows does nothing with it.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// The threads that hear a shortcut.
static HEARING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn hearing() -> MutexGuard<'static, Vec<u32>> {
  HEARING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hears one shortcut from anywhere, on a thread that sleeps otherwise, for as
/// long as it is there. While a field listens for a new one, that has all keys.
pub struct Hearing {
  thread: Option<JoinHandle<()>>,
  id: u32,
}

impl Hearing {
  /// `heard` is called on that thread; it may not wait.
  ///
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(
    name: &str,
    shortcut: &Shortcut,
    heard: impl Fn(Heard) + Send + 'static,
  ) -> std::io::Result<Self> {
    let (tell, told) = std::sync::mpsc::channel();
    let shortcut = shortcut.clone();
    let thread = std::thread::Builder::new()
      .name(name.into())
      .spawn(move || {
        let mut msg = MSG::default();
        // SAFETY: has Windows make this thread's queue, and says whose it is.
        let id = unsafe {
          let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
          GetCurrentThreadId()
        };
        let _ = tell.send(id);
        serve(&shortcut, &heard);
      })?;
    let id = told
      .recv()
      .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
    hearing().push(id);
    crate::on_listening(|| {
      for id in hearing().iter() {
        post(*id, LISTENING);
      }
    });
    Ok(Self {
      thread: Some(thread),
      id,
    })
  }
}

impl Drop for Hearing {
  fn drop(&mut self) {
    hearing().retain(|id| *id != self.id);
    post(self.id, WM_QUIT);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

fn post(thread: u32, what: u32) {
  // SAFETY: only leaves a message, in a queue that is there.
  unsafe {
    let _ = PostThreadMessageW(thread, what, WPARAM(0), LPARAM(0));
  }
}

fn serve(shortcut: &Shortcut, heard: &impl Fn(Heard)) {
  let take = || {
    let Some((mods, key)) = chord(shortcut) else {
      return;
    };
    // SAFETY: of this thread. There may be none yet.
    let taken = unsafe {
      let _ = UnregisterHotKey(None, HOTKEY);
      !crate::is_listening() && RegisterHotKey(None, HOTKEY, mods, key).is_err()
    };
    if taken {
      heard(Heard::Taken);
    }
  };
  take();
  let mut msg = MSG::default();
  // SAFETY: the queue of this thread. The shortcut goes with it.
  while unsafe { GetMessageW(&raw mut msg, None, 0, 0) }.0 > 0 {
    match msg.message {
      WM_HOTKEY => {
        tap();
        heard(Heard::Pressed);
      }
      LISTENING => take(),
      _ => {}
    }
  }
}

/// A key that isn't one. The program in front saw Alt or the Windows key go
/// down, and not the rest: when it came up alone, its menu would open, or Start.
fn tap() {
  let one = |flags| INPUT {
    r#type: INPUT_KEYBOARD,
    Anonymous: INPUT_0 {
      ki: KEYBDINPUT {
        wVk: NOTHING,
        dwFlags: flags,
        ..KEYBDINPUT::default()
      },
    },
  };
  let both = [one(KEYBD_EVENT_FLAGS(0)), one(KEYEVENTF_KEYUP)];
  // SAFETY: the list goes with the size of its parts.
  unsafe {
    SendInput(&both, size_of::<INPUT>() as i32);
  }
}

#[cfg(test)]
mod tests {
  use std::sync::mpsc::channel;
  use std::time::Duration;

  use super::*;

  /// No keyboard has F23, so nobody misses it meanwhile.
  #[test]
  fn who_comes_second_is_told() {
    let keys = Shortcut::parse("ctrl-alt-shift-f23");
    let (tell, told) = channel();
    let start = |name| {
      let tell = tell.clone();
      Hearing::start(name, &keys, move |heard| {
        let _ = tell.send(heard);
      })
      .expect("a thread can be had")
    };
    let wait = Duration::from_millis(300);
    let first = start("first");
    assert!(told.recv_timeout(wait).is_err(), "it is free");
    let second = start("second");
    assert_eq!(told.recv_timeout(wait), Ok(Heard::Taken));
    drop(second);
    drop(first);
    assert!(is_free(&keys), "given back");
  }
}
