//! Paths as the address shows them, and what a drop does.

use std::path::{Component, Path, PathBuf};

/// The clickable parts of a path, from its disk down.
#[must_use]
pub fn crumbs(path: &Path) -> Vec<(String, PathBuf)> {
  let mut at = PathBuf::new();
  let mut out = Vec::new();
  for part in path.components() {
    at.push(part);
    let name = match part {
      // Comes with the root that follows it.
      Component::Prefix(_) => continue,
      Component::RootDir => at
        .to_string_lossy()
        .trim_end_matches('\\')
        .trim_start_matches(r"\\?\")
        .to_string(),
      other => other.as_os_str().to_string_lossy().into_owned(),
    };
    out.push((name, at.clone()));
  }
  out
}

/// The folder a path typed into the address means. `D:` is the disk, not
/// wherever some program last was on it.
#[must_use]
pub fn typed(text: &str) -> Option<PathBuf> {
  let text = text.trim().trim_matches('"');
  if text.is_empty() {
    return None;
  }
  let disk = text.len() == 2 && text.ends_with(':');
  let path = PathBuf::from(if disk {
    format!(r"{text}\")
  } else {
    text.to_string()
  });
  path.is_absolute().then_some(path)
}

/// Whether two paths mean the same place. Windows takes a name in any case.
#[must_use]
pub fn same(a: &Path, b: &Path) -> bool {
  a == b || cfg!(windows) && lower(a) == lower(b)
}

/// Whether `path` is `folder` or somewhere in it.
#[must_use]
pub fn within(path: &Path, folder: &Path) -> bool {
  path.starts_with(folder) || cfg!(windows) && lower(path).starts_with(lower(folder))
}

fn lower(path: &Path) -> PathBuf {
  path.to_string_lossy().to_lowercase().into()
}

/// What letting go does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
  Move,
  Copy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
  pub control: bool,
  pub shift: bool,
}

fn disk(path: &Path) -> Option<String> {
  match path.components().next() {
    Some(Component::Prefix(p)) => Some(p.as_os_str().to_string_lossy().to_lowercase()),
    _ => None,
  }
}

/// What dropping `paths` on the folder `to` does, as in Explorer: moves on
/// the same disk, copies to another one; Ctrl copies and Shift moves.
/// Nothing if it makes no sense.
#[must_use]
pub fn drop_effect(paths: &[PathBuf], to: &Path, held: Held) -> Option<Effect> {
  if paths.is_empty() || paths.iter().any(|p| within(to, p)) {
    return None;
  }
  let effect = match (held.control, held.shift) {
    (true, false) => Effect::Copy,
    (false, true) => Effect::Move,
    _ if paths.iter().all(|p| disk(p) == disk(to)) => Effect::Move,
    _ => Effect::Copy,
  };
  let there = |p: &PathBuf| p.parent().is_some_and(|p| same(p, to));
  let there = paths.iter().all(there);
  // Only a deliberate copy leaves a duplicate where the file already is.
  (!there || (effect == Effect::Copy && held.control)).then_some(effect)
}

/// Why Windows would refuse this name, if it would.
#[must_use]
pub fn bad_name(name: &str) -> Option<&'static str> {
  if name.trim().is_empty() {
    Some("A name can't be empty")
  } else if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
    Some("A name can't contain \\ / : * ? \" < > |")
  } else if name.ends_with(['.', ' ']) {
    Some("A name can't end with a dot or a space")
  } else {
    None
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
  }

  #[test]
  fn a_path_in_parts() {
    let c = crumbs(Path::new("/home/me"));
    let names: Vec<_> = c.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names[1..], ["home", "me"]);
    assert_eq!(c[1].1, Path::new("/home"));
  }

  #[cfg(target_os = "windows")]
  #[test]
  fn a_disk_is_one_part() {
    let c = crumbs(Path::new(r"C:\Users\me"));
    assert_eq!(c[0], ("C:".to_string(), PathBuf::from(r"C:\")));
    assert_eq!(c.len(), 3);
    assert_eq!(typed("d:"), Some(PathBuf::from(r"d:\")));
    let (a, b) = (Path::new(r"c:\USERS\Über"), Path::new(r"C:\Users\über"));
    assert!(same(a, b) && within(&b.join("x"), a));
    assert!(!within(Path::new(r"C:\Users2"), Path::new(r"C:\Users")));
    // What is there already isn't moved onto itself.
    assert_eq!(drop_effect(&[a.join("x")], b, Held::default()), None);
    assert_eq!(
      drop_effect(&paths(&[r"C:\a"]), Path::new(r"D:\"), Held::default()),
      Some(Effect::Copy)
    );
  }

  #[test]
  fn drops_do_what_explorers_do() {
    let (from, none) = (paths(&["/a/x", "/a/y"]), Held::default());
    let ctrl = Held {
      control: true,
      shift: false,
    };
    assert_eq!(
      drop_effect(&from, Path::new("/b"), none),
      Some(Effect::Move)
    );
    assert_eq!(
      drop_effect(&from, Path::new("/b"), ctrl),
      Some(Effect::Copy)
    );
    assert_eq!(
      drop_effect(&from, Path::new("/a"), none),
      None,
      "already there"
    );
    assert_eq!(
      drop_effect(&from, Path::new("/a"), ctrl),
      Some(Effect::Copy)
    );
    assert_eq!(
      drop_effect(&from, Path::new("/a/x/in"), ctrl),
      None,
      "into itself"
    );
    assert_eq!(drop_effect(&[], Path::new("/b"), none), None);
  }

  #[test]
  fn names_windows_refuses() {
    assert_eq!(bad_name("a.txt"), None);
    for bad in ["", "  ", "a/b", "a:b", "a.", "a "] {
      assert!(bad_name(bad).is_some(), "{bad:?}");
    }
  }
}
