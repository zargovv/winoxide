//! Icons of programs and file types.

use std::ffi::c_void;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
  BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
  GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
  FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, GetFileVersionInfoSizeW, GetFileVersionInfoW,
  VerQueryValueW,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
  IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON,
  SHGFI_LARGEICON, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SIGDN_NORMALDISPLAY,
  SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
  DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::{HSTRING, Interface as _};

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
    let icon = pixels(info.hIcon, SIDE);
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
  inside(path, 0, SIDE)
}

/// The same, as large as asked for.
#[must_use]
pub fn of_program_at(path: &str, side: u32) -> Option<Icon> {
  inside(path, 0, side as i32)
}

/// One of our own program's icons, by its number.
#[must_use]
pub fn ours(number: u16) -> Option<Icon> {
  ours_at(number, SIDE as u32)
}

/// The same, as large as asked for.
#[must_use]
pub fn ours_at(number: u16, side: u32) -> Option<Icon> {
  let program = std::env::current_exe().ok()?;
  inside(&program.to_string_lossy(), -i32::from(number), side as i32)
}

/// What Windows' list of apps has about one of them, by its id: its icon and
/// name. For apps from the Store, whose programs carry neither. The thread
/// must be [prepared](prepare).
#[must_use]
pub fn of_app(id: &str, side: u32) -> Option<(Option<Icon>, String)> {
  of_item(&format!(r"shell:AppsFolder\{id}"), side)
}

/// The icon and name of a file or folder as Windows shows them, also of a
/// shortcut. The disk is asked, and the thread must be [prepared](prepare).
#[must_use]
pub fn of_file(path: &str, side: u32) -> Option<(Option<Icon>, String)> {
  of_item(path, side)
}

fn of_item(place: &str, side: u32) -> Option<(Option<Icon>, String)> {
  // SAFETY: what is handed out is freed here.
  unsafe {
    let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(place), None).ok()?;
    let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
    let text = name.to_string().unwrap_or_default();
    CoTaskMemFree(Some(name.as_ptr().cast()));
    let wide = side as i32;
    let picture = item
      .cast::<IShellItemImageFactory>()
      .and_then(|f| f.GetImage(SIZE { cx: wide, cy: wide }, SIIGBF_ICONONLY));
    let icon = picture.ok().and_then(|bitmap| {
      let bgra = bits(bitmap, wide);
      let _ = DeleteObject(bitmap.into());
      Some(Icon { side, bgra: bgra? })
    });
    Some((icon, text))
  }
}

/// What a program calls itself, read straight from its resources.
#[must_use]
pub fn description(path: &str) -> Option<String> {
  let path = HSTRING::from(path);
  // SAFETY: the block is as large as Windows asked for, and what
  // `VerQueryValueW` returns points into it with its length.
  unsafe {
    let size = GetFileVersionInfoSizeW(&path, None);
    if size == 0 {
      return None;
    }
    let mut block = vec![0u8; size as usize];
    GetFileVersionInfoW(&path, None, size, block.as_mut_ptr().cast()).ok()?;
    let query = |name: &str| {
      let (mut at, mut len) = (std::ptr::null_mut::<c_void>(), 0u32);
      VerQueryValueW(
        block.as_ptr().cast(),
        &HSTRING::from(name),
        &raw mut at,
        &raw mut len,
      )
      .as_bool()
      .then_some((at, len))
      .filter(|(at, len)| !at.is_null() && *len > 0)
    };
    let (at, len) = query(r"\VarFileInfo\Translation")?;
    if len < 4 {
      return None;
    }
    let [language, page] = at.cast::<[u16; 2]>().read_unaligned();
    let (at, len) = query(&format!(
      r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"
    ))?;
    let units = std::slice::from_raw_parts(at.cast::<u16>(), len as usize);
    let text = String::from_utf16_lossy(units);
    // Some programs claim a length that reaches into what comes after it.
    let text = text.split('\0').next()?.trim().to_string();
    (!text.is_empty()).then_some(text)
  }
}

/// The icon at an index, or the one with a number if that is negative.
fn inside(path: &str, which: i32, side: i32) -> Option<Icon> {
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
    let n = PrivateExtractIconsW(&name, which, side, side, Some(&mut icons), None, 0);
    if n == 0 || n == u32::MAX || icons[0].is_invalid() {
      return None;
    }
    let picture = pixels(icons[0], side);
    let _ = DestroyIcon(icons[0]);
    picture
  }
}

/// An icon another program gave away, by its handle, in its own size.
#[must_use]
pub fn of_handle(handle: isize) -> Option<Icon> {
  let icon = HICON(handle as *mut c_void);
  let mut info = ICONINFO::default();
  let mut shape = BITMAP::default();
  // SAFETY: a handle that is none is an error; the bitmaps are deleted here.
  unsafe {
    GetIconInfo(icon, &raw mut info).ok()?;
    let size = size_of::<BITMAP>() as i32;
    let known = GetObjectW(info.hbmColor.into(), size, Some((&raw mut shape).cast()));
    let _ = DeleteObject(info.hbmColor.into());
    let _ = DeleteObject(info.hbmMask.into());
    let square = shape.bmWidth == shape.bmHeight && (1..=256).contains(&shape.bmWidth);
    (known != 0 && square).then(|| pixels(icon, shape.bmWidth))?
  }
}

/// # Safety
/// `icon` is a live icon.
unsafe fn pixels(icon: HICON, side: i32) -> Option<Icon> {
  let mut info = ICONINFO::default();
  // SAFETY: the two bitmaps handed out are deleted below.
  unsafe {
    GetIconInfo(icon, &raw mut info).ok()?;
    let color = (!info.hbmColor.is_invalid())
      .then(|| bits(info.hbmColor, side))
      .flatten();
    let mask = bits(info.hbmMask, side);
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
      side: side as u32,
      bgra,
    })
  }
}

/// # Safety
/// `bitmap` is a live bitmap.
unsafe fn bits(bitmap: HBITMAP, side: i32) -> Option<Vec<u8>> {
  let mut info = BITMAPINFO {
    bmiHeader: BITMAPINFOHEADER {
      biSize: size_of::<BITMAPINFOHEADER>() as u32,
      biWidth: side,
      // Negative: rows from the top.
      biHeight: -side,
      biPlanes: 1,
      biBitCount: 32,
      biCompression: BI_RGB.0,
      ..BITMAPINFOHEADER::default()
    },
    ..BITMAPINFO::default()
  };
  let mut out = vec![0u8; (side * side * 4) as usize];
  // SAFETY: `out` holds the rows the header describes.
  unsafe {
    let dc = GetDC(None);
    let rows = GetDIBits(
      dc,
      bitmap,
      0,
      side as u32,
      Some(out.as_mut_ptr().cast()),
      &raw mut info,
      DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    (rows == side).then_some(out)
  }
}
