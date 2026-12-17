//! What an app offers on its own menu, and where Windows keeps that.

/// What a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Jump {
  Run {
    program: String,
    args: String,
    folder: String,
  },
  /// An app from the Store.
  App { id: String, args: String },
  /// The app opens it.
  File(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
  /// What it can do, such as open a private window.
  Tasks,
  Recent,
  Frequent,
  /// A list the app has named.
  Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
  pub kind: Kind,
  pub rows: Vec<(String, Jump)>,
}

/// The file with an app's rows goes by a checksum of its id.
#[must_use]
pub fn file_of(app: &str) -> String {
  const TURNS: u64 = 0x92C6_4265_D321_39A4;
  let mut sum = u64::MAX;
  for byte in app.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes) {
    sum ^= u64::from(byte);
    for _ in 0..8 {
      sum = (sum >> 1) ^ if sum & 1 == 1 { TURNS } else { 0 };
    }
  }
  format!("{sum:x}.customDestinations-ms")
}

/// What an app may go by: its id, or for a program without one what Windows
/// makes of its path, where the usual folders have a number. `var` reads the
/// environment.
#[must_use]
pub fn names_of(app: &str, program: &str, var: impl Fn(&str) -> Option<String>) -> Vec<String> {
  const FOLDERS: [(&str, &str, &str); 5] = [
    (
      "ProgramFiles(x86)",
      "",
      "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}",
    ),
    ("ProgramFiles", "", "{6D809377-6AF0-444B-8957-A3773F02200E}"),
    (
      "SystemRoot",
      r"\System32",
      "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}",
    ),
    (
      "SystemRoot",
      r"\SysWOW64",
      "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}",
    ),
    ("SystemRoot", "", "{F38BF404-1D43-42F2-9305-67DE0B28FC23}"),
  ];
  if !app.contains('\\') || app.starts_with('{') {
    return vec![app.into()];
  }
  let path = if program.is_empty() { app } else { program };
  let short = FOLDERS.iter().find_map(|(name, below, number)| {
    let folder = var(name)? + below;
    let rest = path.get(folder.len()..)?;
    let is = path.get(..folder.len())?.eq_ignore_ascii_case(&folder);
    (is && rest.starts_with('\\')).then(|| format!("{number}{rest}"))
  });
  short.into_iter().chain([path.to_string()]).collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_file_is_found_by_the_apps_id() {
    let file = file_of("Microsoft.Windows.Explorer");
    assert_eq!(file, "f01b4d95cf55d32a.customDestinations-ms");
    assert!(file_of("chrome").starts_with("5d696d521de238c3"));
  }

  #[test]
  fn a_program_goes_by_its_folders_number() {
    let var = |name: &str| match name {
      "ProgramFiles" => Some(r"C:\Program Files".to_string()),
      "ProgramFiles(x86)" => Some(r"C:\Program Files (x86)".to_string()),
      "SystemRoot" => Some(r"C:\Windows".to_string()),
      _ => None,
    };
    assert_eq!(names_of("Chrome", r"C:\x\chrome.exe", var), ["Chrome"]);
    let names = |p: &str| names_of(&p.to_lowercase(), p, var);
    let short = |p: &str| names(p)[0].clone();
    assert_eq!(
      short(r"C:\Program Files\A\a.exe"),
      r"{6D809377-6AF0-444B-8957-A3773F02200E}\A\a.exe"
    );
    assert!(short(r"C:\Program Files (x86)\A\a.exe").starts_with("{7C5A"));
    assert!(short(r"C:\Windows\System32\a.exe").starts_with("{1AC1"));
    assert!(short(r"C:\Windows\a.exe").starts_with("{F38B"));
    assert_eq!(names(r"D:\a.exe"), [r"D:\a.exe"]);
  }
}
