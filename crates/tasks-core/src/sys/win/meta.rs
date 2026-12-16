//! What an executable says about itself: its description and icon. Read
//! straight from its resources, without the shell and its extensions.

use std::ffi::c_void;

use windows::Win32::Storage::FileSystem::{
  GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::core::HSTRING;

use crate::FileMeta;

pub fn read(path: &str) -> FileMeta {
  FileMeta {
    description: description(path),
    icon: icons::of_program(path),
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
