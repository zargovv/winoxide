//! The menus: what our own rows do, and what other programs add to them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use files_core::Entry;
use files_core::groups::Group;
use files_core::job::{Job, Offer};
use files_core::order::Column;
use files_core::past::Way;
use files_core::path::crumbs;
use files_core::pins::Edit;
use files_core::views::View;
use gpui::{ClipboardItem, Context, Pixels, Point, Window, point, px};
use icons::Icon;
use look::{Contents, Mark, MenuHost, MenuItem, Menus, picture};
use plugin::shelf::{self, Put};

use crate::app::Explorer;
use crate::sheet::Known;

/// What the context menu is about.
#[derive(Clone, PartialEq, Eq)]
pub enum MenuOf {
  Selection,
  Folder,
  /// A pinned place or a disk.
  Place(PathBuf),
  /// The sidebar itself.
  Side,
  /// The folders above that the path has no room for.
  Above,
}

#[derive(Clone)]
pub enum Do {
  Open,
  OpenWith,
  /// On the editor's timeline.
  Edit,
  Go(PathBuf),
  Tab(PathBuf),
  Window(PathBuf),
  Cut,
  Copy,
  Paste,
  Rename,
  Delete,
  Pins(Edit),
  /// In Winoxide's Start, or no longer.
  Start(Put),
  CopyPath(Vec<PathBuf>),
  Properties(Vec<PathBuf>),
  Reveal(PathBuf),
  Terminal(PathBuf),
  NewFolder,
  NewFile,
  /// Goes to the folder it is in.
  Locate(PathBuf),
  /// Takes back what was done last, or does it again.
  Undo(Way),
  Sort(Column),
  Group(Group),
  View(View),
  Hidden,
  Refresh,
  /// Everything Windows' Explorer would offer.
  More,
  /// What another program offers, by its id.
  Offer(u32),
}

type Item = MenuItem<Do>;

/// What other programs offer for the menu that is open.
#[derive(Default)]
pub struct Offered {
  /// The helper that asks them, and will do what is chosen.
  job: Option<u64>,
  found: Vec<Offer>,
  /// The whole menu was asked for.
  all: bool,
  /// How many rows came last time, to open where there is room for them.
  rows: usize,
  /// The helper is carrying out a choice.
  chose: Option<u64>,
}

impl Offered {
  pub fn take(&mut self, job: u64, offer: Offer) {
    if self.job == Some(job) {
      self.found.push(offer);
    }
  }

  pub fn chose(&self, job: u64) -> bool {
    self.chose == Some(job)
  }
}

/// Rows from the flat list a helper sends.
fn rows(offers: &mut std::iter::Peekable<std::vec::IntoIter<Offer>>, depth: usize) -> Vec<Item> {
  let mut out = Vec::new();
  while let Some(o) = offers.next_if(|o| o.depth >= depth) {
    let leads = offers.peek().is_some_and(|n| n.depth > o.depth);
    let more = if leads {
      rows(offers, o.depth + 1)
    } else {
      Vec::new()
    };
    let mark = o
      .picture
      .and_then(|(side, bgra)| picture(Icon { side, bgra }))
      .map_or(Mark::None, Mark::Picture);
    out.push(MenuItem {
      mark,
      enabled: o.enabled,
      apart: o.apart,
      act: Some(Do::Offer(o.id)),
      ..MenuItem::leading(o.label, more)
    });
  }
  out
}

/// What opens something by itself, and so belongs in Start.
const STARTS: [&str; 8] = ["exe", "lnk", "url", "appref-ms", "bat", "cmd", "msc", "msi"];

/// Pins it in Winoxide's Start, if there is one. What is in there already can
/// always be taken out.
fn start_item(path: &Path, folder: bool) -> Option<Item> {
  let is = shelf::holds(path)?;
  let kind = path.extension().unwrap_or_default().to_string_lossy();
  let fits = folder || STARTS.contains(&kind.to_lowercase().as_str());
  let (glyph, label) = if is {
    ("unpin", "Unpin from Start")
  } else {
    ("pin", "Pin to Start")
  };
  let put = Put {
    paths: vec![path.into()],
    on: !is,
  };
  (is || fits).then(|| MenuItem::new(glyph, label, Do::Start(put)))
}

impl Explorer {
  pub fn open_menu(&mut self, of: MenuOf, at: Point<Pixels>, cx: &mut Context<Self>) {
    self.close_menu();
    let contents = match &of {
      MenuOf::Above => return,
      MenuOf::Selection => self.selection_menu(),
      MenuOf::Folder => self.folder_menu(),
      MenuOf::Place(path) => self.place_menu(path),
      MenuOf::Side => Contents {
        strip: Vec::new(),
        rows: vec![MenuItem::new(
          "reset",
          "Restore the usual places",
          Do::Pins(Edit::Reset),
        )],
      },
    };
    self.about = of;
    self.menu_at = at;
    let asks = matches!(self.about, MenuOf::Selection | MenuOf::Folder);
    let expected = if asks { self.offered.rows } else { 0 };
    self.menus.open(at, contents, expected);
    if asks {
      self.ask_offers(false, cx);
    }
    cx.notify();
  }

  /// The folders the path has no room for, out of the "…" they are behind.
  /// The nearest first: the further from it, the further up.
  pub fn toggle_above(&mut self, cx: &mut Context<Self>) {
    let was = self.above_open();
    self.close_menu();
    cx.notify();
    let Some(from) = self.anchors.get("above").filter(|_| !was) else {
      return;
    };
    let mut hidden = crumbs(&self.path);
    hidden.truncate(self.folded);
    let rows = hidden.into_iter().rev().map(|(name, path)| {
      let glyph = match path.parent() {
        Some(_) => "folder",
        None if name.starts_with('\\') => "network",
        None => "disk",
      };
      MenuItem::new(glyph, name, Do::Go(path))
    });
    let contents = Contents {
      strip: Vec::new(),
      rows: rows.collect(),
    };
    self.about = MenuOf::Above;
    self.menus.open_beside(from, lithe::Line::Start, contents);
  }

  pub fn above_open(&self) -> bool {
    self.about == MenuOf::Above && self.menus.is_open()
  }

  /// Folds the menu away and lets go of who was asked for it.
  pub fn close_menu(&mut self) {
    self.menus.shut();
    self.drop_offers();
  }

  /// Ends the helper that waits for a choice, even one that hangs.
  fn drop_offers(&mut self) {
    let Some(id) = self.offered.job.take() else {
      return;
    };
    self.offered.found.clear();
    if let Some(at) = self.jobs.iter().position(|j| j.id == id) {
      self.jobs.remove(at).running.give_up();
    }
  }

  fn ask_offers(&mut self, all: bool, cx: &mut Context<Self>) {
    self.drop_offers();
    let paths = if self.about == MenuOf::Selection {
      self.paths.to_vec()
    } else {
      Vec::new()
    };
    let job = Job::Offers {
      within: self.path.clone(),
      paths,
      all,
    };
    let id = self.start(job, cx);
    self.offered.job = Some(id);
    self.offered.all = all;
  }

  /// They have all answered: they join the menu that is open.
  pub fn show_offers(&mut self, job: u64, cx: &mut Context<Self>) {
    if self.offered.job != Some(job) || !self.menus.is_open() {
      return;
    }
    let found = std::mem::take(&mut self.offered.found);
    let rows = rows(&mut found.into_iter().peekable(), 0);
    if self.offered.all {
      let strip = Vec::new();
      self.menus.open(self.menu_at, Contents { strip, rows }, 0);
    } else {
      self.offered.rows = rows.len();
      if !rows.is_empty() {
        self.menus.add(rows);
      }
    }
    cx.notify();
  }

  pub fn offers_failed(&mut self, job: u64) {
    if self.offered.job == Some(job) {
      self.offered.job = None;
      if self.offered.all {
        self.say_more("Windows didn't answer", false);
      }
    }
  }

  fn say_more(&mut self, label: &'static str, enabled: bool) {
    let rows = self.menus.contents().map(|c| &mut c.rows);
    let more = rows
      .into_iter()
      .flatten()
      .find(|r| matches!(r.act, Some(Do::More)));
    if let Some(row) = more {
      row.label = label.into();
      row.enabled = enabled;
    }
  }

  /// What a row or command that says `label` does, also in panels.
  pub fn act_called(&mut self, label: &str) -> Option<Do> {
    fn find(items: &[Item], label: &str) -> Option<Do> {
      items.iter().find_map(|i| {
        if i.label.as_ref() == label {
          i.act.clone()
        } else {
          find(&i.ways, label).or_else(|| find(&i.more, label))
        }
      })
    }
    let c = self.menus.contents()?;
    find(&c.strip, label).or_else(|| find(&c.rows, label))
  }

  fn selection_menu(&self) -> Contents<Do> {
    let paths = self.paths.to_vec();
    let many = paths.len() > 1;
    let folder = match paths.as_slice() {
      [one] => self
        .entries
        .iter()
        .any(|e| e.folder && self.picked.has(&e.name))
        .then(|| one.clone()),
      _ => None,
    };
    let mut open = MenuItem::new("open", "Open", Do::Open).hint("Enter");
    if let Some(f) = &folder {
      open = open.ways(elsewhere(f));
    }
    let mut rows = vec![open];
    if let Some(f) = &folder {
      rows.push(self.pin_item(f).apart());
      rows.extend(start_item(f, true));
    } else {
      // Videos and songs, together on one timeline.
      let mut picked = self.entries.iter().filter(|e| self.picked.has(&e.name));
      let code = picked.any(files_core::Entry::is_typescript);
      if !code
        && paths
          .iter()
          .all(|p| editor_core::is_media(p) || editor_core::is_project(p))
      {
        rows.push(MenuItem::new("videos", "Edit", Do::Edit));
      }
      if !many {
        rows.push(MenuItem::new("open", "Open with…", Do::OpenWith));
        let pin = paths.first().and_then(|p| start_item(p, false));
        rows.extend(pin.map(MenuItem::apart));
      }
    }
    if let [one] = paths.as_slice()
      && one.parent().is_some_and(|p| p != self.path)
    {
      rows.push(MenuItem::new(
        "open",
        "Open its folder",
        Do::Locate(one.clone()),
      ));
    }
    let copy = MenuItem::new("link", "Copy as path", Do::CopyPath(paths.clone()));
    let copy = copy.hint("Ctrl+Shift+C");
    rows.push(if folder.is_some() { copy } else { copy.apart() });
    if let Some(first) = paths.first() {
      rows.push(MenuItem::new(
        "window",
        "Show in Windows Explorer",
        Do::Reveal(first.clone()),
      ));
    }
    rows.push(MenuItem::new("info", "Properties", Do::Properties(paths)).hint("Alt+Enter"));
    rows.push(more());
    Contents {
      strip: vec![
        MenuItem::new("cut", "Cut", Do::Cut),
        MenuItem::new("copy", "Copy", Do::Copy),
        MenuItem::new("rename", "Rename", Do::Rename),
        MenuItem::new("trash", "Delete", Do::Delete),
      ],
      rows,
    }
  }

  fn folder_menu(&self) -> Contents<Do> {
    let here = self.path.clone();
    let hide = if self.hidden {
      "Hide hidden files"
    } else {
      "Show hidden files"
    };
    let sorts = [
      ("Name", Column::Name),
      ("Date modified", Column::Modified),
      ("Type", Column::Type),
      ("Size", Column::Size),
    ];
    let sorts = sorts.map(|(name, column)| {
      // The arrow marks the one in use; choosing it again turns it around.
      let glyph = if self.sort.column == column {
        Mark::Glyph("arrow")
      } else {
        Mark::None
      };
      MenuItem {
        mark: glyph,
        ..MenuItem::new("", name, Do::Sort(column))
      }
    });
    let sort = MenuItem {
      mark: Mark::Glyph("sort"),
      ..MenuItem::leading("Sort by", sorts.into())
    };
    let groups = Group::ALL.map(|group| MenuItem {
      mark: Mark::Tick(group == self.group),
      ..MenuItem::new("", group.name(), Do::Group(group))
    });
    let group = MenuItem {
      mark: Mark::Glyph("group"),
      ..MenuItem::leading("Group by", groups.into())
    };
    let views = View::ALL.map(|view| MenuItem {
      mark: Mark::Tick(view == self.view),
      ..MenuItem::new("", view.name(), Do::View(view)).hint(crate::views::shortcut(view))
    });
    let view = MenuItem {
      mark: Mark::Glyph(crate::views::glyph(self.view)),
      ..MenuItem::leading("View", views.into())
    };
    Contents {
      strip: vec![
        MenuItem::new("paste", "Paste", Do::Paste),
        MenuItem::new("newfolder", "New folder", Do::NewFolder).hint("Ctrl+Shift+N"),
        MenuItem::new("newfile", "New file", Do::NewFile).hint("Ctrl+Alt+N"),
        MenuItem::new("restart", "Refresh", Do::Refresh),
      ],
      rows: [
        vec![
          view,
          sort,
          group,
          MenuItem::new("hidden", hide, Do::Hidden).hint("Ctrl+H"),
        ],
        undo_items(),
        vec![
          MenuItem::new("terminal", "Open in Terminal", Do::Terminal(here.clone())).apart(),
          self.pin_item(&here),
          MenuItem::new("link", "Copy as path", Do::CopyPath(vec![here.clone()])),
          MenuItem::new("info", "Properties", Do::Properties(vec![here])),
          more(),
        ],
      ]
      .concat(),
    }
  }

  fn place_menu(&self, path: &Path) -> Contents<Do> {
    let mut rows = vec![
      MenuItem::new("open", "Open", Do::Go(path.to_path_buf())).ways(elsewhere(path)),
      self.pin_item(path).apart(),
    ];
    if let Some(at) = self.places.iter().position(|p| p.path == path) {
      let shift = |by| Do::Pins(Edit::Shift(path.to_path_buf(), by));
      let last = at + 1 == self.places.len();
      let ways = vec![
        MenuItem::new("up", "Move up", shift(-1)).enabled(at > 0),
        MenuItem::new("down", "Move down", shift(1)).enabled(!last),
      ];
      rows.push(MenuItem::one_of("move", "Move", ways));
    }
    rows.push(
      MenuItem::new(
        "info",
        "Properties",
        Do::Properties(vec![path.to_path_buf()]),
      )
      .apart(),
    );
    Contents {
      strip: Vec::new(),
      rows,
    }
  }

  /// The menu of a place that moved says where it can go now.
  pub fn renew_place_menu(&mut self) {
    if let MenuOf::Place(path) = self.about.clone() {
      let now = self.place_menu(&path);
      if let Some(c) = self.menus.contents() {
        *c = now;
      }
    }
  }

  fn pin_item(&self, path: &Path) -> Item {
    if self.is_pinned(path) {
      let edit = Edit::Unpin(path.into());
      MenuItem::new("unpin", "Unpin from sidebar", Do::Pins(edit))
    } else {
      MenuItem::new("pin", "Pin to sidebar", Do::Pins(Edit::Pin(path.into())))
    }
  }

  /// The menu key: beside what is selected, or for the folder.
  pub fn menu_by_key(&mut self, all: bool, cx: &mut Context<Self>) {
    let list = self.list.bounds().origin;
    let row = self
      .picked
      .lead()
      .filter(|n| self.picked.has(n))
      .and_then(|_| self.lead_at());
    let (of, (x, y)) = match row {
      Some(i) => {
        let l = self.layout.clone();
        let (x, y) = l.at(i);
        let y = y + l.tall * 0.5 + f32::from(self.list.offset().y);
        (
          MenuOf::Selection,
          (x + (l.wide * 0.5).min(52.0), y.max(0.0)),
        )
      }
      None => (MenuOf::Folder, (60.0, 20.0)),
    };
    self.open_menu(of, point(list.x + px(x), list.y + px(y)), cx);
    if all {
      self.ask_offers(true, cx);
    }
  }

  pub fn copy_paths(&mut self, cx: &mut Context<Self>) {
    let paths = if self.paths.is_empty() {
      vec![self.path.clone()]
    } else {
      self.paths.to_vec()
    };
    self.copy_path_text(&paths, cx);
  }

  fn copy_path_text(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
    // Quoted, as Windows does, so that a command line takes them as they are.
    let text: Vec<String> = paths
      .iter()
      .map(|p| format!("\"{}\"", p.display()))
      .collect();
    cx.write_to_clipboard(ClipboardItem::new_string(text.join("\r\n")));
    self.tell(
      if paths.len() == 1 {
        "Path copied"
      } else {
        "Paths copied"
      },
      cx,
    );
  }

  pub fn show_properties(&mut self, window: &Window, cx: &mut Context<Self>) {
    self.open_sheet(self.about_what(), window, cx);
  }

  /// The window with what there is to know about these.
  fn open_sheet(&mut self, paths: Vec<PathBuf>, window: &Window, cx: &mut Context<Self>) {
    let known = match paths.as_slice() {
      [one] => self.known(one),
      _ => Known::default(),
    };
    let helpers = self.helpers.clone();
    let opened = crate::sheet::open(paths, known, helpers, window.bounds(), cx);
    cx.spawn(async move |this, cx| {
      if let Err(e) = opened.await {
        let _ = this.update(cx, |this, cx| this.tell(format!("No window: {e}"), cx));
      }
    })
    .detach();
  }

  /// Steps for the properties of what is selected: `properties` opens them,
  /// `sheet=…` is done there.
  pub fn demo_sheet(&mut self, name: &str, arg: &str, cx: &mut Context<Self>) -> bool {
    match name {
      "properties" => self.wish_for(Do::Properties(self.about_what())),
      "sheet" => {
        for window in cx.windows() {
          if let Some(sheet) = window.downcast::<crate::sheet::Sheet>() {
            // It may be closing.
            let _ = sheet.update(cx, |s, window, cx| s.demo(arg, window, cx));
          }
        }
      }
      _ => return false,
    }
    true
  }

  /// What is selected, or else the folder itself.
  fn about_what(&self) -> Vec<PathBuf> {
    if self.paths.is_empty() {
      vec![self.path.clone()]
    } else {
      self.paths.to_vec()
    }
  }

  fn known(&mut self, path: &Path) -> Known {
    let here = self.entries.clone();
    let listed = here.iter().find(|e| self.path.join(&e.name) == path);
    // What isn't listed here is the folder itself, or a place.
    let folder = Entry {
      name: OsString::new(),
      label: String::new(),
      folder: true,
      size: 0,
      modified: None,
      hidden: false,
    };
    let (picture, kind) = self.pictures.of(listed.unwrap_or(&folder), path);
    Known { kind, picture }
  }

  fn carry_out(&mut self, id: u32) {
    let Some(job) = self.offered.job.take() else {
      return;
    };
    self.offered.chose = Some(job);
    if let Some(j) = self.jobs.iter().find(|j| j.id == job) {
      j.running.choose(id);
    }
  }
}

/// The other places a folder can be opened in.
fn elsewhere(folder: &Path) -> Vec<Item> {
  vec![
    MenuItem::new("tab", "Open in new tab", Do::Tab(folder.into())),
    MenuItem::new("newwindow", "Open in new window", Do::Window(folder.into())),
  ]
}

/// What there is to undo and to redo, if anything.
fn undo_items() -> Vec<Item> {
  let ways = [
    (Way::Back, "undo", "Ctrl+Z"),
    (Way::Again, "redo", "Ctrl+Y"),
  ];
  let mut items: Vec<Item> = ways
    .into_iter()
    .filter_map(|(way, glyph, hint)| {
      let label = crate::undo::label(way)?;
      Some(MenuItem::new(glyph, label, Do::Undo(way)).hint(hint))
    })
    .collect();
  if let Some(first) = items.first_mut() {
    first.apart = true;
  }
  items
}

fn more() -> Item {
  MenuItem::new("more", "Show more options", Do::More)
    .hint("Shift+F10")
    .apart()
}

impl MenuHost for Explorer {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn turned_away(&mut self, cx: &mut Context<Self>) {
    self.close_menu();
    cx.notify();
  }

  fn chose(&mut self, act: Do, window: &mut Window, cx: &mut Context<Self>) -> bool {
    match act {
      Do::More => {
        self.say_more("Asking Windows…", true);
        self.ask_offers(true, cx);
        return true;
      }
      Do::Offer(id) => self.carry_out(id),
      _ => self.drop_offers(),
    }
    match act {
      Do::Open => self.open_selected(cx),
      Do::Edit => self.more.home().edit(&self.paths),
      Do::OpenWith => {
        if let Some(path) = self.paths.first().cloned() {
          self.start(Job::OpenWith(path), cx);
        }
      }
      Do::Go(path) => self.go(&path, cx),
      Do::Tab(path) => self.open_tab(path, true, cx),
      Do::Window(path) => self.new_window(&path),
      Do::Cut => self.keep(true, cx),
      Do::Copy => self.keep(false, cx),
      Do::Paste => self.paste(cx),
      Do::Rename => self.rename(window, cx),
      Do::Delete if window.modifiers().shift => self.ask_erase(cx),
      Do::Delete => self.recycle(cx),
      Do::Start(put) => shelf::put(put),
      Do::Pins(edit) => {
        // Moving is seldom done with one step.
        let stays = matches!(edit, Edit::Shift(..));
        self.edit_places(edit, cx);
        return stays;
      }
      Do::CopyPath(paths) => self.copy_path_text(&paths, cx),
      Do::Properties(paths) => self.open_sheet(paths, window, cx),
      Do::Reveal(path) => {
        self.start(Job::Reveal(path), cx);
      }
      Do::Terminal(path) => {
        self.start(Job::Terminal(path), cx);
      }
      Do::NewFolder => self.new_folder(cx),
      Do::NewFile => self.new_file(cx),
      Do::Undo(way) => self.go_through(way, cx),
      Do::Locate(path) => self.locate(&path, cx),
      Do::Group(group) => self.group_by(group, cx),
      Do::Sort(column) => self.sort_by(column, cx),
      Do::View(view) => self.set_view(view, cx),
      Do::Hidden => self.toggle_hidden(cx),
      Do::Refresh => self.reload(cx),
      Do::More | Do::Offer(_) => {}
    }
    false
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn offers_become_rows_and_panels() {
    let offer = |depth, id, label: &str| Offer {
      depth,
      id,
      label: label.into(),
      enabled: true,
      ..Offer::default()
    };
    let flat = vec![
      offer(0, 1, "WinRAR"),
      offer(1, 2, "Add"),
      offer(1, 3, "Extract"),
      offer(0, 4, "Scan"),
    ];
    let rows = rows(&mut flat.into_iter().peekable(), 0);
    let names = |r: &[Item]| r.iter().map(|i| i.label.to_string()).collect::<Vec<_>>();
    assert_eq!(names(&rows), ["WinRAR", "Scan"]);
    assert_eq!(names(&rows[0].more), ["Add", "Extract"]);
  }
}
