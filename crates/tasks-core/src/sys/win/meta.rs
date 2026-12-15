//! What an executable says about itself: its description and icon. Read
//! straight from its resources, without the shell and its extensions.

use std::ffi::c_void;

use windows::Win32::Graphics::Gdi::{
  BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
  ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
  GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
  DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::HSTRING;

use crate::{FileMeta, Icon};

/// Twice the size it is drawn at, for high-density screens.
const SIDE: i32 = 32;

pub fn read(path: &str) -> FileMeta {
  FileMeta {
    description: description(path),
    icon: icon(path),
  }
}

fn description(path: &str) -> Option<String> {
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
    let text = super::text(units).trim().to_string();
    (!text.is_empty()).then_some(text)
  }
}

fn icon(path: &str) -> Option<Icon> {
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
    let n = PrivateExtractIconsW(&name, 0, SIDE, SIDE, Some(&mut icons), None, 0);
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
