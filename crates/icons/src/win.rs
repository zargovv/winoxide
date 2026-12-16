//! Icons of programs and file types.

use windows::Win32::Graphics::Gdi::{
  BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
  ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
  SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};
use windows::Win32::UI::WindowsAndMessaging::{
  DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::HSTRING;

use crate::{Icon, Kind};

/// Twice the size it is drawn at, for high-density screens.
const SIDE: i32 = 32;

/// The calling thread asks the shell for icons from now on.
pub fn prepare() {
  // SAFETY: only initializes COM for this thread, which lives with the app.
  let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// What Windows shows for files with this extension, or for folders. No
/// file is touched.
#[must_use]
pub fn of_kind(extension: Option<&str>) -> Kind {
  let (name, attributes) = match extension {
    None => ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY),
    Some("") => ("file".to_string(), FILE_ATTRIBUTE_NORMAL),
    Some(e) => (format!("file.{e}"), FILE_ATTRIBUTE_NORMAL),
  };
  let mut info = SHFILEINFOW::default();
  // SAFETY: `info` is as large as stated; its icon is destroyed here.
  unsafe {
    let found = SHGetFileInfoW(
      &HSTRING::from(name),
      attributes,
      Some(&raw mut info),
      size_of::<SHFILEINFOW>() as u32,
      SHGFI_ICON | SHGFI_LARGEICON | SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
    );
    if found == 0 {
      return Kind::default();
    }
    let icon = pixels(info.hIcon);
    let _ = DestroyIcon(info.hIcon);
    let units = info.szTypeName;
    let len = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    Kind {
      icon,
      name: String::from_utf16_lossy(&units[..len]),
    }
  }
}

/// The icon inside a program, read straight from its resources.
#[must_use]
pub fn of_program(path: &str) -> Option<Icon> {
  inside(path, 0)
}

/// One of our own program's icons, by its number.
#[must_use]
pub fn ours(number: u16) -> Option<Icon> {
  let program = std::env::current_exe().ok()?;
  inside(&program.to_string_lossy(), -i32::from(number))
}

/// The icon at an index, or the one with a number if that is negative.
fn inside(path: &str, which: i32) -> Option<Icon> {
  let mut name = [0u16; 260];
  let units: Vec<u16> = path.encode_utf16().collect();
  // One place is left for the terminating zero.
  name
    .get_mut(..units.len())
    .filter(|n| n.len() < 260)?
    .copy_from_slice(&units);
  let mut icons = [HICON::default()];
  // SAFETY: room for the one icon asked for, which is destroyed below.
  unsafe {
    let n = PrivateExtractIconsW(&name, which, SIDE, SIDE, Some(&mut icons), None, 0);
    if n == 0 || n == u32::MAX || icons[0].is_invalid() {
      return None;
    }
    let picture = pixels(icons[0]);
    let _ = DestroyIcon(icons[0]);
    picture
  }
}

/// # Safety
/// `icon` is a live icon.
unsafe fn pixels(icon: HICON) -> Option<Icon> {
  let mut info = ICONINFO::default();
  // SAFETY: the two bitmaps handed out are deleted below.
  unsafe {
    GetIconInfo(icon, &raw mut info).ok()?;
    let color = (!info.hbmColor.is_invalid())
      .then(|| bits(info.hbmColor))
      .flatten();
    let mask = bits(info.hbmMask);
    let _ = DeleteObject(info.hbmColor.into());
    let _ = DeleteObject(info.hbmMask.into());
    let mut bgra = color?;
    // Old icons carry no alpha: their mask says what is see-through.
    if bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
      && let Some(mask) = mask
    {
      for (p, m) in bgra
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.as_chunks::<4>().0)
      {
        p[3] = if m[0] == 0 { 255 } else { 0 };
      }
    }
    Some(Icon {
      side: SIDE as u32,
      bgra,
    })
  }
}

/// # Safety
/// `bitmap` is a live bitmap.
unsafe fn bits(bitmap: HBITMAP) -> Option<Vec<u8>> {
  let mut info = BITMAPINFO {
    bmiHeader: BITMAPINFOHEADER {
      biSize: size_of::<BITMAPINFOHEADER>() as u32,
      biWidth: SIDE,
      // Negative: rows from the top.
      biHeight: -SIDE,
      biPlanes: 1,
      biBitCount: 32,
      biCompression: BI_RGB.0,
      ..BITMAPINFOHEADER::default()
    },
    ..BITMAPINFO::default()
  };
  let mut out = vec![0u8; (SIDE * SIDE * 4) as usize];
  // SAFETY: `out` holds the rows the header describes.
  unsafe {
    let dc = GetDC(None);
    let rows = GetDIBits(
      dc,
      bitmap,
      0,
      SIDE as u32,
      Some(out.as_mut_ptr().cast()),
      &raw mut info,
      DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    (rows == SIDE).then_some(out)
  }
}
