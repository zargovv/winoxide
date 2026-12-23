//! What else is in the folder, in the order Explorer shows it at first.

use std::path::{Path, PathBuf};

use async_channel::Receiver;
use files_core::folder::{self, News};
use files_core::order::{Column, Sort, arrange};
use viewer_core::is_ours;

#[derive(Default)]
pub struct Folder {
  pub path: PathBuf,
  pub files: Vec<PathBuf>,
}

impl Folder {
  /// Starts to follow the folder a file is in.
  pub fn around(file: &Path) -> (Self, Receiver<News>) {
    let path = file.parent().unwrap_or(Path::new("")).to_path_buf();
    let news = folder::open(path.clone());
    let files = vec![file.to_path_buf()];
    (Self { path, files }, news)
  }

  /// Takes what the folder has now. The file that is shown stays in it, also
  /// if it is hidden, or gone.
  pub fn take(&mut self, news: News, shown: &Path) {
    let News::Read(mut all) = news else { return };
    let name = shown.file_name();
    arrange(
      &mut all,
      Sort {
        column: Column::Name,
        descending: false,
      },
    );
    let ours = all.into_iter().filter(|e| {
      let shown = Some(e.name.as_os_str()) == name;
      let seen = !e.hidden && is_ours(Path::new(&e.name)) && !e.is_typescript();
      !e.folder && (shown || seen)
    });
    let files: Vec<PathBuf> = ours.map(|e| self.path.join(e.name)).collect();
    if files.iter().any(|f| f == shown) {
      self.files = files;
    } else {
      let at = self.files.iter().position(|f| f == shown).unwrap_or(0);
      self.files = files;
      let at = at.min(self.files.len());
      self.files.insert(at, shown.to_path_buf());
    }
  }

  /// One that was to be gone, and isn't.
  pub fn put_back(&mut self, file: PathBuf) {
    if file.parent() == Some(self.path.as_path()) && self.place(&file).is_none() {
      let name = |f: &Path| f.file_name().map(|n| n.to_string_lossy().to_lowercase());
      let at = self.files.partition_point(|f| name(f) < name(&file));
      self.files.insert(at, file);
    }
  }

  /// Which one a file is.
  pub fn place(&self, file: &Path) -> Option<usize> {
    self.files.iter().position(|f| f == file)
  }

  /// The one so many further on. None past the ends.
  pub fn beside(&self, file: &Path, by: isize) -> Option<&PathBuf> {
    self.files.get(self.place(file)?.checked_add_signed(by)?)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use files_core::Entry;

  fn entry(name: &str) -> Entry {
    Entry {
      name: name.into(),
      label: name.into(),
      folder: name == "folder.png",
      size: 1,
      modified: None,
      hidden: name.starts_with('.'),
    }
  }

  #[test]
  fn only_what_can_be_shown_and_in_order() {
    let shown = PathBuf::from("/p/b2.jpg");
    let mut folder = Folder {
      path: "/p".into(),
      files: vec![shown.clone()],
    };
    let names = [
      "b10.jpg",
      "a.txt",
      "a program.ts",
      "folder.png",
      ".c.jpg",
      "b2.jpg",
      "a.mp4",
    ];
    folder.take(News::Read(names.map(entry).into()), &shown);
    let all = ["/p/a.mp4", "/p/b2.jpg", "/p/b10.jpg"].map(PathBuf::from);
    assert_eq!(folder.files, all);
    assert_eq!(folder.beside(&shown, 1), Some(&all[2]));
    assert_eq!(folder.beside(&shown, -1), Some(&all[0]));
    assert_eq!(folder.beside(&shown, 2), None);

    // It was deleted by somebody else, and is still shown.
    folder.take(News::Read(["a.mp4", "b10.jpg"].map(entry).into()), &shown);
    assert_eq!(folder.place(&shown), Some(1));
    assert_eq!(folder.beside(&shown, 1), Some(&all[2]));
  }
}
