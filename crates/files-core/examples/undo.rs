//! Tries on Windows whether file work is taken back and done again, in a
//! folder of its own: `undo <an empty folder>`. Nothing of it is left in the
//! Recycle Bin.

use std::path::{Path, PathBuf};

use files_core::helper::{self, Helpers};
use files_core::job::{Job, Word};
use files_core::past::{self, Way};

fn done(helpers: &Helpers, job: Job) {
  let what = format!("{job:?}");
  let what = what
    .split([' ', '('])
    .next()
    .unwrap_or_default()
    .to_string();
  let (_, words) = helpers.start(job);
  while let Ok(word) = words.recv_blocking() {
    match word {
      Word::Did(step) => println!("    {step:?}"),
      other => println!("  {what}: {other:?}"),
    }
  }
}

fn through(helpers: &Helpers, way: Way) {
  match past::take(way) {
    Some(deed) => {
      println!("  {way:?}: {} ({} stay)", deed.what, deed.stay);
      done(helpers, Job::Undo(deed.steps));
    }
    None => println!("  {way:?}: nothing"),
  }
}

/// What is in a folder, and in the files.
fn all(at: &Path) -> Vec<String> {
  let mut out = Vec::new();
  for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
    let name = e.file_name().to_string_lossy().into_owned();
    if e.path().is_dir() {
      let within = all(&e.path()).join(" ");
      out.push(format!("{name}/[{within}]"));
    } else {
      let text = std::fs::read_to_string(e.path()).unwrap_or_default();
      out.push(format!("{name}={text}"));
    }
  }
  out.sort();
  out
}

/// Does it, takes it back and does it again.
fn tried(helpers: &Helpers, at: &Path, name: &str, job: Job) {
  println!("{name}");
  let before = all(at);
  done(helpers, job);
  let after = all(at);
  through(helpers, Way::Back);
  let back = all(at);
  through(helpers, Way::Again);
  let again = all(at);
  let fine = before == back && after == again && before != after;
  println!("{} {name}", if fine { "FINE " } else { "WRONG" });
  if !fine {
    println!("  before {before:?}\n  after  {after:?}\n  back   {back:?}\n  again  {again:?}");
  }
}

fn main() {
  let first = std::env::args_os().nth(1).unwrap_or_default();
  if first == helper::FLAG {
    return helper::serve();
  }
  let at = PathBuf::from(first);
  assert!(
    all(&at).is_empty() && at.is_dir(),
    "it has to be an empty folder"
  );
  let helpers = Helpers::default();
  let put = |name: &str, text: &str| {
    let file = at.join(name);
    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&at));
    std::fs::write(&file, text).expect("the folder can be written to");
    file
  };
  let (one, two) = (put("one.txt", "1"), put("two ü.txt", "2"));
  let folder = put("folder/in/deep.txt", "3");
  let folder = folder.ancestors().nth(2).unwrap_or(&at).to_path_buf();
  let to = put("to/two ü.txt", "other");
  let to = to.parent().unwrap_or(&at).to_path_buf();
  let try_it = |name: &str, job: Job| tried(&helpers, &at, name, job);
  try_it(
    "rename",
    Job::Rename {
      path: one,
      name: "uno.txt".into(),
    },
  );
  let uno = at.join("uno.txt");
  try_it(
    "copy",
    Job::Copy {
      paths: vec![uno.clone(), folder.clone()],
      to: to.clone(),
    },
  );
  try_it(
    "copy beside itself",
    Job::Copy {
      paths: vec![uno.clone()],
      to: at.clone(),
    },
  );
  let there = vec![to.join("folder"), to.join("uno.txt")];
  done(&helpers, Job::Erase(there));
  try_it(
    "move",
    Job::Move {
      paths: vec![uno, folder.clone()],
      to: to.clone(),
    },
  );
  try_it("delete", Job::Recycle(vec![two, to.join("folder")]));
  through(&helpers, Way::Back);
  let numbers = [
    ("1.txt", "a"),
    ("2.txt", "b"),
    ("3.txt", "c"),
    ("4.txt", "d"),
  ];
  let names = ["2.txt", "1.txt", "4.txt", "5.txt"].map(Into::into);
  let numbers = numbers.map(|(name, text)| put(name, text));
  let renames = numbers.into_iter().zip(names).collect();
  try_it("rename several", Job::RenameAll(renames));
  try_it(
    "new folder",
    Job::NewFolder {
      within: at.clone(),
      name: "new".into(),
    },
  );
  let gone = at.join("two ü.txt");
  println!("what is gone");
  done(
    &helpers,
    Job::Rename {
      path: gone,
      name: "x.txt".into(),
    },
  );
  let _ = std::fs::remove_file(at.join("x.txt"));
  through(&helpers, Way::Back);
  println!("left: {:?}", all(&at));
}
