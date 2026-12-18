//! Copies and saves pictures, each on a thread of its own: the codecs take
//! their time for a large one.

use std::fs::OpenOptions;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder as _, ImageResult};
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::{
  CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{
  CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{Error, Result, w};

use super::photo::Reader;
use super::serve::explain;
use crate::helper::{Word, kept};
use crate::kept::{bitmap, is_solid, name, plain};
use crate::wire::Said;

/// `CF_DIBV5`: a bitmap that may be seen through.
const BITMAP: u32 = 17;
/// Another program may have the clipboard open for a moment.
const TRIES: usize = 40;
const APART: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, PartialEq)]
pub enum Goal {
  Clipboard,
  File,
}

pub enum Shot {
  /// To be read again, as large as it is, turned by so many quarters.
  Photo(u8),
  /// Premultiplied, with the size, and the time in a video.
  Pixels(Vec<u8>, (u32, u32), Option<f64>),
}

/// Keeps a picture out of a file, and says what came of it.
pub fn start(
  n: u32,
  shot: std::result::Result<Shot, String>,
  goal: Goal,
  file: PathBuf,
  words: &Sender<Word>,
) {
  let tell = words.clone();
  let work = move || {
    let done = shot.and_then(|shot| keep(shot, goal, &file));
    let said = match done {
      Ok(None) => Said::Copied(n),
      Ok(Some(path)) => Said::Saved(n, path),
      Err(why) => Said::Lost(n, why),
    };
    // Nobody is told once the window is closed.
    let _ = tell.send(Word::Kept(said));
    kept();
  };
  let started = std::thread::Builder::new()
    .name("viewer-keep".into())
    .spawn(work);
  if let Err(e) = started {
    let _ = words.send(Word::Kept(Said::Lost(n, e.to_string())));
    kept();
  }
}

/// Where it was saved, if it was to be.
fn keep(shot: Shot, goal: Goal, file: &Path) -> std::result::Result<Option<PathBuf>, String> {
  let (bgra, size, at) = match shot {
    Shot::Pixels(bgra, size, at) => (bgra, size, at),
    Shot::Photo(quarters) => {
      // SAFETY: the first COM call on this thread, which ends soon.
      let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
      let photo = Reader::in_full().and_then(|r| r.read(file, None, quarters));
      let photo = photo.map_err(|e| explain(&e))?;
      (photo.bgra, photo.size, None)
    }
  };
  let picture = png(&bgra, size).map_err(|e| e.to_string())?;
  if goal == Goal::File {
    return save_somewhere(&picture, file, at)
      .map(Some)
      .map_err(|e| e.to_string());
  }
  // A scripted run leaves the user's clipboard alone.
  if std::env::var_os("VIEWER_DRY").is_some() {
    eprintln!("viewer: {size:?} would be copied, {} bytes", picture.len());
    return Ok(None);
  }
  copy(&bitmap(&bgra, size), &picture).map_err(|e| e.message())?;
  Ok(None)
}

fn png(bgra: &[u8], size: (u32, u32)) -> ImageResult<Vec<u8>> {
  let pixels = bgra.as_chunks::<4>().0.iter().map(|p| plain(*p));
  let (all, kind): (Vec<u8>, _) = if is_solid(bgra) {
    let all = pixels.flat_map(|[b, g, r, _]| [r, g, b]);
    (all.collect(), ExtendedColorType::Rgb8)
  } else {
    let all = pixels.flat_map(|[b, g, r, a]| [r, g, b, a]);
    (all.collect(), ExtendedColorType::Rgba8)
  };
  let mut out = Vec::new();
  let encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive);
  encoder.write_image(&all, size.0, size.1, kind)?;
  Ok(out)
}

/// Beside the file, or where pictures are if nothing can be written there.
fn save_somewhere(picture: &[u8], file: &Path, at: Option<f64>) -> std::io::Result<PathBuf> {
  save(picture, file, at).or_else(|why| {
    let places = files_core::sys::places();
    let pictures = places.iter().find(|p| p.name == "Pictures");
    let there = pictures.zip(file.file_name());
    there.map_or(Err(why), |(p, name)| save(picture, &p.path.join(name), at))
  })
}

/// Beside the file, and never over another.
fn save(picture: &[u8], file: &Path, at: Option<f64>) -> std::io::Result<PathBuf> {
  let mut i = 0;
  loop {
    let path = name(file, at, i);
    let made = OpenOptions::new().write(true).create_new(true).open(&path);
    match made {
      Ok(to) => {
        let mut to = BufWriter::new(to);
        let written = to.write_all(picture).and_then(|()| to.flush());
        if written.is_err() {
          // Half a picture is of no use. It is ours: it was made just now.
          let _ = std::fs::remove_file(&path);
        }
        return written.map(|()| path);
      }
      Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && i < 999 => i += 1,
      Err(e) => return Err(e),
    }
  }
}

/// Puts a picture on the clipboard, in the two ways programs look for it.
fn copy(bitmap: &[u8], picture: &[u8]) -> Result<()> {
  // SAFETY: of all the calls here: the window is ours and nobody sees it; it
  // goes before this thread ends, as others would wait for its answer when
  // they copy something. What is on the clipboard stays without it.
  unsafe {
    let window = CreateWindowExW(
      WINDOW_EX_STYLE::default(),
      w!("STATIC"),
      None,
      WINDOW_STYLE::default(),
      0,
      0,
      0,
      0,
      Some(HWND_MESSAGE),
      None,
      None,
      None,
    )?;
    let mut open = OpenClipboard(Some(window));
    for _ in 1..TRIES {
      if open.is_ok() {
        break;
      }
      std::thread::sleep(APART);
      open = OpenClipboard(Some(window));
    }
    let done = open.and_then(|()| {
      let put = EmptyClipboard()
        .and_then(|()| put(BITMAP, bitmap))
        .and_then(|()| put(RegisterClipboardFormatW(w!("PNG")), picture));
      CloseClipboard().and(put)
    });
    let _ = DestroyWindow(window);
    done
  }
}

/// SAFETY: the clipboard is open, and ours.
unsafe fn put(format: u32, bytes: &[u8]) -> Result<()> {
  // SAFETY: the memory is as large as what is copied into it, and belongs to
  // Windows once it took it.
  unsafe {
    let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
    let to = GlobalLock(memory);
    if to.is_null() {
      let why = Error::from_win32();
      let _ = GlobalFree(Some(memory));
      return Err(why);
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast::<u8>(), bytes.len());
    let _ = GlobalUnlock(memory);
    if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
      let _ = GlobalFree(Some(memory));
      return Err(e);
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use windows::Win32::Foundation::{GENERIC_ALL, HGLOBAL};
  use windows::Win32::System::DataExchange::GetClipboardData;
  use windows::Win32::System::StationsAndDesktops::{
    CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, SetProcessWindowStation,
    SetThreadDesktop,
  };

  /// In a window station of its own, which has its own clipboard: the user's
  /// stays as it is.
  #[test]
  fn a_copied_picture_can_be_taken() {
    let read = |format| {
      // SAFETY: the memory is Windows' and stays while the clipboard is open.
      unsafe {
        OpenClipboard(None).expect("nobody else is here");
        let memory = GetClipboardData(format).expect("it is there");
        let at = GlobalLock(HGLOBAL(memory.0)).cast::<u8>();
        let start = std::slice::from_raw_parts(at, 140).to_vec();
        let _ = GlobalUnlock(HGLOBAL(memory.0));
        CloseClipboard().expect("it was open");
        start
      }
    };
    // SAFETY: of this process and thread only, which the test ends.
    unsafe {
      let station = CreateWindowStationW(None, 0, GENERIC_ALL.0, None).expect("may be made");
      SetProcessWindowStation(station).expect("is ours");
      let flags = DESKTOP_CONTROL_FLAGS(0);
      let desktop = CreateDesktopW(w!("test"), None, None, flags, GENERIC_ALL.0, None);
      SetThreadDesktop(desktop.expect("may be made")).expect("has no windows yet");
    }
    let bgra = [10, 20, 30, 255].repeat(64 * 4);
    let picture = png(&bgra, (64, 4)).expect("is a picture");
    copy(&bitmap(&bgra, (64, 4)), &picture).expect("is copied");
    copy(&bitmap(&bgra, (64, 4)), &picture).expect("and once more");
    assert_eq!(read(BITMAP)[124..132], [10, 20, 30, 255, 10, 20, 30, 255]);
    // SAFETY: only names a format.
    let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    assert_eq!(read(format)[..8], *b"\x89PNG\r\n\x1a\n");
  }
}
