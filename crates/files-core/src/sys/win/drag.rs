//! Dragging files out. Runs in a helper process: `DoDragDrop` calls into
//! whatever program is under the pointer and waits for its answer, however
//! long that takes. Here it can only hold up itself.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_ABORT, HWND, POINT};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropSource};
use windows::Win32::UI::Input::KeyboardAndMouse::{
  GetAsyncKeyState, GetKeyboardState, SetCapture, SetKeyboardState, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::SHDoDragDrop;
use windows::Win32::UI::WindowsAndMessaging::{
  CreateWindowExW, DestroyWindow, GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow,
  GetSystemMetrics, InternalGetWindowText, SM_SWAPBUTTON, SW_SHOW, SetForegroundWindow, ShowWindow,
  WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::{Error, Result, w};

use super::ops;
use crate::helper::say;
use crate::job::Word;

/// Lets a check run a drag without anyone holding the mouse: "1500" stays
/// where the pointer is and lets go after that many milliseconds, "1500,8000"
/// also gets stuck for the second time first. It only ever drops on
/// `examples/stuck.rs`, never on what else happens to be there.
const REHEARSAL: &str = "FILES_REHEARSE_DRAG";
const STAND_IN: &str = "Stuck test window";

/// How long an answer may take before the user is told who we wait for.
const PATIENCE: Duration = Duration::from_millis(700);

/// The button that drags, with left-handed mice in mind.
fn button() -> i32 {
  // SAFETY: reads a setting.
  let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
  i32::from(if swapped { VK_RBUTTON } else { VK_LBUTTON }.0)
}

fn held(button: i32) -> bool {
  // SAFETY: reads the state of a key.
  unsafe { GetAsyncKeyState(button) < 0 }
}

/// What holds the files.
#[derive(Clone, Copy)]
enum Hand {
  /// This button.
  Mouse(i32),
  Rehearsed {
    until: Instant,
    stall: Duration,
  },
}

impl Hand {
  fn holds(self) -> bool {
    match self {
      Hand::Mouse(button) => held(button),
      Hand::Rehearsed { until, .. } => Instant::now() < until,
    }
  }
}

/// When and over which window the button came up. That moment is final: a
/// target may keep the drag stuck long after it, while the user goes on to
/// point and click elsewhere.
#[derive(Default)]
struct Release {
  at: OnceLock<(Instant, isize)>,
  missed: AtomicBool,
}

impl Release {
  fn happened(&self) -> bool {
    self.at.get().is_some()
  }

  fn now(&self) {
    let _ = self
      .at
      .set((Instant::now(), root_under_pointer().0 as isize));
  }

  /// The files would now land on something the user never let go over.
  fn check_missed(&self) -> bool {
    let missed = self.at.get().is_some_and(|(at, over)| {
      at.elapsed() > PATIENCE && *over != root_under_pointer().0 as isize
    });
    self.missed.store(missed, Ordering::Relaxed);
    missed
  }
}

/// For checks: a drag leaves no other trace of what went wrong.
fn log(what: &str) {
  if std::env::var_os("FILES_TRACE").is_some_and(|v| !v.is_empty()) {
    eprintln!("drag: {what}");
  }
}

/// A window nobody sees or hits, which the drag's input goes through.
struct Stage(HWND);

impl Stage {
  fn new() -> Result<Self> {
    // SAFETY: a system class, so no procedure of ours; destroyed with it.
    unsafe {
      let window = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        w!("STATIC"),
        None,
        WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        None,
        None,
      )?;
      Ok(Self(window))
    }
  }

  /// Only the program in front follows the mouse beyond its windows.
  fn take_pointer(&self) {
    // SAFETY: our own live window, on its thread.
    unsafe {
      let _ = ShowWindow(self.0, SW_SHOW);
      let front = SetForegroundWindow(self.0).as_bool();
      SetCapture(self.0);
      log(&format!(
        "in front: {front}, {}",
        GetForegroundWindow() == self.0
      ));
      // The button went down before this thread had any input, so it has to
      // be told, or the drag would end as it begins.
      let mut keys = [0u8; 256];
      if GetKeyboardState(&mut keys).is_ok() {
        keys[usize::from(VK_LBUTTON.0)] |= 0x80;
        let _ = SetKeyboardState(&keys);
      }
    }
  }
}

impl Drop for Stage {
  fn drop(&mut self) {
    // SAFETY: ours, destroyed once, on its thread.
    let _ = unsafe { DestroyWindow(self.0) };
  }
}

/// Drags until the user lets go and the target has answered.
pub fn out(paths: &[PathBuf]) -> Result<()> {
  let rehearsal = std::env::var(REHEARSAL).ok().map(|v| {
    let mut times = v
      .split(',')
      .map(|t| Duration::from_millis(t.parse().unwrap_or(0)));
    (
      times.next().unwrap_or_default(),
      times.next().unwrap_or_default(),
    )
  });
  if rehearsal.is_none() && !held(button()) {
    // Let go before we got here: nothing was dropped anywhere.
    return Ok(());
  }
  let data = ops::data(paths)?;
  // SAFETY: no arguments.
  let before = unsafe { GetForegroundWindow() };
  let stage = Stage::new()?;
  let over = Arc::new(AtomicBool::new(false));
  let button = button();
  let hand = if let Some((after, stall)) = rehearsal {
    Hand::Rehearsed {
      until: Instant::now() + after,
      stall,
    }
  } else {
    stage.take_pointer();
    Hand::Mouse(button)
  };
  let release = Arc::new(Release::default());
  report_after(over.clone(), hand, release.clone());
  source::nudge(over.clone(), release.clone());
  let source: IDropSource = source::Source {
    hand,
    release: release.clone(),
  }
  .into();
  // A target that says it moved the files but left them there is not
  // believed: nothing is deleted here, whatever it answers.
  // SAFETY: the window and the objects live past the call.
  let dropped = unsafe {
    SHDoDragDrop(
      Some(stage.0),
      &data,
      &source,
      DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
    )
  };
  over.store(true, Ordering::Relaxed);
  log(&format!("over: {dropped:?}"));
  // Back to the window the drag came from, unless another one took over.
  // SAFETY: a window that is gone by now is refused.
  unsafe {
    if rehearsal.is_none() && GetForegroundWindow() == stage.0 {
      let _ = SetForegroundWindow(before);
    }
  }
  if release.missed.load(Ordering::Relaxed) {
    return Err(Error::new(
      E_ABORT,
      "The app took too long to answer, so nothing was dropped",
    ));
  }
  dropped.map(|_| ())
}

/// From a thread of its own, as ours may be stuck: says who hasn't answered
/// once the button has been up for a while.
fn report_after(over: Arc<AtomicBool>, hand: Hand, release: Arc<Release>) {
  std::thread::spawn(move || {
    while hand.holds() {
      if over.load(Ordering::Relaxed) {
        return;
      }
      std::thread::sleep(Duration::from_millis(5));
    }
    release.now();
    let who = under_pointer();
    std::thread::sleep(PATIENCE);
    if !over.load(Ordering::Relaxed) {
      say(&Word::Waiting(who));
    }
  });
}

fn root_under_pointer() -> HWND {
  let mut at = POINT::default();
  // SAFETY: the buffer is ours; no window is a fine answer.
  unsafe {
    if GetCursorPos(&raw mut at).is_ok() {
      GetAncestor(WindowFromPoint(at), GA_ROOT)
    } else {
      HWND::default()
    }
  }
}

/// The title of the program under the pointer, without asking that program.
fn under_pointer() -> String {
  let mut title = [0u16; 200];
  // SAFETY: the buffer is ours; the text comes from Windows' own copy.
  unsafe { InternalGetWindowText(root_under_pointer(), &mut title) };
  super::text(&title)
}

/// Our side of the drag. The button went down in another process, and
/// Windows may go on sending the mouse there. So nothing here relies on
/// being sent it: the pointer and the keys are looked at directly.
#[expect(
  clippy::inline_always,
  clippy::ref_as_ptr,
  reason = "in what `implement` writes"
)]
mod source {
  use std::sync::Arc;
  use std::sync::atomic::{AtomicBool, Ordering};
  use std::time::Duration;

  use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, LPARAM, POINT, S_OK, WPARAM,
  };
  use windows::Win32::Graphics::Gdi::ScreenToClient;
  use windows::Win32::System::Ole::{DROPEFFECT, IDropSource, IDropSource_Impl};
  use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
  use windows::Win32::System::Threading::GetCurrentThreadId;
  use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, SetKeyboardState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_MENU, VK_SHIFT,
  };
  use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetCursorPos, GetGUIThreadInfo, PostMessageW, WM_MOUSEMOVE,
  };
  use windows::core::{BOOL, HRESULT, implement};

  use super::{Hand, Release, held, log};

  /// The drag loop only looks around when it hears of the mouse, so its own
  /// window is told of it, again and again. The drag goes where the message
  /// says, so it has to carry the pointer's real place.
  pub(super) fn nudge(over: Arc<AtomicBool>, release: Arc<Release>) {
    // SAFETY: no arguments.
    let thread = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
      while !over.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(15));
        let mut info = GUITHREADINFO {
          cbSize: size_of::<GUITHREADINFO>() as u32,
          ..GUITHREADINFO::default()
        };
        let keys = if release.happened() {
          0
        } else {
          MK_LBUTTON.0 as usize
        };
        // SAFETY: posts to a window of this process, or to none.
        unsafe {
          let mut at = POINT::default();
          if GetGUIThreadInfo(thread, &raw mut info).is_ok()
            && !info.hwndCapture.is_invalid()
            && GetCursorPos(&raw mut at).is_ok()
            && ScreenToClient(info.hwndCapture, &raw mut at).as_bool()
          {
            let place = (u32::from(at.y as u16) << 16) | u32::from(at.x as u16);
            let _ = PostMessageW(
              Some(info.hwndCapture),
              WM_MOUSEMOVE,
              WPARAM(keys),
              LPARAM(place as isize),
            );
          }
        }
        // A target that is stuck needs no pile of them.
        if keys == 0 {
          std::thread::sleep(Duration::from_millis(200));
        }
      }
    });
  }

  #[implement(IDropSource)]
  pub struct Source {
    pub(super) hand: Hand,
    pub(super) release: Arc<Release>,
  }

  /// What the target is told about the keys comes from this thread's own
  /// idea of them, which nobody else keeps up to date.
  fn learn_keys(holds: bool) {
    let mut keys = [0u8; 256];
    // SAFETY: the buffer is as large as the calls require.
    unsafe {
      if GetKeyboardState(&mut keys).is_ok() {
        for k in [VK_CONTROL, VK_SHIFT, VK_MENU] {
          keys[usize::from(k.0)] = u8::from(held(i32::from(k.0))) << 7;
        }
        keys[usize::from(VK_LBUTTON.0)] = u8::from(holds) << 7;
        let _ = SetKeyboardState(&keys);
      }
    }
  }

  impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, _keys: MODIFIERKEYS_FLAGS) -> HRESULT {
      let holds = self.hand.holds() && !self.release.happened();
      learn_keys(holds);
      if escape.as_bool() || (holds && held(i32::from(VK_ESCAPE.0))) {
        log("canceled");
        return DRAGDROP_S_CANCEL;
      }
      if holds {
        return S_OK;
      }
      let under = super::under_pointer();
      log(&format!("let go over {under:?}"));
      if self.release.check_missed() {
        log("too late: the pointer is elsewhere by now");
        return DRAGDROP_S_CANCEL;
      }
      if let Hand::Rehearsed { stall, .. } = self.hand {
        std::thread::sleep(stall);
        if under != super::STAND_IN {
          return DRAGDROP_S_CANCEL;
        }
      }
      DRAGDROP_S_DROP
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
      DRAGDROP_S_USEDEFAULTCURSORS
    }
  }
}
