//! The menus: of a process, a service, a program that starts with Windows, a
//! resource, and of the list itself. The common commands are a strip nearest
//! the pointer, as in the Explorer.

use std::path::Path;

use gpui::{ClipboardItem, Context, Pixels, Point, Window};
use look::{Contents, Mark, MenuHost, MenuItem, Menus};
use plugin::At;
use tasks_core::action::{Action, Verb};
use tasks_core::startup::StartupItem;
use tasks_core::sys::{self, Place};
use tasks_core::tree::{Column, Row};
use tasks_core::{Service, ServiceState};

use crate::app::{Chosen, Ending, Fold, Page, Resource, Tasks};
use crate::processes::ROW;

#[derive(Clone, Debug)]
pub enum Do {
  End(Chosen),
  Fold(Chosen, bool),
  FoldAll(bool),
  Sort(Column),
  Act(Action),
  Reveal(String),
  /// A text, and what to say once it is copied.
  Copy(String, &'static str),
  Open(Place),
  /// The services in a process.
  Services(u32),
  /// The process of a service.
  Process(u32),
  EachCore(bool),
}

/// Every menu has these in its strip, in the same order after its own.
fn strip(
  first: Vec<MenuItem<Do>>,
  path: Option<String>,
  copy: Do,
  find: &str,
) -> Vec<MenuItem<Do>> {
  let mut out = first;
  if let Some(path) = path {
    let there = !path.is_empty();
    out.push(MenuItem::new("folder", "Location", Do::Reveal(path)).enabled(there));
  }
  out.push(MenuItem::new("copy", "Copy", copy));
  out.push(MenuItem::new(
    "search",
    "Look up",
    Do::Open(Place::Search(find.into())),
  ));
  out
}

fn leading(glyph: &'static str, label: &'static str, more: Vec<MenuItem<Do>>) -> MenuItem<Do> {
  MenuItem {
    mark: Mark::Glyph(glyph),
    ..MenuItem::leading(label, more)
  }
}

impl Tasks {
  fn open_menu(
    &mut self,
    about: String,
    contents: Contents<Do>,
    at: Point<Pixels>,
    cx: &mut Context<Self>,
  ) {
    self.asked = about;
    self.menus.open(at, contents, 0);
    cx.notify();
  }

  /// How lit a line is because its menu is open.
  pub fn asked_about(&mut self, key: &str) -> f32 {
    let open = self.menus.is_open() && self.asked == key;
    self.m.spring(
      lithe::Key::new("asked:").join(key),
      f32::from(u8::from(open)),
      lithe::SpringCfg::SNAPPY,
    )
  }

  /// Opens the menu of a line.
  pub fn ask(&mut self, c: Chosen, at: Point<Pixels>, cx: &mut Context<Self>) {
    self.choose(Some(c));
    let Some((name, _)) = self.describe(c) else {
      return;
    };
    let (glyph, label) = match self.ending(c) {
      Ending::Shell(_) => ("restart", "Restart"),
      _ => ("end", "End task"),
    };
    let path = self.path_of(c);
    let file = path
      .as_deref()
      .and_then(|p| p.rsplit('\\').next())
      .unwrap_or(&name);
    let mut all = format!("{name}\nPID {}", c.id.pid);
    if let Some(path) = &path {
      all = format!("{all}\n{path}");
    }
    let strip = strip(
      vec![MenuItem::new(glyph, label, Do::End(c)).hint("Del")],
      Some(path.clone().unwrap_or_default()),
      Do::Copy(all, "Name, PID and path copied"),
      file,
    );
    let mut rows = Vec::new();
    let group = self.group_of(c);
    if c.whole && group.is_some_and(|g| g.members.len() > 1) {
      let open = self.open.contains(&c.id);
      let (label, hint) = if open {
        ("Hide its processes", "←")
      } else {
        ("Show its processes", "→")
      };
      rows.push(MenuItem::new("processes", label, Do::Fold(c, !open)).hint(hint));
    }
    let hosts = group.and_then(|g| {
      let mut members = g.members.iter().filter(|m| c.whole || m.id == c.id);
      members.find_map(|m| {
        let hosted = self.services.iter().filter(|s| s.pid == m.id.pid).count();
        (hosted > 0).then_some((m.id.pid, hosted))
      })
    });
    if let Some((pid, count)) = hosts {
      let label = if count == 1 {
        "Go to its service"
      } else {
        "Go to its services"
      };
      rows.push(MenuItem::new("services", label, Do::Services(pid)));
    }
    let copies = vec![
      MenuItem::new("program", "Name", Do::Copy(name, "Name copied")),
      MenuItem::new(
        "processes",
        "PID",
        Do::Copy(c.id.pid.to_string(), "PID copied"),
      ),
      MenuItem::new(
        "folder",
        "Path",
        Do::Copy(path.clone().unwrap_or_default(), "Path copied"),
      )
      .enabled(path.is_some()),
    ];
    rows.push(leading("copy", "Copy only", copies));
    self.open_menu(String::new(), Contents { strip, rows }, at, cx);
  }

  /// What is about the list rather than one line of it.
  fn arranging(&self) -> Vec<MenuItem<Do>> {
    let columns = [
      (Column::Name, "Name"),
      (Column::Cpu, "CPU"),
      (Column::Memory, "Memory"),
      (Column::Io, "I/O"),
      (Column::Gpu, "GPU"),
    ];
    let sorts = columns.map(|(column, name)| {
      let item = MenuItem::new("arrow", name, Do::Sort(column));
      if self.sort.column == column {
        item.hint(if self.sort.descending {
          "Highest first"
        } else {
          "Lowest first"
        })
      } else {
        MenuItem {
          mark: Mark::None,
          ..item
        }
      }
    });
    let any = !self.open.is_empty();
    vec![
      leading("sort", "Sort by", sorts.into()),
      MenuItem::new(
        "processes",
        if any {
          "Hide all processes"
        } else {
          "Show all processes"
        },
        Do::FoldAll(!any),
      ),
    ]
  }

  /// The menu of the process list: its heads, its headings, its empty part.
  pub fn ask_list(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    let contents = Contents {
      strip: Vec::new(),
      rows: self.arranging(),
    };
    self.open_menu(String::new(), contents, at, cx);
  }

  pub fn ask_service(
    &mut self,
    key: String,
    s: &Service,
    at: Point<Pixels>,
    cx: &mut Context<Self>,
  ) {
    let act = |verb| {
      Do::Act(Action::Service {
        name: s.name.clone(),
        verb,
      })
    };
    let idle = !self.working.contains(&s.name);
    let running = s.state == ServiceState::Running;
    let switch = if running {
      MenuItem::new("stop", "Stop", act(Verb::Stop))
    } else {
      MenuItem::new("play", "Start", act(Verb::Start))
    };
    let first = vec![
      switch.enabled(idle && s.state != ServiceState::Between),
      MenuItem::new("restart", "Restart", act(Verb::Restart)).enabled(idle && running),
    ];
    let all = format!("{}\n{}", s.title, s.name);
    let strip = strip(
      first,
      None,
      Do::Copy(all, "Title and name copied"),
      &format!("{} service", s.name),
    );
    let rows = vec![
      MenuItem::new("processes", "Go to its process", Do::Process(s.pid)).enabled(s.pid != 0),
      MenuItem::new("open", "Open Windows’ Services", Do::Open(Place::Services)).apart(),
    ];
    self.open_menu(key, Contents { strip, rows }, at, cx);
  }

  pub fn ask_startup(
    &mut self,
    key: String,
    item: &StartupItem,
    at: Point<Pixels>,
    cx: &mut Context<Self>,
  ) {
    let (glyph, label) = if item.enabled {
      ("stop", "Disable")
    } else {
      ("play", "Enable")
    };
    let switch = Action::Startup {
      scope: item.scope,
      name: item.name.clone(),
      enable: !item.enabled,
    };
    let name = item.name.trim_end_matches(".lnk");
    let strip = strip(
      vec![MenuItem::new(glyph, label, Do::Act(switch))],
      Some(item.path.clone().unwrap_or_default()),
      Do::Copy(
        format!("{name}\n{}", item.command),
        "Name and command copied",
      ),
      name,
    );
    let rows = vec![MenuItem::new(
      "open",
      "Open Startup settings",
      Do::Open(Place::Startup),
    )];
    self.open_menu(key, Contents { strip, rows }, at, cx);
  }

  /// The menu of a resource, with its figures as text.
  pub fn ask_resource(
    &mut self,
    key: String,
    resource: &Resource,
    figures: String,
    at: Point<Pixels>,
    cx: &mut Context<Self>,
  ) {
    let mut rows = vec![MenuItem::new(
      "copy",
      "Copy these figures",
      Do::Copy(figures, "Figures copied"),
    )];
    if *resource == Resource::Cpu {
      let each = self.each_core;
      let label = if each {
        "Show the overall graph"
      } else {
        "Show each processor"
      };
      rows.push(MenuItem::new("performance", label, Do::EachCore(!each)));
    }
    rows.push(MenuItem::new("open", "Open Resource Monitor", Do::Open(Place::Resources)).apart());
    let contents = Contents {
      strip: Vec::new(),
      rows,
    };
    self.open_menu(key, contents, at, cx);
  }

  fn fold_all(&mut self, open: bool, cx: &mut Context<Self>) {
    let many: Vec<_> = self
      .groups
      .iter()
      .filter(|g| g.members.len() > 1)
      .map(|g| g.id)
      .collect();
    for id in many {
      self.set_fold(Fold::Group(id), open, cx);
    }
  }

  fn search_for(&mut self, text: &str, cx: &mut Context<Self>) {
    self.search.update(cx, |s, cx| s.set_text(text, cx));
    self.searched(cx);
  }

  /// Chooses the line of a process, wherever it is, and brings it into view.
  fn find_process(&mut self, pid: u32, cx: &mut Context<Self>) {
    self.go(Page::Processes, cx);
    self.search_for("", cx);
    let found = self.groups.iter().find_map(|g| {
      let member = g.members.iter().find(|m| m.id.pid == pid)?;
      Some((g.kind, g.id, g.members.len() > 1, member.id))
    });
    let Some((kind, group, many, id)) = found else {
      self.say("It has ended", cx);
      return;
    };
    self.set_fold(Fold::Section(kind), true, cx);
    if many {
      self.set_fold(Fold::Group(group), true, cx);
    }
    let chosen = Chosen { id, whole: !many };
    self.choose(Some(chosen));
    if let Some(row) = self
      .rows
      .iter()
      .position(|r| !matches!(r, Row::Section(_)) && self.chosen_at(*r) == Some(chosen))
    {
      let view = f32::from(self.list.bounds().size.height);
      let top = row as f32 * ROW - view * 0.3;
      self.bars.scroll_to("processes", top.max(0.0));
    }
  }

  /// Shows a file where it is, in our Explorer.
  pub fn reveal(&self, path: String, cx: &mut Context<Self>) {
    let home = self.home.clone();
    Self::ask_system(cx, move || {
      sys::there(&path)?;
      if let Some(at) = At::file(Path::new(&path)) {
        home.show(at);
      }
      Ok(())
    });
  }

  /// Asked to confirm: the menu stays for the answer.
  fn confirm(&mut self, c: Chosen) -> bool {
    let armed = self.is_armed(c);
    let us = self.ending(c) == Ending::Us;
    if armed && let Some(end) = self.menus.contents().and_then(|m| m.strip.first_mut()) {
      let label = if us { "Quit Winoxide?" } else { "Really end?" };
      end.label = label.into();
      end.danger = true;
    }
    armed
  }
}

impl MenuHost for Tasks {
  type Act = Do;

  fn menus(&mut self) -> &mut Menus<Do> {
    &mut self.menus
  }

  fn chose(&mut self, act: Do, _: &mut Window, cx: &mut Context<Self>) -> bool {
    match act {
      Do::End(c) => {
        self.end(c, cx);
        return self.confirm(c);
      }
      Do::Fold(c, open) => self.set_fold(Fold::Group(c.id), open, cx),
      Do::FoldAll(open) => self.fold_all(open, cx),
      Do::Sort(column) => self.sort_by(column, cx),
      Do::Act(action) => self.act(action, false, cx),
      Do::Reveal(path) => self.reveal(path, cx),
      Do::Copy(text, said) => {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.say(said, cx);
      }
      Do::Open(place) => Self::ask_system(cx, move || sys::open(&place)),
      Do::Services(pid) => {
        self.go(Page::Services, cx);
        self.search_for(&pid.to_string(), cx);
      }
      Do::Process(pid) => self.find_process(pid, cx),
      Do::EachCore(each) => {
        self.resource = Resource::Cpu;
        self.each_core = each;
      }
    }
    false
  }
}
