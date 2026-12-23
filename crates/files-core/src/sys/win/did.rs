//! Listens to Windows' engine: what became of every file it was given. That
//! is what can be taken back (see [`crate::past`]).

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
  IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, PCWSTR, Ref, Result, implement};

use crate::past::Step;
use crate::path::same;

/// Which of the engine's reports count: it also tells of what is inside the
/// folders it was given.
pub enum Asked {
  /// What comes to this folder.
  Into(PathBuf),
  /// What happens to just these.
  These(Vec<PathBuf>),
}

#[derive(Default)]
pub struct Did {
  pub steps: Vec<Step>,
  /// Took the place of something else, or went for good.
  pub stay: usize,
}

#[implement(IFileOperationProgressSink)]
pub struct Listener {
  asked: Asked,
  did: Rc<RefCell<Did>>,
  /// What there was already where something was to come.
  there: RefCell<HashSet<PathBuf>>,
}

pub fn path_of(item: &IShellItem) -> Option<PathBuf> {
  // SAFETY: the text is copied, then freed as it was allocated.
  unsafe {
    let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = String::from_utf16_lossy(name.as_wide());
    CoTaskMemFree(Some(name.0.cast()));
    Some(path.into())
  }
}

fn path_in(item: &Ref<'_, IShellItem>) -> Option<PathBuf> {
  item.as_ref().and_then(path_of)
}

/// Whether it is what the Recycle Bin keeps.
fn is_binned(path: &Path) -> bool {
  path
    .components()
    .any(|c| matches!(c, Component::Normal(name) if name.eq_ignore_ascii_case("$Recycle.Bin")))
}

impl Listener {
  pub fn new(asked: Asked) -> (Self, Rc<RefCell<Did>>) {
    let did = Rc::new(RefCell::new(Did::default()));
    let new = Self {
      asked: match asked {
        // As the engine will spell it.
        Asked::Into(to) => Asked::Into(
          super::ops::item(&to)
            .ok()
            .and_then(|i| path_of(&i))
            .unwrap_or(to),
        ),
        these @ Asked::These(_) => these,
      },
      did: did.clone(),
      there: RefCell::default(),
    };
    (new, did)
  }

  fn counts(&self, item: &Path, to: Option<&Path>) -> bool {
    match &self.asked {
      Asked::Into(folder) => to.is_some_and(|to| same(to, folder)),
      Asked::These(these) => these.iter().any(|t| same(t, item)),
    }
  }

  /// Something is about to come to `folder`.
  fn comes(&self, item: Option<PathBuf>, folder: Option<PathBuf>, name: PCWSTR) {
    let (Some(item), Some(folder)) = (item, folder) else {
      return;
    };
    if !self.counts(&item, Some(&folder)) {
      return;
    }
    // SAFETY: a null pointer, or text of the engine's for this call.
    let name = (!name.is_null()).then(|| unsafe { String::from_utf16_lossy(name.as_wide()) });
    let name = name.filter(|n| !n.is_empty()).map(PathBuf::from);
    let Some(name) = name.or_else(|| item.file_name().map(PathBuf::from)) else {
      return;
    };
    let to = folder.join(name);
    if !same(&to, &item) && std::fs::symlink_metadata(&to).is_ok() {
      self.there.borrow_mut().insert(to);
    }
  }

  fn came(&self, moved: bool, item: Option<PathBuf>, done: HRESULT, new: Option<PathBuf>) {
    let (Some(from), Some(to), true) = (item, new, done.is_ok()) else {
      return;
    };
    if !self.counts(&from, to.parent()) {
      return;
    }
    let mut did = self.did.borrow_mut();
    if self.there.borrow().iter().any(|t| same(t, &to)) {
      did.stay += 1;
    } else if !moved || is_binned(&from) {
      did.steps.push(Step::Made(to));
    } else if from != to {
      did.steps.push(Step::Moved { from, to });
    }
  }
}

impl IFileOperationProgressSink_Impl for Listener_Impl {
  fn StartOperations(&self) -> Result<()> {
    Ok(())
  }

  fn FinishOperations(&self, _: HRESULT) -> Result<()> {
    Ok(())
  }

  fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
    Ok(())
  }

  fn PostRenameItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    _: &PCWSTR,
    done: HRESULT,
    new: Ref<'_, IShellItem>,
  ) -> Result<()> {
    self.came(true, path_in(&item), done, path_in(&new));
    Ok(())
  }

  fn PreMoveItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    to: Ref<'_, IShellItem>,
    name: &PCWSTR,
  ) -> Result<()> {
    self.comes(path_in(&item), path_in(&to), *name);
    Ok(())
  }

  fn PostMoveItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    _: Ref<'_, IShellItem>,
    _: &PCWSTR,
    done: HRESULT,
    new: Ref<'_, IShellItem>,
  ) -> Result<()> {
    self.came(true, path_in(&item), done, path_in(&new));
    Ok(())
  }

  fn PreCopyItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    to: Ref<'_, IShellItem>,
    name: &PCWSTR,
  ) -> Result<()> {
    self.comes(path_in(&item), path_in(&to), *name);
    Ok(())
  }

  fn PostCopyItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    _: Ref<'_, IShellItem>,
    _: &PCWSTR,
    done: HRESULT,
    new: Ref<'_, IShellItem>,
  ) -> Result<()> {
    self.came(false, path_in(&item), done, path_in(&new));
    Ok(())
  }

  fn PreDeleteItem(&self, _: u32, _: Ref<'_, IShellItem>) -> Result<()> {
    Ok(())
  }

  fn PostDeleteItem(
    &self,
    _: u32,
    item: Ref<'_, IShellItem>,
    done: HRESULT,
    new: Ref<'_, IShellItem>,
  ) -> Result<()> {
    let Some(from) = path_in(&item) else {
      return Ok(());
    };
    if done.is_ok() && self.counts(&from, None) {
      let mut did = self.did.borrow_mut();
      match path_in(&new) {
        Some(bin) => did.steps.push(Step::Binned { from, bin }),
        None => did.stay += 1,
      }
    }
    Ok(())
  }

  fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
    Ok(())
  }

  fn PostNewItem(
    &self,
    _: u32,
    _: Ref<'_, IShellItem>,
    _: &PCWSTR,
    _: &PCWSTR,
    _: u32,
    done: HRESULT,
    new: Ref<'_, IShellItem>,
  ) -> Result<()> {
    if done.is_ok()
      && let Some(at) = path_in(&new)
    {
      self.did.borrow_mut().steps.push(Step::Made(at));
    }
    Ok(())
  }

  fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
    Ok(())
  }

  fn ResetTimer(&self) -> Result<()> {
    Ok(())
  }

  fn PauseTimer(&self) -> Result<()> {
    Ok(())
  }

  fn ResumeTimer(&self) -> Result<()> {
    Ok(())
  }
}
