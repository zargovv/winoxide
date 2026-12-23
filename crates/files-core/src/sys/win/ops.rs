//! File work, all of it done by Windows' own engine: its conflict and
//! progress dialogs, its Recycle Bin, its admin prompt.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, ERROR_CANCELLED, GlobalFree, HGLOBAL};
use windows::Win32::Storage::FileSystem::{
  FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0,
  TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{GetClipboardSequenceNumber, RegisterClipboardFormatW};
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
  IFileOperation, IFileOperationProgressSink, ILFree, IShellItem, IShellItemArray,
  OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SEE_MASK_NOASYNC, SHCreateItemFromParsingName,
  SHCreateShellItemArrayFromIDLists, SHELLEXECUTEINFOW, SHMultiFileProperties, SHOP_FILEPATH,
  SHObjectProperties, SHOpenFolderAndSelectItems, SHOpenWithDialog, SHParseDisplayName,
  ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, Interface as _, PCWSTR, Result};

use super::did::{Asked, Listener};
use super::{linger, wide};
use crate::helper::say;
use crate::job::{Job, Word};
use crate::past::Step;
use crate::path::same;
use crate::renames;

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

  pub fn items(&self) -> Result<IShellItemArray> {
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

pub fn item(path: &Path) -> Result<IShellItem> {
  // SAFETY: the path outlives the call.
  unsafe { SHCreateItemFromParsingName(&wide(path), None) }
}

/// Has the engine do what `plan` asks for. Its dialogs get no owner: an
/// owner in another process would tie our window's input to theirs.
fn with_engine(
  extra: FILEOPERATION_FLAGS,
  asked: Asked,
  plan: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<()> {
  heard(usual() | extra, asked, plan).map(drop)
}

/// The same, telling the window what was done, so that it can be taken back.
fn heard(
  flags: FILEOPERATION_FLAGS,
  asked: Asked,
  plan: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<bool> {
  let (listener, did) = Listener::new(asked);
  let listener: IFileOperationProgressSink = listener.into();
  let done = run(flags, |engine| {
    // SAFETY: the engine keeps the listener for as long as it needs it.
    unsafe { engine.Advise(&listener)? };
    plan(engine)
  });
  // Even if it failed: some of it may have been done.
  let did = did.take();
  for step in did.steps {
    say(&Word::Did(step));
  }
  if did.stay > 0 {
    say(&Word::Stay(did.stay));
  }
  done
}

fn usual() -> FILEOPERATION_FLAGS {
  FOF_ALLOWUNDO
    | FOF_NOCONFIRMMKDIR
    | FOF_WANTNUKEWARNING
    | FOFX_ADDUNDORECORD
    | FOFX_RECYCLEONDELETE
    | FOFX_SHOWELEVATIONPROMPT
}

/// Whether all of it was done: something may have been skipped or called off.
fn run(
  flags: FILEOPERATION_FLAGS,
  plan: impl FnOnce(&IFileOperation) -> Result<()>,
) -> Result<bool> {
  // SAFETY: plain COM calls on an object that lives to the end.
  unsafe {
    let engine: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    engine.SetOperationFlags(flags)?;
    plan(&engine)?;
    engine.PerformOperations()?;
    Ok(!engine.GetAnyOperationsAborted()?.as_bool())
  }
}

/// Copies into the folder a file is already in become "name - Copy".
fn collisions(paths: &[PathBuf], to: &Path) -> FILEOPERATION_FLAGS {
  let there = |p: &PathBuf| p.parent().is_some_and(|p| same(p, to));
  if paths.iter().any(there) {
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
        let asked = Asked::Into(to.clone());
        with_engine(collisions(paths, to), asked, |e| e.CopyItems(&items, &dest))
      }
      Job::Move { paths, to } => {
        let (items, dest) = (Ids::of(paths)?.items()?, item(to)?);
        let asked = Asked::Into(to.clone());
        with_engine(FILEOPERATION_FLAGS(0), asked, |e| {
          e.MoveItems(&items, &dest)
        })
      }
      Job::Recycle(paths) => {
        let items = Ids::of(paths)?.items()?;
        let asked = Asked::These(paths.clone());
        with_engine(FILEOPERATION_FLAGS(0), asked, |e| e.DeleteItems(&items))
      }
      Job::Erase(paths) => {
        let items = Ids::of(paths)?.items()?;
        // The user was asked already. Windows still shows its progress, and
        // what is in the way: a file in use, or one for administrators.
        let flags = FOF_NOCONFIRMATION | FOFX_SHOWELEVATIONPROMPT;
        run(flags, |e| e.DeleteItems(&items)).map(drop)
      }
      Job::Rename { path, name } => {
        let (it, name) = (item(path)?, wide(Path::new(name)));
        let asked = Asked::These(vec![path.clone()]);
        with_engine(FILEOPERATION_FLAGS(0), asked, |e| {
          e.RenameItem(&it, &name, None)
        })
      }
      Job::RenameAll(all) => told(rename_all(all)?, all.len()),
      Job::NewFolder { within, name } => new_item(within, name, FILE_ATTRIBUTE_DIRECTORY),
      Job::NewFile { within, name } => new_item(within, name, FILE_ATTRIBUTE_NORMAL),
      Job::Undo(steps) => take_back(steps),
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

fn new_item(within: &Path, name: &OsStr, kind: FILE_FLAGS_AND_ATTRIBUTES) -> Result<()> {
  let (dest, name) = (item(within)?, wide(Path::new(name)));
  let asked = Asked::Into(within.into());
  with_engine(FOF_RENAMEONCOLLISION, asked, |e| {
    // SAFETY: the name outlives the call, and there is no template.
    unsafe { e.NewItem(&dest, kind.0, &name, PCWSTR::null(), None) }
  })
}

/// How many weren't there.
fn rename_all(all: &[(PathBuf, OsString)]) -> Result<usize> {
  let mut gone = 0;
  for part in renames::parts(all) {
    let found = part.iter().filter_map(|(at, name)| {
      let it = item(at).ok()?;
      Some((it, wide(Path::new(name)), at))
    });
    let found: Vec<_> = found.collect();
    gone += part.len() - found.len();
    let asked = found.iter().map(|(_, _, at)| (*at).clone()).collect();
    if !found.is_empty() {
      with_engine(FILEOPERATION_FLAGS(0), Asked::These(asked), |engine| {
        for (it, name, _) in &found {
          // SAFETY: COM calls on live objects, with text that outlives them.
          unsafe { engine.RenameItem(it, name, None)? };
        }
        Ok(())
      })?;
    }
  }
  Ok(gone.min(all.len()))
}

/// What isn't there anymore is left out, and told.
fn take_back(steps: &[Step]) -> Result<()> {
  let turned = |step: &Step| match step {
    Step::Moved { from, to } if from.parent() == to.parent() => {
      Some((to.clone(), from.file_name()?.to_owned()))
    }
    _ => None,
  };
  let names: Vec<_> = steps.iter().filter_map(turned).collect();
  let mut gone = rename_all(&names)?;
  let rest: Vec<&Step> = steps.iter().filter(|s| turned(s).is_none()).collect();
  let left = rest.iter().rev().filter_map(|step| {
    let at = match step {
      Step::Made(at) | Step::Moved { to: at, .. } | Step::Binned { bin: at, .. } => at,
    };
    Some((step, at, item(at).ok()?))
  });
  let left: Vec<_> = left.collect();
  gone += rest.len() - left.len();
  if !left.is_empty() {
    let these = left.iter().map(|(_, at, _)| (*at).clone()).collect();
    heard(usual(), Asked::These(these), |engine| {
      for (step, _, it) in &left {
        match step {
          // SAFETY: COM calls on live objects.
          Step::Made(_) => unsafe { engine.DeleteItem(it, None)? },
          // Windows keeps its note of where a file in the Recycle Bin came
          // from until that is emptied, as after its own Restore.
          Step::Moved { from, .. } | Step::Binned { from, .. } => back(engine, it, from)?,
        }
      }
      Ok(())
    })?;
  }
  told(gone, steps.len())
}

fn told(gone: usize, all: usize) -> Result<()> {
  let why = match gone {
    0 => return Ok(()),
    _ if gone == all => "What it was about isn't there anymore".to_string(),
    _ => format!("{gone} of {all} aren't there anymore"),
  };
  Err(Error::new(E_FAIL, why))
}

/// Has `it` be at `was` again, under the name it had.
fn back(engine: &IFileOperation, it: &IShellItem, was: &Path) -> Result<()> {
  let nowhere = || Error::from(E_INVALIDARG);
  let (folder, name) = (was.parent().ok_or_else(nowhere)?, was.file_name());
  let name = wide(Path::new(name.ok_or_else(nowhere)?));
  // SAFETY: COM calls on live objects, with text that outlives them.
  unsafe { engine.MoveItem(it, &item(folder)?, &name, None) }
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
  // Started as a program of ours, PowerShell would get our input, which is
  // closed, and end at once.
  start("wt.exe", &["-d", "."])
    .map(drop)
    .or_else(|_| launch(Path::new("powershell.exe"), path))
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
  launch(path, path.parent().unwrap_or(Path::new("")))
}

fn launch(what: &Path, within: &Path) -> Result<()> {
  let (file, within) = (wide(what), wide(within));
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
    let turn = GetClipboardSequenceNumber();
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
      let asked = Asked::Into(to.into());
      let all = heard(usual(), asked, |e| e.MoveItems(&items, &dest))?;
      // They aren't where the clipboard says anymore. What was left behind
      // can still be pasted, and so can what was copied meanwhile.
      if all && GetClipboardSequenceNumber() == turn {
        OleSetClipboard(None)
      } else {
        Ok(())
      }
    } else {
      // Pasted where they came from, they get names of their own.
      let asked = Asked::Into(to.into());
      with_engine(copies_of(&data, to), asked, |e| e.CopyItems(&items, &dest))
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
