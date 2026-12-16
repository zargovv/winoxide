//! What an executable says about itself: its description and icon. Read
//! straight from its resources, without the shell and its extensions.

use crate::FileMeta;

pub fn read(path: &str) -> FileMeta {
  FileMeta {
    description: icons::description(path),
    icon: icons::of_program(path),
  }
}
