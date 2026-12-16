//! A drop target that takes its time, to check that Explorer doesn't share
//! its fate: `stuck over|drop <seconds>`. Shows a small window under the
//! pointer, says what happens to it, and closes by itself after a minute.

#[cfg(not(target_os = "windows"))]
fn main() {}

#[cfg(target_os = "windows")]
fn main() {
  win::run();
}

#[cfg(target_os = "windows")]
#[expect(
  clippy::inline_always,
  clippy::ref_as_ptr,
  reason = "in what `implement` writes"
)]
mod win {
  use std::cell::Cell;
  use std::time::{Duration, Instant};

  use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, WPARAM};
  use windows::Win32::System::Com::IDataObject;
  use windows::Win32::System::LibraryLoader::GetModuleHandleW;
  use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop,
  };
  use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
  use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, MSG,
    PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WM_TIMER, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_POPUP,
  };
  use windows::core::{Ref, Result, implement, w};

  #[implement(IDropTarget)]
  struct Stuck {
    at: &'static str,
    time: Duration,
    began: Instant,
    done: Cell<bool>,
  }

  impl Stuck_Impl {
    fn stall(&self, at: &str) {
      if self.at == at && !self.done.replace(true) {
        println!("{:>6} ms: stuck in {at}", self.began.elapsed().as_millis());
        std::thread::sleep(self.time);
        println!("{:>6} ms: free again", self.began.elapsed().as_millis());
      }
    }
  }

  #[allow(non_snake_case, reason = "the interface's names")]
  impl IDropTarget_Impl for Stuck_Impl {
    fn DragEnter(
      &self,
      _data: Ref<IDataObject>,
      _keys: MODIFIERKEYS_FLAGS,
      _at: &POINTL,
      effect: *mut DROPEFFECT,
    ) -> Result<()> {
      println!("{:>6} ms: entered", self.began.elapsed().as_millis());
      // SAFETY: OLE passes a valid place for the answer.
      unsafe { *effect = DROPEFFECT_COPY };
      Ok(())
    }

    fn DragOver(
      &self,
      _keys: MODIFIERKEYS_FLAGS,
      _at: &POINTL,
      effect: *mut DROPEFFECT,
    ) -> Result<()> {
      self.stall("over");
      // SAFETY: as above.
      unsafe { *effect = DROPEFFECT_COPY };
      Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
      println!("{:>6} ms: left", self.began.elapsed().as_millis());
      Ok(())
    }

    fn Drop(
      &self,
      _data: Ref<IDataObject>,
      _keys: MODIFIERKEYS_FLAGS,
      _at: &POINTL,
      effect: *mut DROPEFFECT,
    ) -> Result<()> {
      println!("{:>6} ms: dropped", self.began.elapsed().as_millis());
      self.stall("drop");
      // SAFETY: as above.
      unsafe { *effect = DROPEFFECT_COPY };
      Ok(())
    }
  }

  unsafe extern "system" fn procedure(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: passes on what Windows sent.
    unsafe {
      if m == WM_TIMER {
        PostQuitMessage(0);
      }
      DefWindowProcW(h, m, w, l)
    }
  }

  pub fn run() {
    let mut args = std::env::args().skip(1);
    let at = match args.next().as_deref() {
      Some("over") => "over",
      _ => "drop",
    };
    let secs = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    // SAFETY: an ordinary window and its message loop, on one thread.
    unsafe {
      OleInitialize(None).expect("OLE starts");
      let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: GetModuleHandleW(None).expect("our own module").into(),
        lpszClassName: w!("WinoxideStuck"),
        ..WNDCLASSW::default()
      };
      RegisterClassW(&raw const class);
      let mut p = POINT::default();
      GetCursorPos(&raw mut p).expect("there is a pointer");
      let window = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class.lpszClassName,
        w!("Stuck test window"),
        WS_POPUP,
        p.x - 150,
        p.y - 100,
        300,
        200,
        None,
        None,
        Some(class.hInstance),
        None,
      )
      .expect("the window opens");
      let target: IDropTarget = Stuck {
        at,
        time: Duration::from_secs(secs),
        began: Instant::now(),
        done: Cell::new(false),
      }
      .into();
      RegisterDragDrop(window, &target).expect("takes drops");
      let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
      SetTimer(Some(window), 1, 60_000, None);
      println!("ready");
      let mut m = MSG::default();
      while GetMessageW(&raw mut m, None, 0, 0).as_bool() {
        DispatchMessageW(&raw const m);
      }
    }
  }
}
