//! The system itself: workers that watch it and actions that change it.

use std::fmt::Write as _;

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
pub use win::{claim_single_run, open, perform, perform_elevated, reveal, start};

#[cfg(not(target_os = "windows"))]
mod other;
#[cfg(not(target_os = "windows"))]
pub use other::{claim_single_run, open, perform, perform_elevated, reveal, start};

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
