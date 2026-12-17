//! The rows an app has put on its own menu, such as "New private window", and
//! the files it opened last. Windows keeps the first in a file for each app
//! and has no way to ask for another app's, so that file is read: never
//! written, and if it isn't what is expected, there are no such rows.

use windows::Win32::Storage::EnhancedStorage::{
  PKEY_AppUserModel_ID, PKEY_AppUserModel_IsDestListSeparator, PKEY_Title,
};
use windows::Win32::System::Com::StructuredStorage::{
  PropVariantToBoolean, PropVariantToStringAlloc,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream, IStream,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
  ADLT_FREQUENT, ADLT_RECENT, AO_NONE, APPDOCLISTTYPE, ApplicationActivationManager,
  ApplicationDocumentLists, IApplicationActivationManager, IApplicationDocumentLists, IShellItem,
  IShellLinkW, SHCreateMemStream, SHLoadIndirectString, SIGDN, SIGDN_FILESYSPATH,
  SIGDN_NORMALDISPLAY, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{BOOL, GUID, HSTRING, IUnknown, Interface as _, PWSTR, Result, w};

use crate::jump::{Group, Jump, Kind, file_of, names_of};

/// Not more of each group.
const MOST: usize = 8;
const FOOTER: u32 = 0xBABF_FBAB;
/// Windows' name for a link, as it is written in front of one.
const LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);

/// What an app offers, in its order. `app` is its id, or its program where it
/// has none.
#[must_use]
pub fn jumps(app: &str, program: &str) -> Vec<Group> {
  icons::prepare();
  let names = names_of(app, program, |name| std::env::var(name).ok());
  let folder = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
  let folder = folder.map(|f| f.join(r"Microsoft\Windows\Recent\CustomDestinations"));
  for name in &names {
    let Some(file) = folder.as_ref().map(|f| f.join(file_of(name))) else {
      break;
    };
    if let Ok(bytes) = std::fs::read(file) {
      return read(&bytes, name).unwrap_or_default();
    }
  }
  // It didn't make a menu of its own: Windows shows what it opened last.
  let recent = names.iter().map(|name| opened(name, ADLT_RECENT));
  let recent = recent.flatten().find(|all| !all.is_empty());
  let recent = recent.map(|rows| Group {
    kind: Kind::Recent,
    rows,
  });
  recent.into_iter().collect()
}

/// The numbers are little-endian; links are written by Windows' own hand.
struct Reader(IStream);

impl Reader {
  fn bytes<const N: usize>(&self) -> Option<[u8; N]> {
    let (mut to, mut got) = ([0u8; N], 0);
    // SAFETY: the buffer goes with its length.
    let read = unsafe {
      let to = to.as_mut_ptr().cast();
      self.0.Read(to, N as u32, Some(&raw mut got))
    };
    (read.is_ok() && got as usize == N).then_some(to)
  }

  fn number(&self) -> Option<u32> {
    self.bytes().map(u32::from_le_bytes)
  }

  fn name(&self) -> Option<String> {
    let len = u16::from_le_bytes(self.bytes()?);
    let units = (0..len).map(|_| self.bytes().map(u16::from_le_bytes));
    Some(String::from_utf16_lossy(
      &units.collect::<Option<Vec<_>>>()?,
    ))
  }

  /// So many of them. None if there is something else.
  fn links(&self) -> Option<Vec<(String, Jump)>> {
    let many = self.number()?;
    let mut all = Vec::new();
    for _ in 0..many {
      let b = self.bytes::<16>()?;
      let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
      let is = GUID {
        data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        data2: word(4),
        data3: word(6),
        data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
      };
      if is != LINK {
        return None;
      }
      // SAFETY: Windows' own link reads itself, and stops at its end.
      let link = unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistStream>().ok()?.Load(&self.0).ok()?;
        link
      };
      all.extend(jump(&link));
    }
    Some(all)
  }
}

fn read(bytes: &[u8], app: &str) -> Option<Vec<Group>> {
  // SAFETY: makes a copy of the bytes.
  let from = Reader(unsafe { SHCreateMemStream(Some(bytes)) }?);
  let (version, many, _) = (from.number()?, from.number()?, from.number()?);
  if version != 2 {
    return None;
  }
  let mut all = Vec::new();
  for _ in 0..many.min(32) {
    let group = match from.number()? {
      0 => from.name().and_then(|name| {
        let name = spoken(&name);
        Some((Kind::Named(name), from.links()?))
      }),
      1 => from.number().map(|which| {
        let (kind, list) = if which == 1 {
          (Kind::Frequent, ADLT_FREQUENT)
        } else {
          (Kind::Recent, ADLT_RECENT)
        };
        (kind, opened(app, list).unwrap_or_default())
      }),
      2 => from.links().map(|rows| (Kind::Tasks, rows)),
      _ => None,
    };
    // After something unknown nothing is where it should be.
    let Some((kind, mut rows)) = group else { break };
    rows.truncate(MOST);
    if !rows.is_empty() {
      all.push(Group { kind, rows });
    }
    if from.number() != Some(FOOTER) {
      break;
    }
  }
  Some(all)
}

/// The files an app opened last, or most. This one Windows can be asked.
fn opened(app: &str, which: APPDOCLISTTYPE) -> Option<Vec<(String, Jump)>> {
  // SAFETY: plain COM calls on a thread with COM.
  unsafe {
    let lists: IApplicationDocumentLists =
      CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER).ok()?;
    lists.SetAppID(&HSTRING::from(app)).ok()?;
    let all: IObjectArray = lists.GetList(which, MOST as u32).ok()?;
    let each = (0..all.GetCount().ok()?).filter_map(|i| {
      let one: IUnknown = all.GetAt(i).ok()?;
      if let Ok(link) = one.cast::<IShellLinkW>() {
        return jump(&link);
      }
      let item: IShellItem = one.cast().ok()?;
      let text = |how: SIGDN| item.GetDisplayName(how).ok().map(taken);
      Some((
        text(SIGDN_NORMALDISPLAY)?,
        Jump::File(text(SIGDN_FILESYSPATH)?),
      ))
    });
    Some(each.collect())
  }
}

/// The text, and frees it.
fn taken(text: PWSTR) -> String {
  // SAFETY: Windows gave it to us, whole, to be freed.
  unsafe {
    let said = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.as_ptr().cast()));
    said
  }
}

/// Words that may be kept in a program's file, in the user's language.
fn spoken(name: &str) -> String {
  if !name.starts_with('@') {
    return name.into();
  }
  let mut said = [0u16; 256];
  // SAFETY: the buffer goes with its length.
  let found = unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut said, None) };
  found.map_or_else(|_| String::new(), |()| super::text(&said))
}

fn expanded(path: &str) -> String {
  let mut whole = [0u16; 1024];
  // SAFETY: the buffer goes with its length.
  let len = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(path), Some(&mut whole)) };
  if len == 0 || len as usize > whole.len() {
    return path.into();
  }
  super::text(&whole)
}

/// What a link is called and does. None for a line between them.
fn jump(link: &IShellLinkW) -> Option<(String, Jump)> {
  // SAFETY: plain COM calls. The buffers go with their lengths.
  unsafe {
    let store: IPropertyStore = link.cast().ok()?;
    let of = |key| {
      let value = store.GetValue(&raw const key).ok()?;
      let text = PropVariantToStringAlloc(&raw const value).ok()?;
      Some(taken(text)).filter(|t| !t.is_empty())
    };
    let key = PKEY_AppUserModel_IsDestListSeparator;
    if store
      .GetValue(&raw const key)
      .is_ok_and(|v| PropVariantToBoolean(&raw const v).is_ok_and(BOOL::as_bool))
    {
      return None;
    }
    let mut text = [0u16; 1024];
    let title = of(PKEY_Title).map(|t| spoken(&t));
    let title = title.filter(|t| !t.trim().is_empty()).or_else(|| {
      link.GetDescription(&mut text).ok()?;
      Some(spoken(&super::text(&text))).filter(|t| !t.trim().is_empty())
    })?;
    let mut read = |get: &dyn Fn(&mut [u16]) -> Result<()>| {
      text.fill(0);
      get(&mut text).map_or_else(|_| String::new(), |()| super::text(&text))
    };
    // 4: as it is written, without looking for it.
    let program = read(&|to| link.GetPath(to, std::ptr::null_mut(), 4));
    let args = read(&|to| link.GetArguments(to));
    let folder = read(&|to| link.GetWorkingDirectory(to));
    let does = if program.is_empty() {
      Jump::App {
        id: of(PKEY_AppUserModel_ID)?,
        args,
      }
    } else {
      Jump::Run {
        program: expanded(&program),
        args: expanded(&args),
        folder: expanded(&folder),
      }
    };
    Some((title, does))
  }
}

/// Does what a row says. `program` opens the files, if it is known.
///
/// # Errors
/// In words for the user.
pub fn jump_to(jump: &Jump, program: &str) -> std::result::Result<(), String> {
  icons::prepare();
  let run = |program: &str, args: &str, folder: &str| {
    let texts = [program, args, folder].map(HSTRING::from);
    // SAFETY: the texts live through the call.
    let done = unsafe {
      ShellExecuteW(
        None,
        w!("open"),
        &texts[0],
        &texts[1],
        &texts[2],
        SW_SHOWNORMAL,
      )
    };
    match done.0 as usize {
      // The user said no to its question.
      5 => Ok(()),
      n if n <= 32 => Err(format!("Windows could not open it (error {n}).")),
      _ => Ok(()),
    }
  };
  match jump {
    Jump::Run {
      program,
      args,
      folder,
    } => run(program, args, folder),
    Jump::File(path) if program.is_empty() => run(path, "", ""),
    Jump::File(path) => run(program, &format!("\"{path}\""), ""),
    Jump::App { id, args } => {
      // SAFETY: plain COM calls; the texts live through them.
      let done = unsafe {
        CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL).and_then(
          |apps: IApplicationActivationManager| {
            apps.ActivateApplication(&HSTRING::from(id), &HSTRING::from(args), AO_NONE)
          },
        )
      };
      done.map(|_| ()).map_err(|e| e.message())
    }
  }
}
