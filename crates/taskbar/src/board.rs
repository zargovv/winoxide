//! What is pinned in Start: apps, and folders of them, in the user's order.

/// A place in Start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tile {
  App(String),
  Folder(Folder),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
  /// Only for as long as the program runs.
  pub id: u64,
  pub name: String,
  pub apps: Vec<String>,
}

/// Which of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
  App(String),
  Folder(u64),
}

impl Which {
  /// What its button goes by.
  #[must_use]
  pub fn key(&self) -> String {
    match self {
      Self::App(id) => format!("start:pin:{id}"),
      Self::Folder(id) => format!("start:folder:{id}"),
    }
  }
}

impl Tile {
  #[must_use]
  pub fn which(&self) -> Which {
    match self {
      Self::App(id) => Which::App(id.clone()),
      Self::Folder(f) => Which::Folder(f.id),
    }
  }

  fn is(&self, which: &Which) -> bool {
    self.which() == *which
  }
}

pub const NAMELESS: &str = "Folder";
/// How a folder begins in the file. Its apps follow, set in. Before there were
/// folders, each line was an app.
const FOLDER: &str = "> ";

/// All of them. No app is there twice, and a folder has two apps or more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
  tiles: Vec<Tile>,
  made: u64,
}

impl Board {
  #[must_use]
  pub fn of(text: &str) -> Self {
    let mut board = Self::default();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
      if let Some(name) = line.strip_prefix(FOLDER) {
        let folder = board.folder_of(name.trim(), Vec::new());
        board.tiles.push(Tile::Folder(folder));
        continue;
      }
      let id = line.trim().to_string();
      if board.has(&id) {
        continue;
      }
      match board.tiles.last_mut() {
        Some(Tile::Folder(f)) if line.starts_with('\t') => f.apps.push(id),
        _ => board.tiles.push(Tile::App(id)),
      }
    }
    board.tidy();
    board
  }

  #[must_use]
  pub fn text(&self) -> String {
    let each = self.tiles.iter().map(|t| match t {
      Tile::App(id) => id.clone(),
      Tile::Folder(f) => {
        let apps = f.apps.iter().map(|a| format!("\n\t{a}"));
        format!("{FOLDER}{}{}", f.name, apps.collect::<String>())
      }
    });
    each.collect::<Vec<_>>().join("\n")
  }

  #[must_use]
  pub fn tiles(&self) -> &[Tile] {
    &self.tiles
  }

  /// Every app, wherever it is.
  pub fn apps(&self) -> impl Iterator<Item = &String> {
    self.tiles.iter().flat_map(|t| match t {
      Tile::App(id) => std::slice::from_ref(id),
      Tile::Folder(f) => f.apps.as_slice(),
    })
  }

  #[must_use]
  pub fn has(&self, app: &str) -> bool {
    self.apps().any(|a| a == app)
  }

  pub fn folders(&self) -> impl Iterator<Item = &Folder> {
    self.tiles.iter().filter_map(|t| match t {
      Tile::Folder(f) => Some(f),
      Tile::App(_) => None,
    })
  }

  #[must_use]
  pub fn folder(&self, id: u64) -> Option<&Folder> {
    self.folders().find(|f| f.id == id)
  }

  fn folder_mut(&mut self, id: u64) -> Option<&mut Folder> {
    self.tiles.iter_mut().find_map(|t| match t {
      Tile::Folder(f) if f.id == id => Some(f),
      _ => None,
    })
  }

  /// The folder an app is in.
  #[must_use]
  pub fn around(&self, app: &str) -> Option<u64> {
    let mut all = self.folders();
    all.find(|f| f.apps.iter().any(|a| a == app)).map(|f| f.id)
  }

  fn folder_of(&mut self, name: &str, apps: Vec<String>) -> Folder {
    self.made += 1;
    Folder {
      id: self.made,
      name: if name.is_empty() { NAMELESS } else { name }.into(),
      apps,
    }
  }

  /// What is left of a folder with one app is that app.
  fn tidy(&mut self) {
    self
      .tiles
      .retain(|t| !matches!(t, Tile::Folder(f) if f.apps.is_empty()));
    for tile in &mut self.tiles {
      if let Tile::Folder(f) = tile
        && let [only] = f.apps.as_slice()
      {
        *tile = Tile::App(only.clone());
      }
    }
  }

  /// Out of wherever it is, but leaves even an empty folder.
  fn lift(&mut self, app: &str) {
    self
      .tiles
      .retain(|t| !matches!(t, Tile::App(id) if id == app));
    for tile in &mut self.tiles {
      if let Tile::Folder(f) = tile {
        f.apps.retain(|a| a != app);
      }
    }
  }

  pub fn add(&mut self, app: &str) {
    if !self.has(app) {
      self.tiles.push(Tile::App(app.into()));
    }
  }

  pub fn remove(&mut self, app: &str) {
    self.lift(app);
    self.tidy();
  }

  /// Puts one before another, or last. An app comes out of its folder.
  pub fn put(&mut self, what: &Which, before: Option<&Which>) {
    if before == Some(what) {
      return;
    }
    let tile = match what {
      Which::App(id) => {
        if !self.has(id) {
          return;
        }
        self.lift(id);
        Tile::App(id.clone())
      }
      Which::Folder(_) => {
        let Some(at) = self.tiles.iter().position(|t| t.is(what)) else {
          return;
        };
        self.tiles.remove(at)
      }
    };
    let to = before.and_then(|b| self.tiles.iter().position(|t| t.is(b)));
    self.tiles.insert(to.unwrap_or(self.tiles.len()), tile);
    self.tidy();
  }

  /// Puts an app of a folder before another in it, or last.
  pub fn put_inside(&mut self, folder: u64, app: &str, before: Option<&str>) {
    let Some(f) = self.folder_mut(folder) else {
      return;
    };
    let Some(from) = f.apps.iter().position(|a| a == app) else {
      return;
    };
    if before == Some(app) {
      return;
    }
    let app = f.apps.remove(from);
    let to = before.and_then(|b| f.apps.iter().position(|a| a == b));
    f.apps.insert(to.unwrap_or(f.apps.len()), app);
  }

  /// An app goes into a folder, or makes one with another app.
  pub fn join(&mut self, app: &str, onto: &Which) {
    if *onto == Which::App(app.into()) || !self.has(app) {
      return;
    }
    let Some(at) = self.tiles.iter().position(|t| t.is(onto)) else {
      return;
    };
    if let Tile::App(other) = &self.tiles[at] {
      let folder = self.folder_of("", vec![other.clone()]);
      self.tiles[at] = Tile::Folder(folder);
    }
    let id = match &self.tiles[at] {
      Tile::Folder(f) if f.apps.iter().any(|a| a == app) => return,
      Tile::Folder(f) => f.id,
      Tile::App(_) => return,
    };
    self.lift(app);
    if let Some(f) = self.folder_mut(id) {
      f.apps.push(app.into());
    }
    self.tidy();
  }

  /// A name is one line.
  pub fn name(&mut self, folder: u64, name: &str) {
    if let Some(f) = self.folder_mut(folder) {
      let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
      f.name = if name.is_empty() {
        NAMELESS.into()
      } else {
        name
      };
    }
  }

  /// Its apps are where it was.
  pub fn scatter(&mut self, folder: u64) {
    let which = Which::Folder(folder);
    if let Some(at) = self.tiles.iter().position(|t| t.is(&which))
      && let Tile::Folder(f) = self.tiles.remove(at)
    {
      let apps = f.apps.into_iter().map(Tile::App);
      self.tiles.splice(at..at, apps);
    }
  }
}

/// What is under something that is carried over the cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Over {
  /// On one of them: it would go into that.
  On(usize),
  /// It belongs before this one, or at the end.
  Before(usize),
}

/// Where its middle is, in cells from the upper left corner: which of `count`
/// cells in so many columns that is about. What can't go into others only
/// takes their places.
#[must_use]
pub fn over(at: (f32, f32), count: usize, across: usize, joins: bool) -> Over {
  const EDGE: f32 = 0.26;
  let (x, y) = (at.0.clamp(0.0, across as f32 - 0.01), at.1.max(0.0));
  let cell = y as usize * across + x as usize;
  if cell >= count {
    return Over::Before(count);
  }
  let into = x.fract();
  if joins && into > EDGE && into < 1.0 - EDGE {
    return Over::On(cell);
  }
  Over::Before(cell + usize::from(into >= 0.5))
}

#[cfg(test)]
mod tests {
  use super::*;

  fn app(id: &str) -> Which {
    Which::App(id.into())
  }

  fn folder(board: &Board) -> Which {
    Which::Folder(board.folders().next().expect("a folder").id)
  }

  #[test]
  fn what_is_written_is_read_back_and_the_old_list_too() {
    let old = Board::of("a\nb\nc\nb");
    assert_eq!(old.text(), "a\nb\nc");
    let text = "a\n> My work\n\tb\n\tc\nd";
    let board = Board::of(text);
    assert_eq!(board.text(), text);
    assert_eq!(board.tiles().len(), 3);
    assert!(board.has("c") && board.around("c").is_some() && board.around("d").is_none());
    assert_eq!(Board::of("> Alone\n\tb\n> None\n\tb").text(), "b");
    assert_eq!(Board::of(""), Board::default());
  }

  #[test]
  fn one_on_another_makes_a_folder_and_the_last_leaves_none() {
    let mut board = Board::of("a\nb\nc");
    board.join("c", &app("a"));
    assert_eq!(board.text(), "> Folder\n\ta\n\tc\nb");
    let here = folder(&board);
    board.join("b", &here);
    assert_eq!(board.text(), "> Folder\n\ta\n\tc\n\tb");
    board.join("b", &here);
    board.join("b", &app("b"));
    assert_eq!(board.apps().count(), 3, "it is in there already");
    board.put(&app("a"), Some(&here));
    board.remove("c");
    assert_eq!(board.text(), "a\nb");
  }

  #[test]
  fn each_goes_where_it_is_put() {
    let mut board = Board::of("a\n> F\n\tb\n\tc\nd");
    let f = folder(&board);
    board.put(&f, None);
    assert_eq!(board.text(), "a\nd\n> F\n\tb\n\tc");
    board.put(&app("d"), Some(&app("a")));
    board.put(&app("d"), Some(&app("d")));
    assert_eq!(board.text(), "d\na\n> F\n\tb\n\tc");
    let Which::Folder(id) = f else { return };
    board.put_inside(id, "c", Some("b"));
    board.put_inside(id, "c", Some("c"));
    board.name(id, "  Two\n words ");
    assert_eq!(board.text(), "d\na\n> Two words\n\tc\n\tb");
    board.name(id, " ");
    board.scatter(id);
    assert_eq!(board.text(), "d\na\nc\nb");
    board.put(&app("nothing"), None);
    assert_eq!(board.tiles().len(), 4);
  }

  #[test]
  fn the_middle_of_a_cell_is_for_folders_and_its_edges_for_the_order() {
    assert_eq!(over((1.5, 0.5), 6, 4, true), Over::On(1));
    assert_eq!(over((1.1, 0.5), 6, 4, true), Over::Before(1));
    assert_eq!(over((1.9, 0.5), 6, 4, true), Over::Before(2));
    assert_eq!(over((1.4, 1.2), 6, 4, false), Over::Before(5));
    assert_eq!(over((3.2, 1.2), 6, 4, true), Over::Before(6));
    assert_eq!(over((-2.0, -1.0), 6, 4, false), Over::Before(0));
  }
}
