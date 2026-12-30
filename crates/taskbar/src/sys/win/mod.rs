//! Windows.

mod act;
mod apps;
mod aside;
mod band;
mod found;
mod jump;
mod links;
mod live;
mod media;
mod net;
mod notes;
mod paired;
mod paper;
mod sound;
mod status;
mod tabkey;
mod tray;
mod typing;
mod watch;
mod web;
mod winkey;

pub use act::{
  close, forward, keep_out_of_focus, launch, let_through, minimize, open_page, open_panel,
  pick_output, under_ours,
};
pub use apps::{apps, can_hibernate, end_session, launch_as_admin};
pub use aside::{Aside, put_back, put_back_by};
pub use band::press_button;
pub use jump::{jump_to, jumps};
pub use links::Linked;
pub use live::Live;
pub use media::Player;
pub use net::Network;
pub use notes::Listener;
pub use paper::{around, paper, papered};
pub use sound::Sound;
pub use status::{fahrenheit, hour, month, now, week};
pub use tabkey::{TabKey, alt_held};
pub use tray::Tray;
pub use typing::type_with;
pub use watch::{Watch, watch_tray};
pub use web::fetch;
pub use winkey::WinKey;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{
  GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};

fn hwnd(id: isize) -> HWND {
  HWND(id as *mut core::ffi::c_void)
}

fn text(units: &[u16]) -> String {
  let len = units.iter().position(|u| *u == 0).unwrap_or(units.len());
  String::from_utf16_lossy(&units[..len])
}

fn class(h: HWND) -> String {
  let mut name = [0u16; 128];
  // SAFETY: the buffer goes with its length. It doesn't ask the window.
  let len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(h, &mut name) };
  text(&name[..len.max(0) as usize])
}

/// For a thread that listens to the keyboard: Windows waits only so long for
/// its answer, and then goes on as if it hadn't heard. It must be heard even
/// while all else is busy, such as with a window opening.
fn hurry() {
  // SAFETY: about this thread only.
  let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}
