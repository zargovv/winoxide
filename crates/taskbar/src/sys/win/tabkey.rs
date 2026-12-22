//! Alt+Tab opens our switcher, for as long as this is there and asked to.
//! Windows holds that shortcut itself and gives it to nobody, so a hook on the
//! keyboard takes it first. Nothing in Windows is set: gone, for whatever
//! reason, Alt+Tab opens Windows' own again. So it does with an administrator's
//! window in front, whose keys Windows doesn't tell us of, and where our window
//! didn't answer the last time.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use async_channel::Sender as Events;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
  KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
  SendInput, UnregisterHotKey, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN,
  VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, KillTimer, LLKHF_ALTDOWN, MSG, PM_NOREMOVE,
  PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx,
  WH_KEYBOARD_LL, WM_HOTKEY, WM_KEYUP, WM_QUIT, WM_SYSKEYUP, WM_TIMER,
};

use super::act::OURS;
use crate::switch::{Heard, Held, Keys, Turn};
use crate::sys::Event;

/// No keyboard has these. With the first, Windows lets us bring a window
/// forward; the other is seen by the app in front, which would open its menu
/// when Alt comes up with nothing pressed meanwhile.
const HOT: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
const OTHER: VIRTUAL_KEY = VIRTUAL_KEY(0x97);
/// Our window has so long to answer, and Windows to tell of [`HOT`].
const ANSWERS: Duration = Duration::from_millis(2000);
const TOLD: u32 = 50;

/// A press is for us now.
static ASKED: AtomicBool = AtomicBool::new(false);
/// Something fills a screen, maybe a game that has it to itself: then our window
/// has to come forward with the first press, not only what is chosen with the
/// last.
static GAME: AtomicBool = AtomicBool::new(false);
/// Each time Alt+Tab is pressed anew has a number. Our window ends one of
/// them, and not the next, which may have begun meanwhile.
static ENDED: AtomicU32 = AtomicU32::new(0);
/// Since when our window hasn't answered.
static OWED: Mutex<Option<Instant>> = Mutex::new(None);

struct Ear {
  keys: Keys,
  time: u32,
  events: Events<Event>,
  hot: bool,
  /// Alt came up, and that is on its way.
  due: bool,
}

impl Ear {
  fn say(&self, turn: Turn) {
    let _ = self.events.try_send(Event::Switch(turn, self.time));
  }
}

thread_local! {
  static EAR: RefCell<Option<Ear>> = const { RefCell::new(None) };
}

/// Listens for as long as it is there.
pub struct TabKey {
  thread: Option<JoinHandle<()>>,
  id: u32,
}

impl TabKey {
  /// # Errors
  /// If there can be no thread for it, or Windows doesn't let us listen.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (tx, rx) = std::sync::mpsc::channel();
    // A thread for itself: Windows waits for its answer with every key that is
    // pressed anywhere.
    let thread = std::thread::Builder::new()
      .name("taskbar-tab".into())
      .spawn(move || serve(events, &tx))?;
    let id = rx.recv().ok().flatten();
    Ok(Self {
      id: id.ok_or(std::io::ErrorKind::PermissionDenied)?,
      thread: Some(thread),
    })
  }

  /// Whether a new press is for us now, and is over what may be a game
  /// that has the screen to itself.
  pub fn ask(on: bool, game: bool) {
    GAME.store(game, Ordering::Relaxed);
    ASKED.store(on, Ordering::Relaxed);
  }

  /// Our window has heard of the last one.
  pub fn answer() {
    *OWED.lock().unwrap_or_else(PoisonError::into_inner) = None;
  }

  /// That one is over, though Alt may still be held.
  pub fn done(time: u32) {
    ENDED.store(time, Ordering::Relaxed);
  }
}

impl Drop for TabKey {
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

/// Alt is down, whoever was told of it.
#[must_use]
pub fn alt_held() -> bool {
  is_down(VK_MENU)
}

fn is_down(key: VIRTUAL_KEY) -> bool {
  // SAFETY: a plain query.
  unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn serve(events: Events<Event>, ready: &std::sync::mpsc::Sender<Option<u32>>) {
  // SAFETY: a hook and hotkeys of this thread, all gone below.
  unsafe {
    let mut msg = MSG::default();
    super::hurry();
    // Has Windows make the queue.
    let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
    let hot = [MOD_ALT, MOD_ALT | MOD_SHIFT].into_iter().zip(1..);
    let hot: Vec<bool> = hot
      .map(|(with, id)| RegisterHotKey(None, id, with | MOD_NOREPEAT, u32::from(HOT.0)).is_ok())
      .collect();
    EAR.set(Some(Ear {
      keys: Keys::default(),
      time: ENDED.load(Ordering::Relaxed),
      events,
      hot: hot.iter().all(|ok| *ok),
      due: false,
    }));
    let module = GetModuleHandleW(None).ok().map(Into::into);
    let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(heard), module, 0);
    let _ = ready.send(hook.is_ok().then(|| GetCurrentThreadId()));
    if let Ok(hook) = hook {
      while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_TIMER {
          let _ = KillTimer(None, msg.wParam.0);
        }
        // Told or not, after a moment it is done anyway.
        if matches!(msg.message, WM_HOTKEY | WM_TIMER) {
          EAR.with_borrow_mut(|e| {
            if let Some(e) = e
              && std::mem::take(&mut e.due)
            {
              e.say(Turn::Take);
            }
          });
        }
      }
      let _ = UnhookWindowsHookEx(hook);
    }
    for (ok, id) in hot.into_iter().zip(1..) {
      if ok {
        let _ = UnregisterHotKey(None, id);
      }
    }
    EAR.set(None);
  }
}

fn one(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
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

fn send(all: &[INPUT]) -> bool {
  // SAFETY: the list goes with the size of its parts.
  let sent = unsafe { SendInput(all, size_of::<INPUT>() as i32) };
  sent as usize == all.len()
}

fn pressed(key: VIRTUAL_KEY) -> [INPUT; 2] {
  [one(key, KEYBD_EVENT_FLAGS(0)), one(key, KEYEVENTF_KEYUP)]
}

/// A new one is for us: it is wanted, and the last one was answered.
fn free() -> bool {
  let owed = *OWED.lock().unwrap_or_else(PoisonError::into_inner);
  ASKED.load(Ordering::Relaxed) && owed.is_none_or(|since| since.elapsed() < ANSWERS)
}

fn taken(ear: &mut Ear, k: &KBDLLHOOKSTRUCT, up: bool) -> Heard {
  // Our window may have ended it.
  let was = ear.keys.open && ENDED.load(Ordering::Relaxed) != ear.time;
  ear.keys.open = was;
  let held = Held {
    alt: k.flags.contains(LLKHF_ALTDOWN),
    shift: is_down(VK_SHIFT),
    other: [VK_CONTROL, VK_LWIN, VK_RWIN].into_iter().any(is_down),
  };
  let heard = ear.keys.key(k.vkCode as u16, up, held, free);
  if ear.keys.open && !was {
    // Alt came up a moment ago, which nobody was told of yet.
    if std::mem::take(&mut ear.due) {
      ear.say(Turn::Take);
    }
    ear.time = ear.time.wrapping_add(1);
  }
  if let Heard::Eat(Some(turn)) = heard {
    let mut owed = OWED.lock().unwrap_or_else(PoisonError::into_inner);
    owed.get_or_insert_with(Instant::now);
    drop(owed);
    ear.say(turn);
  }
  heard
}

unsafe extern "system" fn heard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
  if code >= 0 {
    // SAFETY: Windows hands over a whole structure for the call's time.
    let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
    let up = matches!(wp.0 as u32, WM_KEYUP | WM_SYSKEYUP);
    // What was sent by ourselves isn't the user's.
    let what = (k.dwExtraInfo != OURS)
      .then(|| {
        EAR.with(|e| {
          let mut e = e.try_borrow_mut().ok()?;
          e.as_mut().map(|e| taken(e, k, up))
        })
      })
      .flatten();
    match what {
      Some(Heard::Eat(turn)) => {
        // With each: let go of after Shift, Alt would change the layout.
        if matches!(turn, Some(Turn::Next { .. })) {
          send(&pressed(OTHER));
          if GAME.load(Ordering::Relaxed) {
            send(&pressed(HOT));
          }
        }
        return LRESULT(1);
      }
      Some(Heard::Up) if released(k.vkCode as u16) => return LRESULT(1),
      _ => {}
    }
  }
  // SAFETY: the others get it as it came.
  unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Alt comes up for the others after [`HOT`]: with that, Windows lets us bring
/// a window forward. False if it couldn't be sent.
fn released(alt: u16) -> bool {
  let hot = EAR.with_borrow_mut(|e| {
    let e = e.as_mut()?;
    // Before it is sent: the answer may be there at once.
    e.due = true;
    Some(e.hot)
  });
  let flags = if alt == VK_RMENU.0 {
    KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY
  } else {
    KEYEVENTF_KEYUP
  };
  let [down, up] = pressed(HOT);
  let sent = send(&[down, up, one(VIRTUAL_KEY(alt), flags)]);
  let wait = if hot == Some(true) && sent { TOLD } else { 1 };
  // SAFETY: a timer of this thread, gone with its first message.
  unsafe { SetTimer(None, 0, wait, None) };
  sent
}
