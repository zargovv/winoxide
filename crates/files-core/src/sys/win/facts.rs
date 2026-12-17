//! What other programs' code has to say about a file: its picture and its
//! tags. Like all of that, it runs in a helper and nowhere else.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{PROPERTYKEY, SIZE};
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::EnhancedStorage::{
  PKEY_Link_TargetParsingPath, PKEY_PropGroup_FileSystem, PKEY_PropList_FullDetails,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::PropertiesSystem::{
  GPS_DEFAULT, GPS_FASTPROPERTIESONLY, IPropertyDescription, IPropertyDescriptionList,
  IPropertyStore, PDFF_DEFAULT, PDTF_ISGROUP, PSFormatForDisplayAlloc,
};
use windows::Win32::UI::Shell::{
  ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, IShellItem2, IShellItemImageFactory,
  SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result};

use super::offers::{picture, raw};
use super::{text, wide};
use crate::helper::say;
use crate::job::{FACTS_SIDE, Fact, Word};
use crate::looks::Look;

/// Text Windows made for us, which is ours to free.
fn taken(words: PWSTR) -> String {
  // SAFETY: it ends with a zero, is read before it is freed, and freed once.
  unsafe {
    let read = words.to_string().unwrap_or_default();
    CoTaskMemFree(Some(words.0.cast()));
    read
  }
}

/// A value as Windows would show it. Empty without one.
fn shown(store: &IPropertyStore, key: &PROPERTYKEY) -> String {
  // SAFETY: COM calls on a live object; the value lives as long as it is read.
  let words = unsafe {
    let Ok(value) = store.GetValue(key) else {
      return String::new();
    };
    if value.is_empty() {
      return String::new();
    }
    PSFormatForDisplayAlloc(key, &raw const value, PDFF_DEFAULT)
  };
  // Windows marks the direction of some values with signs nobody sees.
  let unseen = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}');
  let words = words.map(taken).unwrap_or_default();
  words.replace(unseen, "").trim().to_string()
}

/// The folder a shortcut leads to, if it is one and does.
pub fn folder_behind(path: &Path) -> Option<PathBuf> {
  path.extension().filter(|e| e.eq_ignore_ascii_case("lnk"))?;
  let file = wide(path);
  // SAFETY: COM calls on live objects, with text that outlives them.
  let to = unsafe {
    let item: IShellItem2 = SHCreateItemFromParsingName(PCWSTR(file.as_ptr()), None).ok()?;
    let store: IPropertyStore = item.GetPropertyStore(GPS_DEFAULT).ok()?;
    shown(&store, &PKEY_Link_TargetParsingPath)
  };
  Some(PathBuf::from(to)).filter(|p| p.is_absolute() && p.is_dir())
}

/// The picture of a file, as large as it fits into a square, or its icon.
pub fn look(path: &Path, side: u32) -> Result<Option<Look>> {
  let square = SIZE {
    cx: side as i32,
    cy: side as i32,
  };
  // A folder's would be made of what is in it. What is still in the cloud
  // stays there.
  let plain = path.is_dir() || super::is_away(path);
  // SAFETY: plain COM calls on live objects.
  unsafe {
    let images: IShellItemImageFactory = SHCreateItemFromParsingName(&wide(path), None)?;
    let own = (!plain)
      .then(|| images.GetImage(square, SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY))
      .and_then(Result::ok);
    let is_own = own.is_some();
    let bitmap = match own {
      Some(own) => own,
      None => images.GetImage(square, SIIGBF_RESIZETOFIT | SIIGBF_ICONONLY)?,
    };
    let found = raw(bitmap, side as i32);
    let _ = DeleteObject(bitmap.into());
    Ok(found.map(|(wide, tall, bgra)| Look {
      wide: wide as u32,
      tall: tall as u32,
      bgra,
      own: is_own,
    }))
  }
}

/// Says what there is, as it comes: the picture is what takes longest.
pub fn serve(path: &Path) -> Result<()> {
  let alone = |label: &str, value: String| {
    if !value.is_empty() {
      say(&Word::Fact(Fact {
        group: String::new(),
        label: label.into(),
        value,
      }));
    }
  };
  // What is still in the cloud stays there: nobody asked for it to be fetched.
  let away = super::is_away(path);
  if !path.is_dir() {
    alone("opens with", program(path).unwrap_or_default());
  }
  // SAFETY: plain COM calls on live objects.
  unsafe {
    let item: IShellItem2 = SHCreateItemFromParsingName(&wide(path), None)?;
    let how = if away {
      GPS_FASTPROPERTIESONLY
    } else {
      GPS_DEFAULT
    };
    if let Ok(store) = item.GetPropertyStore::<IPropertyStore>(how) {
      alone("target", shown(&store, &PKEY_Link_TargetParsingPath));
      let list =
        item.GetPropertyDescriptionList::<IPropertyDescriptionList>(&PKEY_PropList_FullDetails);
      // A folder has nothing there that we don't say.
      if let Ok(list) = list
        && !path.is_dir()
      {
        tags(&store, &list)?;
      }
    }
    let images: IShellItemImageFactory = windows::core::Interface::cast(&item)?;
    let side = FACTS_SIDE as i32;
    let mut how = SIIGBF_RESIZETOFIT;
    if away {
      how |= SIIGBF_ICONONLY;
    }
    if let Ok(bitmap) = images.GetImage(SIZE { cx: side, cy: side }, how) {
      if let Some((side, bytes)) = picture(bitmap, side) {
        say(&Word::Picture(side, bytes));
      }
      let _ = DeleteObject(bitmap.into());
    }
  }
  Ok(())
}

/// The list Windows itself shows as "Details", under its own headings. What
/// it has about the file as such is left out: that we say ourselves.
fn tags(store: &IPropertyStore, list: &IPropertyDescriptionList) -> Result<()> {
  let mut group = None;
  // SAFETY: plain COM calls on live objects.
  unsafe {
    for i in 0..list.GetCount()? {
      let tag: IPropertyDescription = list.GetAt(i)?;
      let mut key = PROPERTYKEY::default();
      tag.GetPropertyKey(&raw mut key)?;
      let label = || tag.GetDisplayName().map(taken).unwrap_or_default();
      if tag.GetTypeFlags(PDTF_ISGROUP)? == PDTF_ISGROUP {
        group = (key != PKEY_PropGroup_FileSystem).then(label);
        continue;
      }
      let Some(group) = &group else {
        continue;
      };
      let value = shown(store, &key);
      if !value.is_empty() {
        say(&Word::Fact(Fact {
          group: group.clone(),
          label: label(),
          value,
        }));
      }
    }
  }
  Ok(())
}

/// The program that opens files like this one.
fn program(path: &Path) -> Option<String> {
  let extension = format!(".{}", path.extension()?.to_string_lossy());
  let mut name = [0u16; 260];
  let mut size = name.len() as u32;
  // SAFETY: the buffer is ours and passed with its size.
  unsafe {
    AssocQueryStringW(
      ASSOCF_NONE,
      ASSOCSTR_FRIENDLYAPPNAME,
      &HSTRING::from(extension),
      PCWSTR::null(),
      Some(PWSTR(name.as_mut_ptr())),
      &raw mut size,
    )
  }
  .ok()
  .ok()?;
  Some(text(&name))
}
