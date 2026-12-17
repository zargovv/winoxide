//! The system itself: workers that watch it and actions that change it.

use std::fmt::Write as _;

use crate::action::Failure;

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
pub use win::{open, perform, perform_elevated, start, urgent};

#[cfg(not(target_os = "windows"))]
mod other;
#[cfg(not(target_os = "windows"))]
pub use other::{open, perform, perform_elevated, start, urgent};

/// Whether a file is still there. May wait for the disk.
///
/// # Errors
/// If it isn't.
pub fn there(path: &str) -> Result<(), Failure> {
  std::fs::symlink_metadata(path)
    .map(drop)
    .map_err(|_| Failure {
      message: "The file isn't there anymore".into(),
      needs_admin: false,
    })
}

/// Something of Windows' own, or a search for what something is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
  Services,
  Startup,
  Resources,
  Search(String),
}

impl Place {
  /// What Windows is asked to open.
  #[must_use]
  pub fn target(&self) -> String {
    match self {
      Place::Services => "services.msc".into(),
      Place::Startup => "ms-settings:startupapps".into(),
      Place::Resources => "resmon.exe".into(),
      Place::Search(what) => {
        let mut url = String::from("https://www.bing.com/search?q=");
        for b in what.bytes() {
          if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_') {
            url.push(char::from(b));
          } else {
            let _ = write!(url, "%{b:02X}");
          }
        }
        url
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::Place;

  #[test]
  fn a_search_is_only_ever_a_search() {
    let url = Place::Search("a b&c=\"d\"é.exe".into()).target();
    assert_eq!(
      url,
      "https://www.bing.com/search?q=a%20b%26c%3D%22d%22%C3%A9.exe"
    );
  }
}
