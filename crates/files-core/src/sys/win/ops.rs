//! File work, all of it done by Windows' own engine: its conflict and
//! progress dialogs, its Recycle Bin, its admin prompt.

use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_CANCELLED, GlobalFree, HGLOBAL};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows::Win32::System::Com::{
  CLSCTX_ALL, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0,
  TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
  DROPEFFECT_COPY, DROPEFFECT_MOVE, OleFlushClipboard, OleGetClipboard, OleSetClipboard,
  ReleaseStgMedium,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
  BHID_DataObject, CFSTR_PREFERREDDROPEFFECT, FILEOPERATION_FLAGS, FOF_ALLOWUNDO,
  FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING,
  FOFX_ADDUNDORECORD, FOFX_RECYCLEONDELETE, FOFX_SHOWELEVATIONPROMPT, FileOperation,
  IFileOperation, ILFree, IShellItem, IShellItemArray, OAIF_ALLOW_REGISTRATION, OAIF_EXEC,
  OPENASINFO, SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHCreateShellItemArrayFromIDLists,
  SHELLEXECUTEINFOW, SHMultiFileProperties, SHOP_FILEPATH, SHObjectProperties,
  SHOpenFolderAndSelectItems, SHOpenWithDialog, SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, Interface as _, PCWSTR, Result};

use super::{linger, wide};
use crate::helper::say;
use crate::job::{Job, Word};

/// Shell ids of paths, freed with it.
pub struct Ids(pub Vec<*mut ITEMIDLIST>);

impl Drop for Ids {
  fn drop(&mut self) {
    for id in &self.0 {
      // SAFETY: allocated by the shell for us, freed once.
      unsafe { ILFree(Some(*id)) };
    }
  }
}

impl Ids {
  pub fn of(paths: &[PathBuf]) -> Result<Self> {
    let mut ids = Self(Vec::with_capacity(paths.len()));
    for p in paths {
      let mut id = std::ptr::null_mut();
      // SAFETY: the path outlives the call; the id is owned by `ids`.
      unsafe { SHParseDisplayName(&wide(p), None, &raw mut id, 0, None)? };
      ids.0.push(id);
    }
    Ok(ids)
  }

  fn items(&self) -> Result<IShellItemArray> {
    let ids: Vec<_> = self.0.iter().map(|i| i.cast_const()).collect();
    // SAFETY: the ids live as long as `self`; the array copies them.
    unsafe { SHCreateShellItemArrayFromIDLists(&ids) }
  }
}

/// Files as other programs take them, in every format Explorer offers.
pub fn data(paths: &[PathBuf]) -> Result<IDataObject> {
  let items = Ids::of(paths)?.items()?;
  // SAFETY: plain COM call on a live object.
  unsafe { items.BindToHandler(None, &BHID_DataObject) }
}

fn item(path: &Path) -> Result<IShellItem> {
  // SAFETY: the path outlives the call.
  unsafe { SHCreateItemFromParsingName(&wide(path), None) }
}

/// Has the engine do what `plan` asks for. Its dialogs get no owner: an
/// owner in another process would tie our window's input to theirs.
fn with_engine(
  extra: FILEOPERATION_FLAGS,
  plan: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<()> {
  let usual = FOF_ALLOWUNDO
    | FOF_NOCONFIRMMKDIR
    | FOF_WANTNUKEWARNING
    | FOFX_ADDUNDORECORD
    | FOFX_RECYCLEONDELETE
    | FOFX_SHOWELEVATIONPROMPT;
  run(usual | extra, plan)
}

fn run(flags: FILEOPERATION_FLAGS, plan: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<()> {
  // SAFETY: plain COM calls on an object that lives to the end.
  unsafe {
    let engine: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    engine.SetOperationFlags(flags)?;
    plan(&engine)?;
    engine.PerformOperations()
  }
}

/// Copies into the folder a file is already in become "name - Copy".
fn collisions(paths: &[PathBuf], to: &Path) -> FILEOPERATION_FLAGS {
  if paths.iter().any(|p| p.parent() == Some(to)) {
    FOF_RENAMEONCOLLISION
  } else {
    FILEOPERATION_FLAGS(0)
  }
}

pub fn perform(job: &Job) -> Result<()> {
  // SAFETY: COM calls on live objects, with text that outlives them.
  unsafe {
    match job {
      Job::Drag(_) | Job::Offers { .. } | Job::Facts(_) => Ok(()),
      Job::Copy { paths, to } => {
        let (items, dest) = (Ids::of(paths)?.items()?, item(to)?);
        with_engine(collisions(paths, to), |e| e.CopyItems(&items, &dest))
      }
      Job::Move { paths, to } => {
        let (items, dest) = (Ids::of(paths)?.items()?, item(to)?);
        with_engine(FILEOPERATION_FLAGS(0), |e| e.MoveItems(&items, &dest))
      }
      Job::Recycle(paths) => {
        let items = Ids::of(paths)?.items()?;
        with_engine(FILEOPERATION_FLAGS(0), |e| e.DeleteItems(&items))
      }
      Job::Erase(paths) => {
        let items = Ids::of(paths)?.items()?;
        // The user was asked already. Windows still shows its progress, and
        // what is in the way: a file in use, or one for administrators.
        let flags = FOF_NOCONFIRMATION | FOFX_SHOWELEVATIONPROMPT;
        run(flags, |e| e.DeleteItems(&items))
      }
      Job::Rename { path, name } => {
        let (it, name) = (item(path)?, wide(Path::new(name)));
        with_engine(FILEOPERATION_FLAGS(0), |e| e.RenameItem(&it, &name, None))
      }
      Job::NewFolder { within, name } => {
        let (dest, name) = (item(within)?, wide(Path::new(name)));
        with_engine(FOF_RENAMEONCOLLISION, |e| {
          e.NewItem(
            &dest,
            FILE_ATTRIBUTE_DIRECTORY.0,
            &name,
            PCWSTR::null(),
            None,
          )
        })
      }
      Job::NewFile { within, name } => {
        let (dest, name) = (item(within)?, wide(Path::new(name)));
        with_engine(FOF_RENAMEONCOLLISION, |e| {
          e.NewItem(&dest, FILE_ATTRIBUTE_NORMAL.0, &name, PCWSTR::null(), None)
        })
      }
      Job::Open(path) => match super::facts::folder_behind(path) {
        // Windows would show it in its own Explorer.
        Some(folder) => {
          say(&Word::Folder(folder));
          Ok(())
        }
        None => open(path),
      },
      Job::OpenWith(path) => open_with(path),
      Job::Properties(paths) => properties(paths),
      Job::Terminal(path) => terminal(path),
      Job::Reveal(path) => {
        let ids = Ids::of(std::slice::from_ref(path))?;
        ids
          .0
          .first()
          .map_or(Ok(()), |id| SHOpenFolderAndSelectItems(*id, None, 0))
      }
      // Tried without touching the clipboard.
      Job::Keep { .. } if std::env::var_os("FILES_DRY").is_some() => Ok(()),
      Job::Keep { paths, cut } => keep(paths, *cut),
      Job::Paste(to) => paste(to),
    }
  }
}

/// The sheet belongs to this process, which therefore stays as long as it.
fn properties(paths: &[PathBuf]) -> Result<()> {
  // SAFETY: the path or the data outlives the call.
  unsafe {
    if let [one] = paths {
      if !SHObjectProperties(None, SHOP_FILEPATH, &wide(one), PCWSTR::null()).as_bool() {
        return Err(Error::from_win32());
      }
    } else {
      SHMultiFileProperties(&data(paths)?, 0)?;
    }
  }
  linger::until_closed(Duration::from_secs(10), || false);
  Ok(())
}

/// Windows Terminal where there is one, else PowerShell.
fn terminal(path: &Path) -> Result<()> {
  let start = |program: &str, args: &[&str]| {
    std::process::Command::new(program)
      .args(args)
      .current_dir(path)
      .spawn()
  };
  start("wt.exe", &["-d", "."])
    .or_else(|_| start("powershell.exe", &[]))
    .map(drop)
    .map_err(Error::from)
}

/// Asks with which program, and opens it. The verb `openas` only knows files
/// that no program is there for yet.
fn open_with(path: &Path) -> Result<()> {
  let file = wide(path);
  let info = OPENASINFO {
    pcszFile: PCWSTR(file.as_ptr()),
    pcszClass: PCWSTR::null(),
    oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
  };
  // SAFETY: the path outlives the call.
  let asked = unsafe { SHOpenWithDialog(None, &raw const info) };
  match asked {
    Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(()),
    other => other,
  }
}

fn open(path: &Path) -> Result<()> {
  let file = wide(path);
  let within = path.parent().map(wide).unwrap_or_default();
  let mut info = SHELLEXECUTEINFOW {
    cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
    // This process ends right after.
    fMask: SEE_MASK_NOASYNC,
    lpFile: PCWSTR(file.as_ptr()),
    lpDirectory: PCWSTR(within.as_ptr()),
    nShow: SW_SHOWNORMAL.0,
    ..SHELLEXECUTEINFOW::default()
  };
  // SAFETY: the text outlives the call.
  unsafe { ShellExecuteExW(&raw mut info) }
}

/// The format that says whether files were cut or copied.
fn preference() -> FORMATETC {
  // SAFETY: registers a name, or finds it registered.
  let format = unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) };
  FORMATETC {
    cfFormat: format as u16,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
  }
}

fn keep(paths: &[PathBuf], cut: bool) -> Result<()> {
  let data = data(paths)?;
  let effect = if cut {
    DROPEFFECT_MOVE
  } else {
    DROPEFFECT_COPY
  };
  // SAFETY: the block holds the one number written to it, and belongs to
  // the data object once that took it.
  unsafe {
    let block: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>())?;
    let at = GlobalLock(block).cast::<u32>();
    if !at.is_null() {
      at.write(effect.0);
    }
    let _ = GlobalUnlock(block);
    let medium = STGMEDIUM {
      tymed: TYMED_HGLOBAL.0 as u32,
      u: STGMEDIUM_0 { hGlobal: block },
      pUnkForRelease: std::mem::ManuallyDrop::new(None),
    };
    if let Err(e) = data.SetData(&preference(), &raw const medium, true) {
      let _ = GlobalFree(Some(block));
      return Err(e);
    }
    OleSetClipboard(&data)?;
    // Leaves the data itself there: this process ends now.
    OleFlushClipboard()
  }
}

fn paste(to: &Path) -> Result<()> {
  // SAFETY: the medium is released after its one number was read.
  unsafe {
    let data = OleGetClipboard()?;
    let mut cut = false;
    if let Ok(mut medium) = data.GetData(&preference()) {
      let at = GlobalLock(medium.u.hGlobal).cast::<u32>();
      if !at.is_null() {
        cut = at.read_unaligned() & DROPEFFECT_MOVE.0 != 0;
        let _ = GlobalUnlock(medium.u.hGlobal);
      }
      ReleaseStgMedium(&raw mut medium);
    }
    let (items, dest) = (data.cast::<windows::core::IUnknown>()?, item(to)?);
    if cut {
      with_engine(FILEOPERATION_FLAGS(0), |e| e.MoveItems(&items, &dest))?;
      // They aren't where the clipboard says anymore.
      OleSetClipboard(None)
    } else {
      // Pasted where they came from, they get names of their own.
      with_engine(copies_of(&data, to), |e| e.CopyItems(&items, &dest))
    }
  }
}

fn copies_of(data: &IDataObject, to: &Path) -> FILEOPERATION_FLAGS {
  let first = || -> Result<PathBuf> {
    // SAFETY: COM calls on live objects; the text is freed after its use.
    unsafe {
      let items: IShellItemArray =
        windows::Win32::UI::Shell::SHCreateShellItemArrayFromDataObject(data)?;
      let item = items.GetItemAt(0)?;
      let name = item.GetDisplayName(windows::Win32::UI::Shell::SIGDN_FILESYSPATH)?;
      let path = PathBuf::from(String::from_utf16_lossy(name.as_wide()));
      windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
      Ok(path)
    }
  };
  first().map_or(FILEOPERATION_FLAGS(0), |p| collisions(&[p], to))
}
