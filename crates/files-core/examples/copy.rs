//! Copies as a helper does, to see Windows' own dialogs come up:
//! `copy <to> <what>…`.

use std::path::PathBuf;

use files_core::job::Job;
use files_core::sys;

fn main() {
  let mut args = std::env::args_os().skip(1).map(PathBuf::from);
  let to = args.next().unwrap_or_default();
  sys::prepare_helper();
  let done = sys::perform(&Job::Copy {
    paths: args.collect(),
    to,
  });
  println!("{done:?}");
}
