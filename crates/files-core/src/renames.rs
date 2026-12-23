//! Renaming several files at once: what they will be called, what is wrong
//! with that, and in which order it can be done.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::path::bad_name;

/// Stands for a number: as many digits as there are.
const NUMBER: char = '#';

/// What the names become, in order. `find` in a name, however it is written,
/// becomes `with`; if there is nothing to find, all of the name does.
/// The extension stays, unless what is to be found has a dot. `#` counts the
/// files; whole names always have a number, or they would be the same.
#[must_use]
pub fn plan(names: &[(&str, bool)], find: &str, with: &str) -> Vec<String> {
  let mut count = 0;
  let mut out = Vec::new();
  for (name, folder) in names {
    let (stem, end) = halves(name, *folder);
    let new = if find.is_empty() {
      if with.trim().is_empty() {
        out.push((*name).to_string());
        continue;
      }
      let with = if with.contains(NUMBER) {
        with.to_string()
      } else {
        format!("{with} {NUMBER}")
      };
      count += 1;
      Some(numbered(&with, count) + end)
    } else {
      let (part, rest) = if find.contains('.') {
        (*name, "")
      } else {
        (stem, end)
      };
      replaced(part, find, with).map(|part| {
        count += 1;
        numbered_since(&part, with, count) + rest
      })
    };
    out.push(new.unwrap_or_else(|| (*name).to_string()));
  }
  out
}

/// A name without its extension, and that.
fn halves(name: &str, folder: bool) -> (&str, &str) {
  match name.rfind('.').filter(|at| *at > 0 && !folder) {
    Some(at) => name.split_at(at),
    None => (name, ""),
  }
}

/// Every place where `find` is, large or small letters; None without any.
fn replaced(text: &str, find: &str, with: &str) -> Option<String> {
  let letters: Vec<(usize, char)> = text.char_indices().collect();
  let wanted: Vec<String> = find.chars().map(|c| c.to_lowercase().collect()).collect();
  let mut out = String::new();
  let (mut at, mut any) = (0, false);
  while at < letters.len() {
    let here = letters.get(at..at + wanted.len());
    let fits = here.is_some_and(|here| {
      let mut both = here.iter().zip(&wanted);
      both.all(|((_, c), w)| c.to_lowercase().eq(w.chars()))
    });
    if fits {
      out.push_str(with);
      at += wanted.len();
      any = true;
    } else {
      out.push(letters[at].1);
      at += 1;
    }
  }
  any.then_some(out)
}

/// Numbers only what came from the user: a name may have a `#` of its own.
fn numbered_since(text: &str, with: &str, count: usize) -> String {
  if with.contains(NUMBER) {
    text.replace(with, &numbered(with, count))
  } else {
    text.to_string()
  }
}

fn numbered(pattern: &str, count: usize) -> String {
  let mut out = String::new();
  let mut rest = pattern.chars().peekable();
  while let Some(c) = rest.next() {
    if c == NUMBER {
      let mut digits = 1;
      while rest.next_if_eq(&NUMBER).is_some() {
        digits += 1;
      }
      let _ = write!(out, "{count:0digits$}");
    } else {
      out.push(c);
    }
  }
  out
}

/// What two paths to one file have in common, whichever slashes they have and
/// however large their letters are.
fn key(path: &Path) -> Vec<String> {
  let parts = path.components();
  parts
    .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
    .collect()
}

/// Why it can't be done: `renames` are where the files are now and the names
/// they shall have, `others` what else is there.
#[must_use]
pub fn trouble<'a>(
  renames: &[(&Path, &str)],
  others: impl IntoIterator<Item = &'a Path>,
) -> Option<String> {
  if let Some(why) = renames.iter().find_map(|(_, name)| bad_name(name)) {
    return Some(why.into());
  }
  let mut seen = HashSet::new();
  let new = |(at, name): &(&Path, &str)| key(&at.with_file_name(name));
  if let Some((_, name)) = renames.iter().find(|r| !seen.insert(new(r))) {
    return Some(format!("More than one would be “{name}”"));
  }
  let there = others.into_iter().find(|p| seen.contains(&key(p)))?;
  let name = there.file_name()?.to_string_lossy();
  Some(format!("There is a “{name}” already"))
}

/// What to rename, and to what, one after the other so that no name is still
/// taken when its turn comes. Within one part nothing is renamed twice: files
/// that only swap names get others in between.
#[must_use]
pub fn parts(all: &[(PathBuf, OsString)]) -> Vec<Vec<(PathBuf, OsString)>> {
  // What is in a folder goes before the folder itself.
  let mut depths: BTreeMap<usize, Vec<&(PathBuf, OsString)>> = BTreeMap::new();
  for r in all {
    depths.entry(r.0.components().count()).or_default().push(r);
  }
  let mut out = vec![Vec::new()];
  for level in depths.into_values().rev() {
    let (free, around) = sorted(&level);
    let now = out.last_mut().into_iter().next();
    let Some(now) = now else { continue };
    now.extend(free.into_iter().cloned());
    if around.is_empty() {
      continue;
    }
    let mut then = Vec::new();
    for (i, (at, name)) in around.into_iter().enumerate() {
      let mut between = OsString::from(format!("~{}-{i} ", std::process::id()));
      between.push(at.file_name().unwrap_or(OsStr::new("")));
      then.push((at.with_file_name(&between), name.clone()));
      now.push((at.clone(), between));
    }
    out.push(then);
  }
  out.retain(|part| !part.is_empty());
  out
}

type Renames<'a> = Vec<&'a (PathBuf, OsString)>;

/// Those that can go one after the other, and those that wait for each other
/// in a circle.
fn sorted<'a>(level: &[&'a (PathBuf, OsString)]) -> (Renames<'a>, Renames<'a>) {
  let at: HashMap<Vec<String>, usize> = level
    .iter()
    .enumerate()
    .map(|(i, r)| (key(&r.0), i))
    .collect();
  // Who waits for whom to leave the name.
  let mut waits: HashMap<usize, Vec<usize>> = HashMap::new();
  let mut ready = VecDeque::new();
  for (i, (path, name)) in level.iter().enumerate() {
    match at
      .get(&key(&path.with_file_name(name)))
      .filter(|j| **j != i)
    {
      Some(other) => waits.entry(*other).or_default().push(i),
      None => ready.push_back(i),
    }
  }
  let mut free = Vec::new();
  let mut done = vec![false; level.len()];
  while let Some(i) = ready.pop_front() {
    free.push(level[i]);
    done[i] = true;
    ready.extend(waits.remove(&i).into_iter().flatten());
  }
  let around = level.iter().zip(done).filter(|(_, done)| !done);
  (free, around.map(|(r, _)| *r).collect())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_are_planned_as_they_are_listed() {
    let names = [("IMG_1.jpg", false), ("img_2.JPG", false), ("old.d", true)];
    assert_eq!(
      plan(&names, "", "Trip"),
      ["Trip 1.jpg", "Trip 2.JPG", "Trip 3"]
    );
    assert_eq!(
      plan(&names, "", "## Trip"),
      ["01 Trip.jpg", "02 Trip.JPG", "03 Trip"]
    );
    assert_eq!(plan(&names, "", " "), ["IMG_1.jpg", "img_2.JPG", "old.d"]);
    assert_eq!(
      plan(&names, "img_", "Trip "),
      ["Trip 1.jpg", "Trip 2.JPG", "old.d"]
    );
    assert_eq!(plan(&names, "_", ""), ["IMG1.jpg", "img2.JPG", "old.d"]);
    assert_eq!(
      plan(&names, ".jpg", ".jpeg"),
      ["IMG_1.jpeg", "img_2.jpeg", "old.d"]
    );
    // The extension isn't meant, and a number of the file's own stays.
    assert_eq!(plan(&[("jp#.jpg", false)], "jp", "a#"), ["a1#.jpg"]);
    assert_eq!(plan(&[("aXbx.txt", false)], "x", "-"), ["a-b-.txt"]);
    assert_eq!(plan(&[(".profile", false)], "", "x"), ["x 1"]);
  }

  #[test]
  fn what_cant_be_is_told() {
    let at = |p: &'static str| Path::new(p);
    let some = [(at("/a/1"), "x"), (at("/a/2"), "X")];
    assert_eq!(
      trouble(&some, []),
      Some("More than one would be “X”".into())
    );
    let apart = [(at("/a/1"), "x"), (at("/b/1"), "x")];
    assert_eq!(trouble(&apart, [at("/c/x")]), None);
    let there = trouble(&apart, [at("/b/X")]);
    assert_eq!(there, Some("There is a “X” already".into()));
    assert!(trouble(&[(at("/a/1"), "a?")], []).is_some());
  }

  #[test]
  fn a_name_is_free_when_its_turn_comes() {
    let r = |at: &str, name: &str| (PathBuf::from(at), OsString::from(name));
    let chain = [r("/a/1", "2"), r("/a/2", "3"), r("/a/3", "4")];
    let one = parts(&chain);
    assert_eq!(one.len(), 1);
    assert_eq!(
      one[0],
      [chain[2].clone(), chain[1].clone(), chain[0].clone()]
    );

    let swap = [r("/a/1", "2"), r("/a/2", "1"), r("/a", "b"), r("/a/3", "4")];
    let two = parts(&swap);
    assert_eq!(two.len(), 2);
    assert_eq!(two[0][0], swap[3], "what is free goes first");
    let between: Vec<_> = two[0][1..].iter().map(|(_, n)| n.clone()).collect();
    assert_ne!(between[0], between[1]);
    let then = [
      (PathBuf::from("/a").join(&between[0]), "2".into()),
      (PathBuf::from("/a").join(&between[1]), "1".into()),
      swap[2].clone(),
    ];
    assert_eq!(two[1], then, "the folder is last");
    // Only written differently: nobody is in the way.
    let same = [r("/a/x", "X")];
    assert_eq!(parts(&same), [same.to_vec()]);
    assert_eq!(parts(&[]), [[]; 0]);
  }
}
