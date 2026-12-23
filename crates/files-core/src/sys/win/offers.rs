//! What other programs add to Explorer's menus (`WinRAR`, say): their shell
//! extensions, loaded here and only here. They are other people's code; one
//! that crashes or hangs takes this helper with it and nothing else.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
  BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
  HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{
  CLSCTX_INPROC_SERVER, CLSIDFromString, CoCreateInstance, IDataObject,
};
use windows::Win32::System::Registry::{
  HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_VALUE_TYPE,
  RRF_RT_ANY, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{
  ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW, CMF_ITEMMENU, CMF_NORMAL, CMINVOKECOMMANDINFO,
  CMINVOKECOMMANDINFOEX, GCS_VERBW, IContextMenu, IContextMenu2, IShellExtInit, IShellFolder,
  SHBindToObject, SHBindToParent, SHCreateThreadRef, SHSetThreadRef,
};
use windows::Win32::UI::WindowsAndMessaging::{
  CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
  MFS_DISABLED, MFT_SEPARATOR, MIIM_BITMAP, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
  MIIM_SUBMENU, SW_SHOWNORMAL, WM_INITMENUPOPUP,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface as _, PCSTR, PCWSTR, PSTR, PWSTR, Result};

use super::ops::{self, Ids};
use super::{linger, text, wide};
use crate::helper::say;
use crate::job::{Offer, Word};

/// Ids for one extension's items; none comes near using them up.
const EACH: u32 = 0x400;
const LAST: u32 = 0x7fff;
/// Deeper submenus than this aren't worth the trouble.
const DEPTH: usize = 3;
/// What our own menu does already, or what only works in Windows' Explorer.
const OURS: [&str; 9] = [
  "open",
  "explore",
  "cut",
  "copy",
  "paste",
  "delete",
  "rename",
  "properties",
  "opennewwindow",
];

/// An extension and the menu it filled.
struct Filled {
  from: IContextMenu,
  menu: HMENU,
  first: u32,
}

impl Drop for Filled {
  fn drop(&mut self) {
    // SAFETY: made by us, destroyed once.
    let _ = unsafe { DestroyMenu(self.menu) };
  }
}

impl Filled {
  fn ask(from: IContextMenu, first: u32, last: u32) -> Result<Self> {
    // SAFETY: plain calls; the menu belongs to the result.
    unsafe {
      let menu = CreatePopupMenu()?;
      let new = Self { from, menu, first };
      new
        .from
        .QueryContextMenu(menu, 0, first, last, CMF_NORMAL | CMF_ITEMMENU)
        .ok()?;
      Ok(new)
    }
  }

  /// The name an item can be called by, if it has one.
  fn verb(&self, id: u32) -> String {
    let mut name = [0u16; 128];
    // SAFETY: the buffer is passed with its size in characters.
    let known = unsafe {
      self.from.GetCommandString(
        (id - self.first) as usize,
        GCS_VERBW,
        None,
        PSTR(name.as_mut_ptr().cast()),
        name.len() as u32 - 1,
      )
    };
    known.map(|()| text(&name)).unwrap_or_default()
  }

  fn tell(&self, menu: HMENU, depth: usize, all: bool) {
    // A new extension is a new group, as is whatever follows a line.
    let mut apart = depth == 0;
    // SAFETY: a live menu.
    let count = unsafe { GetMenuItemCount(Some(menu)) };
    for at in 0..u32::try_from(count).unwrap_or(0) {
      let mut label = [0u16; 260];
      let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_SUBMENU | MIIM_BITMAP | MIIM_STRING,
        dwTypeData: PWSTR(label.as_mut_ptr()),
        cch: label.len() as u32 - 1,
        ..MENUITEMINFOW::default()
      };
      // SAFETY: the buffer is ours and passed with its size.
      if unsafe { GetMenuItemInfoW(menu, at, true, &raw mut info) }.is_err() {
        continue;
      }
      if info.fType.contains(MFT_SEPARATOR) {
        apart = true;
        continue;
      }
      let label = plain(&text(&label));
      let leads = !info.hSubMenu.is_invalid();
      let verb = if all && !leads && info.wID >= self.first {
        self.verb(info.wID).to_lowercase()
      } else {
        String::new()
      };
      if label.is_empty() || OURS.contains(&verb.as_str()) || (leads && depth == DEPTH) {
        continue;
      }
      say(&Word::Offer(Offer {
        depth,
        id: info.wID,
        label,
        enabled: !info.fState.contains(MFS_DISABLED),
        apart,
        picture: picture(info.hbmpItem, 64),
      }));
      apart = false;
      if leads {
        // Many fill a submenu only when it is about to be shown.
        if let Ok(from) = self.from.cast::<IContextMenu2>() {
          // SAFETY: the message as Windows sends it, about a live menu.
          let _ = unsafe {
            from.HandleMenuMsg(
              WM_INITMENUPOPUP,
              WPARAM(info.hSubMenu.0 as usize),
              LPARAM(at as isize),
            )
          };
        }
        self.tell(info.hSubMenu, depth + 1, all);
      }
    }
  }

  fn carry_out(&self, id: u32, within: &Path) -> Result<()> {
    /// `CMIC_MASK_UNICODE`: the wide fields count.
    const WIDE: u32 = 0x4000;
    let place = wide(within);
    let verb = (id - self.first) as usize;
    let mut refs = 0i32;
    let mut held: Option<IUnknown> = None;
    let info = CMINVOKECOMMANDINFOEX {
      cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
      fMask: WIDE,
      lpVerb: PCSTR(verb as *const u8),
      lpVerbW: PCWSTR(verb as *const u16),
      lpDirectoryW: PCWSTR(place.as_ptr()),
      nShow: SW_SHOWNORMAL.0,
      ..CMINVOKECOMMANDINFOEX::default()
    };
    // SAFETY: the text outlives the call. `refs` counts the threads an
    // extension works on, and outlives them: we wait for it to reach zero.
    unsafe {
      if SHCreateThreadRef(&raw mut refs, &raw mut held).is_ok() {
        let _ = SHSetThreadRef(held.as_ref());
      }
      let done = self
        .from
        .InvokeCommand((&raw const info).cast::<CMINVOKECOMMANDINFO>());
      let _ = SHSetThreadRef(None::<&IUnknown>);
      drop(held);
      let count = &raw const refs;
      linger::until_closed(Duration::from_secs(2), || count.read_volatile() > 0);
      done
    }
  }
}

/// Says what is on offer, waits for a choice and carries it out.
pub fn serve(within: &Path, paths: &[PathBuf], all: bool) -> Result<()> {
  // In this order: what is named first goes last.
  let (_about, offers) = if all {
    let whole = Filled::ask(everything(within, paths)?, 1, LAST)?;
    (None, vec![whole])
  } else {
    let (offers, about) = from_others(within, paths);
    (Some(about), offers)
  };
  for o in &offers {
    o.tell(o.menu, 0, all);
  }
  say(&Word::Offered);
  let mut id = [0; 4];
  if std::io::stdin().lock().read_exact(&mut id).is_err() {
    return Ok(()); // The menu closed.
  }
  let id = u32::from_le_bytes(id);
  offers
    .iter()
    .rfind(|o| o.first <= id)
    .map_or(Ok(()), |o| o.carry_out(id, within))
}

/// The whole menu Windows' Explorer would show.
fn everything(within: &Path, paths: &[PathBuf]) -> Result<IContextMenu> {
  let no_window = windows::Win32::Foundation::HWND::default();
  // SAFETY: the ids outlive every use of those derived from them.
  unsafe {
    if paths.is_empty() {
      let ids = Ids::of(&[within.to_path_buf()])?;
      let folder: IShellFolder = SHBindToObject(None, ids.0[0], None)?;
      return folder.CreateViewObject(no_window);
    }
    let ids = Ids::of(paths)?;
    let mut parent: Option<IShellFolder> = None;
    let mut last = Vec::new();
    for id in &ids.0 {
      let mut child = std::ptr::null_mut();
      let folder: IShellFolder = SHBindToParent(*id, Some(&raw mut child))?;
      parent.get_or_insert(folder);
      last.push(child.cast_const());
    }
    let parent = parent.ok_or_else(windows::core::Error::empty)?;
    parent.GetUIObjectOf(no_window, &last, None)
  }
}

/// What extensions are told about. It has to outlive them: `WinRAR` keeps the
/// data without a reference to it, and crashes if it is gone by the time one
/// of its items is chosen.
struct About {
  data: Option<IDataObject>,
  folder: Option<Ids>,
  kind: Option<Key>,
}

/// Each extension that isn't part of Windows, by itself: what Windows adds is
/// in our menu already or a click away, and takes far longer to ask.
fn from_others(within: &Path, paths: &[PathBuf]) -> (Vec<Filled>, About) {
  let classes = classes(paths);
  let data = if paths.is_empty() {
    None
  } else {
    ops::data(paths).ok()
  };
  let about = About {
    data,
    folder: Ids::of(&[within.to_path_buf()]).ok(),
    kind: classes
      .first()
      .and_then(|c| Key::open(HKEY_CLASSES_ROOT, c)),
  };
  let mut out: Vec<Filled> = Vec::new();
  for id in handlers(&classes) {
    let first = 1 + out.len() as u32 * EACH;
    if first + EACH > LAST {
      break;
    }
    // One that can't be had is as good as not installed.
    if let Ok(menu) = load(id, &about)
      && let Ok(filled) = Filled::ask(menu, first, first + EACH - 1)
    {
      out.push(filled);
    }
  }
  (out, about)
}

fn load(id: GUID, about: &About) -> Result<IContextMenu> {
  // SAFETY: everything passed outlives the extension.
  unsafe {
    let new: IShellExtInit = CoCreateInstance(&raw const id, None, CLSCTX_INPROC_SERVER)?;
    // The folder only says where we are when nothing is selected.
    let here = about
      .folder
      .as_ref()
      .filter(|_| about.data.is_none())
      .and_then(|f| f.0.first())
      .map(|id| id.cast_const());
    let kind = about.kind.as_ref().map(|k| k.0);
    new.Initialize(here, about.data.as_ref(), kind)?;
    new.cast()
  }
}

/// The registry's names for what is selected, the closest first.
fn classes(paths: &[PathBuf]) -> Vec<String> {
  let Some(first) = paths.first() else {
    return vec![r"Directory\Background".into()];
  };
  let fixed = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect();
  if first.parent().is_none() {
    return fixed(&["Drive", "Folder"]);
  }
  if first.is_dir() {
    return fixed(&["Directory", "Folder", "AllFilesystemObjects"]);
  }
  let mut out = Vec::new();
  if let Some(ext) = first.extension() {
    let ext = format!(".{}", ext.to_string_lossy());
    out.extend(program_of(&ext));
    out.push(format!(r"SystemFileAssociations\{ext}"));
  }
  out.extend(fixed(&["*", "AllFilesystemObjects"]));
  out
}

/// What files with this extension belong to, as the user has chosen.
fn program_of(ext: &str) -> Option<String> {
  let mut name = [0u16; 260];
  let mut len = name.len() as u32;
  // SAFETY: the buffer is passed with its size.
  let found = unsafe {
    AssocQueryStringW(
      ASSOCF_NONE,
      ASSOCSTR_PROGID,
      &HSTRING::from(ext),
      PCWSTR::null(),
      Some(PWSTR(name.as_mut_ptr())),
      &raw mut len,
    )
  };
  found.is_ok().then(|| text(&name))
}

/// The extensions registered for `classes`, without Windows' own and those
/// the user has blocked.
fn handlers(classes: &[String]) -> Vec<GUID> {
  let mut out = Vec::new();
  for class in classes {
    let path = format!(r"{class}\shellex\ContextMenuHandlers");
    let Some(key) = Key::open(HKEY_CLASSES_ROOT, &path) else {
      continue;
    };
    for name in key.children() {
      // The id is the key's name or its value.
      let value = value(HKEY_CLASSES_ROOT, &format!(r"{path}\{name}"), "");
      let ids = [Some(name.trim().to_string()), value];
      let id = ids.into_iter().flatten().find_map(|text| {
        // SAFETY: the text outlives the call.
        let id = unsafe { CLSIDFromString(&HSTRING::from(text.as_str())) }.ok()?;
        Some((id, text))
      });
      if let Some((id, text)) = id
        && !out.contains(&id)
        && is_from_others(&text)
        && !is_blocked(&text)
      {
        out.push(id);
      }
    }
  }
  out
}

fn is_from_others(id: &str) -> bool {
  let server = format!(r"CLSID\{id}\InprocServer32");
  let Some(library) = value(HKEY_CLASSES_ROOT, &server, "") else {
    return false;
  };
  let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
  is_foreign(&library, &windows)
}

/// Whether a library comes neither with Windows nor with what Windows brings.
fn is_foreign(library: &str, windows: &str) -> bool {
  let library = library.trim_matches('"').to_lowercase();
  // Without a folder it is found in Windows' own.
  library.contains('\\')
    && !library.starts_with(&windows.to_lowercase())
    && ![r"\windows defender\", r"\microsoft onedrive\"]
      .iter()
      .any(|own| library.contains(own))
}

/// Windows' Explorer leaves these out too: it is how one turns them off.
fn is_blocked(id: &str) -> bool {
  let list = HSTRING::from(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked");
  [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|root| {
    // SAFETY: only asks whether the value is there.
    unsafe {
      RegGetValueW(
        *root,
        &list,
        &HSTRING::from(id),
        RRF_RT_ANY,
        None,
        None,
        None,
      )
    }
    .is_ok()
  })
}

/// An open registry key.
struct Key(HKEY);

impl Drop for Key {
  fn drop(&mut self) {
    // SAFETY: opened by us, closed once.
    let _ = unsafe { RegCloseKey(self.0) };
  }
}

impl Key {
  fn open(root: HKEY, path: &str) -> Option<Self> {
    let mut key = HKEY::default();
    // SAFETY: the path outlives the call.
    unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &raw mut key) }
      .is_ok()
      .then_some(Self(key))
  }

  fn children(&self) -> Vec<String> {
    let mut out = Vec::new();
    loop {
      let mut name = [0u16; 256];
      let mut len = name.len() as u32;
      // SAFETY: the buffer is passed with its size.
      let next = unsafe {
        RegEnumKeyExW(
          self.0,
          out.len() as u32,
          Some(PWSTR(name.as_mut_ptr())),
          &raw mut len,
          None,
          None,
          None,
          None,
        )
      };
      if next.is_err() {
        return out;
      }
      out.push(text(&name));
    }
  }
}

fn value(root: HKEY, path: &str, name: &str) -> Option<String> {
  let mut out = [0u16; 520];
  let mut bytes = size_of_val(&out) as u32;
  // SAFETY: the buffer is passed with its size.
  let read = unsafe {
    RegGetValueW(
      root,
      &HSTRING::from(path),
      &HSTRING::from(name),
      RRF_RT_REG_SZ,
      None::<*mut REG_VALUE_TYPE>,
      Some(out.as_mut_ptr().cast()),
      Some(&raw mut bytes),
    )
  };
  read.is_ok().then(|| text(&out)).filter(|t| !t.is_empty())
}

/// A menu's text without its access key and shortcut.
fn plain(label: &str) -> String {
  let label = label.split('\t').next().unwrap_or_default();
  let mut out = String::with_capacity(label.len());
  let mut chars = label.chars().peekable();
  while let Some(c) = chars.next() {
    if c != '&' {
      out.push(c);
    } else if chars.next_if_eq(&'&').is_some() {
      out.push('&');
    }
  }
  out.trim().to_string()
}

/// A picture no larger than `most`, centered in a square.
pub fn picture(bitmap: HBITMAP, most: i32) -> Option<(u32, Vec<u8>)> {
  let (w, h, pixels) = raw(bitmap, most)?;
  Some(square(w, h, &pixels))
}

/// How wide and tall a bitmap is, and its pixels from the top: their colors
/// as they are, beside their opacity.
pub fn raw(bitmap: HBITMAP, most: i32) -> Option<(usize, usize, Vec<u8>)> {
  /// A number this small isn't one but stands for one of Windows' own.
  const SYSTEM: isize = 16;
  let handle = bitmap.0 as isize;
  if (-1..SYSTEM).contains(&handle) {
    return None;
  }
  let mut about = BITMAP::default();
  // SAFETY: `about` and `out` are as large as stated; the screen's context is
  // given back.
  let (w, h, mut out) = unsafe {
    let size = size_of::<BITMAP>() as i32;
    if GetObjectW(bitmap.into(), size, Some((&raw mut about).cast())) == 0 {
      return None;
    }
    let (w, h) = (about.bmWidth, about.bmHeight.abs());
    if !(1..=most).contains(&w) || !(1..=most).contains(&h) {
      return None;
    }
    let mut info = BITMAPINFO {
      bmiHeader: BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        // Negative: rows from the top.
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..BITMAPINFOHEADER::default()
      },
      ..BITMAPINFO::default()
    };
    let mut out = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let rows = GetDIBits(
      dc,
      bitmap,
      0,
      h as u32,
      Some(out.as_mut_ptr().cast()),
      &raw mut info,
      DIB_RGB_COLORS,
    );
    ReleaseDC(None, dc);
    if rows != h {
      return None;
    }
    (w as usize, h as usize, out)
  };
  unmixed(&mut out);
  Some((w, h, out))
}

/// Pictures come with their colors multiplied by their opacity, old ones
/// without any.
fn unmixed(pixels: &mut [u8]) {
  let (pixels, _) = pixels.as_chunks_mut::<4>();
  let solid = pixels.iter().all(|p| p[3] == 0);
  for [b, g, r, a] in pixels {
    if solid {
      *a = 255;
    } else if *a != 0 && *a != 255 {
      for c in [b, g, r] {
        *c = (u32::from(*c) * 255 / u32::from(*a)).min(255) as u8;
      }
    }
  }
}

/// In the middle of a square.
fn square(w: usize, h: usize, pixels: &[u8]) -> (u32, Vec<u8>) {
  let (pixels, _) = pixels.as_chunks::<4>();
  let side = w.max(h);
  let (left, top) = ((side - w) / 2, (side - h) / 2);
  let mut out = vec![0u8; side * side * 4];
  for (i, pixel) in pixels.iter().enumerate() {
    let at = ((top + i / w) * side + left + i % w) * 4;
    out[at..at + 4].copy_from_slice(pixel);
  }
  (side as u32, out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn labels_lose_their_access_keys() {
    assert_eq!(plain("Add to &archive...\tCtrl+A"), "Add to archive...");
    assert_eq!(plain("&R && B"), "R & B");
  }

  #[test]
  fn windows_own_libraries_are_told_apart() {
    let windows = r"C:\Windows";
    assert!(is_foreign(r"C:\Program Files\WinRAR\rarext.dll", windows));
    assert!(!is_foreign(r"C:\WINDOWS\system32\twext.dll", windows));
    assert!(!is_foreign("shell32.dll", windows));
    let defender = r#""C:\Program Files\Windows Defender\shellext.dll""#;
    assert!(!is_foreign(defender, windows));
  }

  #[test]
  fn pictures_get_their_colors_back() {
    let mut picture = [64, 0, 0, 128, 0, 0, 255, 255];
    unmixed(&mut picture);
    assert_eq!(picture[0..4], [127, 0, 0, 128], "beside its opacity");
    let (side, out) = square(1, 2, &picture);
    assert_eq!((side, out.len()), (2, 16));
    assert_eq!(out[0..4], picture[0..4]);
    let mut old = [9, 9, 9, 0];
    unmixed(&mut old);
    assert_eq!(old, [9, 9, 9, 255], "from before opacity");
  }
}
