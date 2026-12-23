//! Tries out what `record` can't without recording somebody's screen: Windows'
//! own capture, of a small window that this shows and closes again, and how
//! what the computer plays arrives (it is counted, not kept).
//! `own_window <file> <seconds>`

#[cfg(not(target_os = "windows"))]
fn main() {}

#[cfg(target_os = "windows")]
fn main() {
  if let Err(why) = tried::out() {
    println!("failed: {why}");
  }
}

#[cfg(target_os = "windows")]
mod tried {
  use std::sync::mpsc;
  use std::time::{Duration, Instant};

  use recorder::sys::ear::{Ear, From};
  use recorder::sys::screen::Screen;
  use recorder::sys::{Card, now, prepare, record_from};
  use recorder::wire::{Area, Ask, Wish};
  use windows::Graphics::Capture::GraphicsCaptureItem;
  use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
  use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
  };
  use windows::Win32::System::LibraryLoader::GetModuleHandleW;
  use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
  use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WM_PAINT, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
  };
  use windows::core::{Result, factory, w};

  const W: i32 = 400;
  const H: i32 = 240;

  /// A bar that goes across once a second, on blue.
  unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: draws into our own window, with brushes that are freed.
    unsafe {
      if msg != WM_PAINT {
        return DefWindowProcW(h, msg, wp, lp);
      }
      let mut paint = PAINTSTRUCT::default();
      let to = BeginPaint(h, &raw mut paint);
      let mut all = RECT::default();
      let _ = GetClientRect(h, &raw mut all);
      let at = (now() % 1_000_000 * i64::from(W - 10) / 1_000_000) as i32;
      let bar = RECT {
        left: at,
        right: at + 10,
        ..all
      };
      for (place, color) in [(all, 0x00C8_5028), (bar, 0x0000_C8FF)] {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(to, &raw const place, brush);
        let _ = DeleteObject(brush.into());
      }
      let _ = EndPaint(h, &raw const paint);
      LRESULT(0)
    }
  }

  fn count() -> Result<()> {
    let ear = Ear::open(From::Computer)?;
    let (mut times, mut frames, mut late) = (0, 0, Vec::new());
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
      while let Ok(heard) = ear.heard.try_recv() {
        times += 1;
        frames += heard.sound.len() / 2;
        late.push((now() - heard.at) / 1000);
      }
      std::thread::sleep(Duration::from_millis(5));
    }
    late.sort_unstable();
    let middle = late.get(late.len() / 2);
    println!("the computer's sound: {times} pieces, {frames} frames, {middle:?} ms late");
    Ok(())
  }

  pub fn out() -> Result<()> {
    prepare();
    if let Err(why) = count() {
      println!("the computer's sound: {why}");
    }
    let to = std::env::args().nth(1).unwrap_or_default();
    let seconds = std::env::args().nth(2).and_then(|s| s.parse().ok());
    let long = Duration::from_secs_f32(seconds.unwrap_or(3.0));
    // SAFETY: a window of our own, used on this thread only.
    let window = unsafe {
      let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: GetModuleHandleW(None)?.into(),
        lpszClassName: w!("recorder.own"),
        ..Default::default()
      };
      RegisterClassW(&raw const class);
      let window = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        class.lpszClassName,
        w!("Recorder's own window"),
        WS_POPUP,
        40,
        40,
        W,
        H,
        None,
        None,
        Some(class.hInstance),
        None,
      )?;
      let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
      window
    };
    let of = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: a window that is there.
    let item: GraphicsCaptureItem = unsafe { of.CreateForWindow(window)? };
    let (ask, asked) = mpsc::channel();
    let recording = std::thread::spawn(move || {
      let area = Area {
        x: 0,
        y: 0,
        w: W,
        h: H,
      };
      let wish = Wish {
        screen: area,
        part: area,
        fps: 60,
        pointer: false,
        sound: true,
        microphone: false,
        to: to.into(),
        // Only the tones: the screen is given.
        made_up: true,
      };
      let screen = Card::new().and_then(|card| Ok((Screen::of(&card, &item, false)?, card)));
      match screen {
        Ok((screen, card)) => {
          let done = record_from(&card, &screen, &wish, &asked, &mut |_| {});
          println!("{done:?}");
        }
        Err(why) => println!("no capture: {why}"),
      }
    });
    let until = Instant::now() + long;
    let mut told = false;
    while !recording.is_finished() {
      if Instant::now() > until && !told {
        told = true;
        let _ = ask.send(Ask::Stop);
      }
      // SAFETY: this thread's own messages and window.
      unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
          DispatchMessageW(&raw const msg);
        }
        let _ = InvalidateRect(Some(window), None, false);
      }
      std::thread::sleep(Duration::from_millis(4));
    }
    // SAFETY: our own window.
    unsafe { DestroyWindow(window) }
  }
}
