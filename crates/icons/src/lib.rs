//! Windows' own icons for programs and file types. Only resources and the
//! registry are read: no shell extension is loaded into the process.

/// A square picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
  pub side: u32,
  /// Blue, green, red, alpha, from the top left.
  pub bgra: Vec<u8>,
}

/// What Windows knows about a type of file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kind {
  pub icon: Option<Icon>,
  /// Such as "Text Document".
  pub name: String,
}

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
pub use win::{of_kind, of_program, ours, prepare};

#[cfg(not(target_os = "windows"))]
mod other {
  use super::{Icon, Kind};

  pub fn prepare() {}

  #[must_use]
  pub fn of_kind(extension: Option<&str>) -> Kind {
    Kind {
      icon: None,
      name: extension.map_or("File folder".into(), |e| {
        format!("{} File", e.to_uppercase()).trim_start().into()
      }),
    }
  }

  #[must_use]
  pub fn of_program(_path: &str) -> Option<Icon> {
    None
  }

  #[must_use]
  pub fn ours(_number: u16) -> Option<Icon> {
    None
  }
}
#[cfg(not(target_os = "windows"))]
pub use other::{of_kind, of_program, ours, prepare};
