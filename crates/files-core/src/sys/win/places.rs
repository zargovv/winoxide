//! The user's folders and the disks.

use std::path::PathBuf;

use windows::Win32::Storage::FileSystem::{
  GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows::Win32::UI::Shell::{
  FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
  FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};

use super::{text, wide};
use crate::{Drive, Place};

/// Wherever the user has moved them. No disk is asked.
#[must_use]
pub fn places() -> Vec<Place> {
  [
    ("Home", FOLDERID_Profile),
    ("Desktop", FOLDERID_Desktop),
    ("Downloads", FOLDERID_Downloads),
    ("Documents", FOLDERID_Documents),
    ("Pictures", FOLDERID_Pictures),
    ("Music", FOLDERID_Music),
    ("Videos", FOLDERID_Videos),
  ]
  .into_iter()
  .filter_map(|(name, id)| {
    // SAFETY: the text is read before it is freed, once.
    let path = unsafe {
      let p = SHGetKnownFolderPath(&raw const id, KF_FLAG_DONT_VERIFY, None).ok()?;
      let path = p.to_string().ok();
      CoTaskMemFree(Some(p.0.cast()));
      path?
    };
    Some(Place {
      name: name.into(),
      path: path.into(),
    })
  })
  .collect()
}

/// The disks there are, without asking any of them anything.
#[must_use]
pub fn drives() -> Vec<Drive> {
  // SAFETY: no arguments.
  let there = unsafe { GetLogicalDrives() };
  (0..26u8)
    .filter(|i| there & (1 << i) != 0)
    .map(|i| {
      let root = PathBuf::from(format!(r"{}:\", char::from(b'A' + i)));
      // SAFETY: the path outlives the call, which only reads a table.
      let network = unsafe { GetDriveTypeW(&wide(&root)) } == DRIVE_REMOTE;
      Drive {
        root,
        label: if network { "Network" } else { "Disk" }.into(),
        network,
        space: None,
      }
    })
    .collect()
}

/// Asks a disk for its name and space. May wait for it to wake up.
#[must_use]
pub fn ask(mut drive: Drive) -> Drive {
  let root = wide(&drive.root);
  let mut name = [0u16; 261];
  let (mut total, mut free) = (0u64, 0u64);
  // SAFETY: all buffers are ours and passed with their size.
  unsafe {
    if GetVolumeInformationW(&root, Some(&mut name), None, None, None, None).is_ok() {
      let name = text(&name);
      if !name.is_empty() {
        drive.label = name;
      }
    }
    if GetDiskFreeSpaceExW(&root, Some(&raw mut free), Some(&raw mut total), None).is_ok() {
      drive.space = Some((total, free));
    }
  }
  drive
}
