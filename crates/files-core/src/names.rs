//! What can be typed into the address instead of a whole path: a folder of
//! the one shown, a place by its name (`downloads`, `appdata`, `temp`), or a
//! variable in any of the usual spellings (`%APPDATA%`, `$env:APPDATA`,
//! `$APPDATA`, `~`).

use std::path::{Path, PathBuf};

use crate::Place;
use crate::path::typed;

/// The variables most often meant, by the names people call them.
const FRIENDLY: [(&str, &str); 13] = [
  ("USERPROFILE", "Home"),
  ("APPDATA", "AppData"),
  ("LOCALAPPDATA", "Local AppData"),
  ("TEMP", "Temp"),
  ("PROGRAMFILES", "Program Files"),
  ("PROGRAMFILES(X86)", "Program Files (x86)"),
  ("PROGRAMDATA", "ProgramData"),
  ("COMMONPROGRAMFILES", "Common Files"),
  ("WINDIR", "Windows"),
  ("SYSTEMROOT", "Windows"),
  ("ONEDRIVE", "OneDrive"),
  ("PUBLIC", "Public"),
  ("SYSTEMDRIVE", "System disk"),
];

/// The most a list offers.
const MOST: usize = 6;

/// Where it comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  /// A folder of the one shown.
  Here,
  /// One of the user's folders.
  Place,
  /// An environment variable that holds a folder.
  Variable,
}

/// A name that means a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
  pub name: String,
  /// The variables that hold it, also matched.
  pub vars: Vec<String>,
  pub path: PathBuf,
  pub kind: Kind,
}

/// A path as Windows writes one, whatever this system is: `C:\…` or `\\…`.
fn whole(text: &str) -> bool {
  let b = text.as_bytes();
  text.starts_with(r"\\")
    || text.starts_with('/')
    || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
}

/// What is compared: no case, no spaces.
fn plain(text: &str) -> String {
  text
    .chars()
    .filter(|c| !c.is_whitespace())
    .flat_map(char::to_lowercase)
    .collect()
}

/// The user's places, then the variables that hold a folder, each folder once.
#[must_use]
pub fn known(places: &[Place], vars: impl IntoIterator<Item = (String, String)>) -> Vec<Name> {
  let mut out: Vec<Name> = places
    .iter()
    .map(|p| Name {
      name: p.name.clone(),
      vars: Vec::new(),
      path: p.path.clone(),
      kind: Kind::Place,
    })
    .collect();
  let mut vars: Vec<(String, String)> = vars
    .into_iter()
    .map(|(k, v)| (k.to_uppercase(), v))
    .filter(|(_, v)| whole(v) || (v.len() == 2 && v.ends_with(':')))
    .collect();
  // The friendly ones first, in their order; the rest by name.
  let rank = |k: &str| {
    FRIENDLY
      .iter()
      .position(|(v, _)| *v == k)
      .unwrap_or(FRIENDLY.len())
  };
  vars.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.cmp(&b.0)));
  for (var, value) in vars {
    let path = typed(&value).unwrap_or_else(|| PathBuf::from(&value));
    let seen = |n: &Name| plain(&n.path.to_string_lossy()) == plain(&path.to_string_lossy());
    if let Some(n) = out.iter_mut().find(|n| seen(n)) {
      // A place that is also a variable answers to both.
      n.vars.push(var);
      continue;
    }
    let friendly = FRIENDLY
      .iter()
      .find(|(v, _)| *v == var)
      .map(|(_, n)| (*n).to_string());
    out.push(Name {
      name: friendly.unwrap_or_else(|| var.clone()),
      vars: vec![var],
      path,
      kind: Kind::Variable,
    });
  }
  out
}

/// `%NAME%`, `$env:NAME`, `$NAME` and a leading `~` replaced by what they
/// hold. What isn't known is left as it is.
#[must_use]
pub fn expand(text: &str, var: impl Fn(&str) -> Option<String>) -> String {
  let mut out = String::new();
  let mut rest = text;
  if let Some(after) = rest.strip_prefix('~')
    && (after.is_empty() || after.starts_with(['\\', '/']))
    && let Some(home) = var("USERPROFILE").or_else(|| var("HOME"))
  {
    out.push_str(&home);
    rest = after;
  }
  while let Some(at) = rest.find(['%', '$']) {
    out.push_str(&rest[..at]);
    let from = &rest[at..];
    let (name, len) = if let Some(inner) = from.strip_prefix('%') {
      match inner.find('%') {
        Some(end) => (&inner[..end], end + 2),
        None => ("", 1),
      }
    } else {
      let inner = from
        .strip_prefix("$env:")
        .or_else(|| from.strip_prefix("$ENV:"));
      let skip = if inner.is_some() { 5 } else { 1 };
      let inner = inner.unwrap_or(&from[1..]);
      let end = inner
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '(' | ')')))
        .unwrap_or(inner.len());
      (&inner[..end], skip + end)
    };
    match var(name).filter(|_| !name.is_empty()) {
      Some(value) => out.push_str(&value),
      None => out.push_str(&from[..len]),
    }
    rest = &from[len..];
  }
  out.push_str(rest);
  out
}

/// The first part of what is typed, and the rest after its separator.
fn split(text: &str) -> (&str, &str) {
  match text.find(['\\', '/']) {
    Some(at) => (&text[..at], &text[at + 1..]),
    None => (text, ""),
  }
}

/// The folder an address means: a whole path, with any variables in it, or a
/// folder here or a name, with what follows it.
#[must_use]
pub fn reach(
  text: &str,
  here: &Path,
  folders: &[String],
  names: &[Name],
  var: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
  let text = text.trim().trim_matches('"');
  let text = expand(text, var);
  if whole(&text) || (text.len() == 2 && text.ends_with(':')) {
    return typed(&text);
  }
  let (first, rest) = split(&text);
  let key = plain(first);
  if key.is_empty() {
    return None;
  }
  let at = if let Some(f) = folders.iter().find(|f| plain(f) == key) {
    here.join(f)
  } else {
    let n = names
      .iter()
      .find(|n| plain(&n.name) == key || n.vars.iter().any(|v| plain(v) == key))?;
    n.path.clone()
  };
  Some(if rest.is_empty() { at } else { at.join(rest) })
}

/// What the first part typed may be completed to: folders here first, then
/// names. A `%` or `$` alone lists the variables.
#[must_use]
pub fn suggest(text: &str, here: &Path, folders: &[String], names: &[Name]) -> Vec<Name> {
  let text = text.trim_start();
  if whole(text) || text.contains(['\\', '/']) {
    return Vec::new();
  }
  let asked = text.starts_with(['%', '$']);
  let bare = text.trim_start_matches(['%', '$']);
  let bare = bare
    .strip_prefix("env:")
    .or_else(|| bare.strip_prefix("ENV:"))
    .unwrap_or(bare)
    .trim_end_matches('%');
  let key = plain(bare);
  if key.is_empty() && !asked {
    return Vec::new();
  }
  let starts = |name: &str| {
    plain(name).starts_with(&key)
      || name
        .split([' ', '_', '(', '-'])
        .any(|word| !word.is_empty() && plain(word).starts_with(&key))
  };
  let mut out: Vec<Name> = Vec::new();
  if !asked {
    out.extend(folders.iter().filter(|f| starts(f)).map(|f| Name {
      name: f.clone(),
      vars: Vec::new(),
      path: here.join(f),
      kind: Kind::Here,
    }));
  }
  out.extend(
    names
      .iter()
      .filter(|n| !asked || !n.vars.is_empty())
      .filter(|n| starts(&n.name) || n.vars.iter().any(|v| starts(v)))
      .cloned(),
  );
  // What is typed whole goes first.
  out.sort_by_key(|n| plain(&n.name) != key && !n.vars.iter().any(|v| plain(v) == key));
  out.truncate(MOST);
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn vars(name: &str) -> Option<String> {
    match name.to_uppercase().as_str() {
      "APPDATA" => Some(r"C:\Users\me\AppData\Roaming".into()),
      "USERPROFILE" => Some(r"C:\Users\me".into()),
      "TEMP" => Some(r"C:\Users\me\AppData\Local\Temp".into()),
      _ => None,
    }
  }

  fn names() -> Vec<Name> {
    let places = [Place {
      name: "Downloads".into(),
      path: PathBuf::from(r"C:\Users\me\Downloads"),
    }];
    let env = [
      ("APPDATA", r"C:\Users\me\AppData\Roaming"),
      ("TEMP", r"C:\Users\me\AppData\Local\Temp"),
      ("TMP", r"C:\Users\me\AppData\Local\Temp"),
      ("OS", "Windows_NT"),
      ("ProgramFiles(x86)", r"C:\Program Files (x86)"),
    ];
    known(&places, env.map(|(k, v)| (k.to_string(), v.to_string())))
  }

  #[test]
  fn variables_expand_in_every_spelling() {
    let roaming = r"C:\Users\me\AppData\Roaming";
    assert_eq!(expand("%appdata%", vars), roaming);
    assert_eq!(expand(r"$env:APPDATA\x", vars), format!(r"{roaming}\x"));
    assert_eq!(expand("$appdata", vars), roaming);
    assert_eq!(expand(r"~\Music", vars), r"C:\Users\me\Music");
    assert_eq!(expand("%nothing%", vars), "%nothing%", "unknown stays");
    assert_eq!(expand("50%", vars), "50%");
    assert_eq!(expand("~user", vars), "~user");
  }

  #[test]
  fn only_folders_are_names_and_each_once() {
    let n = names();
    let shown: Vec<&str> = n.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
      shown,
      ["Downloads", "AppData", "Temp", "Program Files (x86)"]
    );
    assert_eq!(n[2].vars, ["TEMP", "TMP"], "the same folder");
  }

  #[test]
  fn a_name_or_a_folder_here_is_reached() {
    let (n, here) = (names(), Path::new(r"C:\work"));
    let folders = ["Temp".to_string(), "src".to_string()];
    let go = |t: &str| reach(t, here, &folders, &n, vars);
    assert_eq!(
      go("appdata"),
      Some(PathBuf::from(r"C:\Users\me\AppData\Roaming"))
    );
    assert_eq!(
      go(r"AppData\Microsoft"),
      Some(PathBuf::from(r"C:\Users\me\AppData\Roaming").join("Microsoft"))
    );
    assert_eq!(
      go("temp"),
      Some(here.join("Temp")),
      "a folder here comes first"
    );
    assert_eq!(
      go("programfiles(x86)"),
      Some(PathBuf::from(r"C:\Program Files (x86)"))
    );
    assert_eq!(go(r"%TEMP%"), typed(r"C:\Users\me\AppData\Local\Temp"));
    assert_eq!(go("D:"), typed("D:"));
    assert_eq!(go("nowhere"), None);
  }

  #[test]
  fn names_are_offered_as_they_are_typed() {
    let (n, here) = (names(), Path::new(r"C:\work"));
    let folders = ["Applications".to_string()];
    let offered = |t: &str| -> Vec<String> {
      suggest(t, here, &folders, &n)
        .into_iter()
        .map(|n| n.name)
        .collect()
    };
    assert_eq!(offered("ap"), ["Applications", "AppData"]);
    assert_eq!(offered("files"), ["Program Files (x86)"], "a later word");
    assert_eq!(offered("%"), ["AppData", "Temp", "Program Files (x86)"]);
    assert_eq!(offered("$env:te"), ["Temp"]);
    assert_eq!(offered("tmp"), ["Temp"], "by its variable");
    let none: [&str; 0] = [];
    assert_eq!(offered(""), none);
    assert_eq!(offered(r"C:\Users"), none);
    assert_eq!(offered(r"appdata\x"), none);
  }
}
