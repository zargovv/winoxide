//! What Windows itself knows about a file, without anybody else's code.

use std::io;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
  FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
  FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_SPARSE_FILE,
  FILE_FLAGS_AND_ATTRIBUTES, GetCompressedFileSizeW, GetDiskFreeSpaceW, GetVolumeInformationW,
  GetVolumePathNameW, INVALID_FILE_SIZE, SetFileAttributesW,
};
use windows::core::Error;

use super::{explain, text, wide};
use crate::about::{Disk, Trait};
use crate::{Drive, sys};

/// Where Windows notes that a file came from the internet.
fn zone(path: &Path) -> PathBuf {
  let mut name = path.as_os_str().to_owned();
  name.push(":Zone.Identifier");
  name.into()
}

/// Whether it came from the internet or another zone that isn't trusted.
#[must_use]
pub fn is_blocked(path: &Path) -> bool {
  let Ok(note) = std::fs::read(zone(path)) else {
    return false;
  };
  let note = String::from_utf8_lossy(&note);
  let mut lines = note.lines().filter_map(|l| l.split_once('='));
  let zone = lines.find(|(key, _)| key.trim().eq_ignore_ascii_case("zoneid"));
  zone.is_some_and(|(_, id)| id.trim().parse::<u32>().is_ok_and(|id| id >= 3))
}

/// Takes that note off, as Windows' own "Unblock" does.
///
/// # Errors
/// If Windows refuses.
pub fn unblock(path: &Path) -> io::Result<()> {
  match std::fs::remove_file(zone(path)) {
    Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
    _ => Ok(()),
  }
}

/// Whether it is read-only, and hidden.
#[must_use]
pub fn marks(_path: &Path, meta: &std::fs::Metadata) -> (bool, bool) {
  let a = meta.file_attributes();
  (
    a & FILE_ATTRIBUTE_READONLY.0 != 0,
    a & FILE_ATTRIBUTE_HIDDEN.0 != 0,
  )
}

/// # Errors
/// If Windows refuses.
pub fn mark(path: &Path, what: Trait, on: bool) -> io::Result<()> {
  let now = std::fs::symlink_metadata(path)?.file_attributes();
  let bit = match what {
    Trait::ReadOnly => FILE_ATTRIBUTE_READONLY,
    Trait::Hidden => FILE_ATTRIBUTE_HIDDEN,
  };
  let new = if on { now | bit.0 } else { now & !bit.0 };
  if new != now {
    // SAFETY: the path outlives the call.
    unsafe { SetFileAttributesW(&wide(path), FILE_FLAGS_AND_ATTRIBUTES(new)) }?;
  }
  Ok(())
}

/// What went wrong, in words for the user.
#[must_use]
pub fn why(e: &io::Error) -> String {
  e.raw_os_error().map_or_else(
    || e.to_string(),
    |code| {
      explain(&Error::from_hresult(windows::core::HRESULT::from_win32(
        code as u32,
      )))
    },
  )
}

/// What a disk gives out space in, where this file is. 1 if it doesn't say.
#[must_use]
pub fn cluster(path: &Path) -> u64 {
  let mut root = [0u16; 1024];
  let (mut sectors, mut bytes) = (0u32, 0u32);
  // SAFETY: the buffers are ours and passed with their size; the root ends
  // with a zero.
  let known = unsafe {
    GetVolumePathNameW(&wide(path), &mut root).is_ok()
      && GetDiskFreeSpaceW(
        windows::core::PCWSTR(root.as_ptr()),
        Some(&raw mut sectors),
        Some(&raw mut bytes),
        None,
        None,
      )
      .is_ok()
  };
  if known {
    u64::from(sectors) * u64::from(bytes)
  } else {
    1
  }
}

/// The space it takes. Only those that are stored in some other way than
/// whole are asked about; that doesn't fetch them from the cloud.
#[must_use]
pub fn on_disk(path: &Path, meta: &std::fs::Metadata, cluster: u64) -> u64 {
  let other = FILE_ATTRIBUTE_COMPRESSED
    | FILE_ATTRIBUTE_SPARSE_FILE
    | FILE_ATTRIBUTE_OFFLINE
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
  if meta.file_attributes() & other.0 != 0 {
    let mut high = 0u32;
    // SAFETY: the path outlives the call.
    let low = unsafe { GetCompressedFileSizeW(&wide(path), Some(&raw mut high)) };
    if low != INVALID_FILE_SIZE || high != 0 {
      return (u64::from(high) << 32) | u64::from(low);
    }
  }
  meta.len().next_multiple_of(cluster)
}

/// May wait for the disk to wake up.
#[must_use]
pub fn disk(root: &Path) -> Option<Disk> {
  let asked = sys::ask(Drive {
    root: root.into(),
    label: String::new(),
    network: false,
    space: None,
  });
  let mut system = [0u16; 64];
  let name = wide(root);
  // SAFETY: the buffer is ours and passed with its size.
  let known = unsafe { GetVolumeInformationW(&name, None, None, None, None, Some(&mut system)) };
  let (total, free) = asked.space?;
  Some(Disk {
    label: asked.label,
    system: known.map(|()| text(&system)).unwrap_or_default(),
    total,
    free,
  })
}
