//! Groups processes the way people think of them: one app, its helpers
//! inside, under Apps, Background or Windows.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use crate::{Proc, ProcId, Snapshot};

/// Processes that only serve the one that started them.
const HELPERS: [&str; 4] = [
  "msedgewebview2.exe",
  "conhost.exe",
  "crashpad_handler.exe",
  "openconsole.exe",
];
/// Parents everything hangs from; never an app's leader.
const HOSTS: [&str; 6] = [
  "explorer.exe",
  "services.exe",
  "svchost.exe",
  "wininit.exe",
  "winlogon.exe",
  "userinit.exe",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
  App,
  Background,
  Windows,
}

impl Kind {
  pub const ALL: [Kind; 3] = [Kind::App, Kind::Background, Kind::Windows];

  #[must_use]
  pub fn title(self) -> &'static str {
    match self {
      Kind::App => "Apps",
      Kind::Background => "Background processes",
      Kind::Windows => "Windows processes",
    }
  }
}

/// What processes use, added up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
  pub cpu: f32,
  pub memory: u64,
  pub io: f32,
  pub gpu: f32,
}

impl Usage {
  fn add(&mut self, other: Usage) {
    self.cpu += other.cpu;
    self.memory += other.memory;
    self.io += other.io;
    self.gpu = (self.gpu + other.gpu).min(100.0);
  }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
  pub id: ProcId,
  pub name: String,
  pub path: Option<String>,
  /// Its window's title, or the services it hosts.
  pub detail: String,
  pub usage: Usage,
  pub hung: bool,
  pub suspended: bool,
}

impl Member {
  /// Its detail, unless that only repeats the name it would stand beside.
  #[must_use]
  pub fn detail_beside(&self, name: &str) -> &str {
    if self.detail.eq_ignore_ascii_case(name) {
      ""
    } else {
      &self.detail
    }
  }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
  /// The process it all started from; first in `members`.
  pub id: ProcId,
  pub kind: Kind,
  pub name: String,
  pub usage: Usage,
  pub members: Vec<Member>,
}

impl Group {
  #[must_use]
  pub fn leader(&self) -> Option<&Member> {
    self.members.first()
  }

  #[must_use]
  pub fn hung(&self) -> bool {
    self.members.iter().any(|m| m.hung)
  }

  /// Suspended as a whole, as a store app that was put away is.
  #[must_use]
  pub fn suspended(&self) -> bool {
    self.members.iter().all(|m| m.suspended)
  }

  #[must_use]
  pub fn ids(&self) -> Vec<ProcId> {
    self.members.iter().map(|m| m.id).collect()
  }

  fn matches(&self, needle: &str) -> bool {
    self.name.to_lowercase().contains(needle)
      || self.members.iter().any(|m| {
        m.name.to_lowercase().contains(needle)
          || m.detail.to_lowercase().contains(needle)
          || m.id.pid.to_string() == needle
      })
  }
}

/// What is known about processes besides the snapshot.
pub struct Known<'a> {
  /// Descriptions by executable path.
  pub descriptions: &'a HashMap<String, String>,
  pub gpu_by_pid: &'a HashMap<u32, f32>,
  /// Titles of the services each process hosts.
  pub services: &'a HashMap<u32, Vec<String>>,
  pub windows_dir: &'a str,
}

fn is_any(name: &str, list: &[&str]) -> bool {
  list.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// The process `p` belongs under: the topmost one it descends from that is
/// the same program, and for a helper, whatever it helps.
fn leader<'a>(p: &'a Proc, by_pid: &HashMap<u32, &'a Proc>) -> &'a Proc {
  let mut at = p;
  // Bounded: parent ids are only hints and could form a loop.
  for _ in 0..64 {
    let Some(parent) = by_pid.get(&at.raw.parent) else {
      break;
    };
    // A parent that is younger only inherited a dead one's id.
    let real = parent.raw.id.created <= at.raw.id.created && parent.raw.id != at.raw.id;
    let same = parent.raw.name.eq_ignore_ascii_case(&at.raw.name);
    let helps = is_any(&at.raw.name, &HELPERS);
    if !real || is_any(&parent.raw.name, &HOSTS) || !(same || helps) {
      break;
    }
    at = parent;
  }
  at
}

/// Every group of the snapshot, in no particular order.
#[must_use]
pub fn groups(snapshot: &Snapshot, known: &Known) -> Vec<Group> {
  let by_pid: HashMap<u32, &Proc> = snapshot.procs.iter().map(|p| (p.raw.id.pid, p)).collect();
  let mut gathered: HashMap<ProcId, Vec<&Proc>> = HashMap::new();
  for p in &snapshot.procs {
    gathered
      .entry(leader(p, &by_pid).raw.id)
      .or_default()
      .push(p);
  }
  gathered
    .into_iter()
    .map(|(id, mut procs)| {
      // The leader first, then by age: a stable order.
      procs.sort_by_key(|p| (p.raw.id != id, p.raw.id.created, p.raw.id.pid));
      group(id, &procs, snapshot, known)
    })
    .collect()
}

fn group(id: ProcId, procs: &[&Proc], snapshot: &Snapshot, known: &Known) -> Group {
  let members: Vec<Member> = procs.iter().map(|p| member(p, snapshot, known)).collect();
  let mut usage = Usage::default();
  for m in &members {
    usage.add(m.usage);
  }
  let has_window = procs
    .iter()
    .any(|p| snapshot.windows.contains_key(&p.raw.id.pid));
  let system = members
    .first()
    .is_none_or(|m| m.path.as_ref().is_none_or(|p| within(p, known.windows_dir)));
  let kind = if has_window {
    Kind::App
  } else if system {
    Kind::Windows
  } else {
    Kind::Background
  };
  let name = members.first().map(|m| m.name.clone()).unwrap_or_default();
  Group {
    id,
    kind,
    name,
    usage,
    members,
  }
}

/// `path` lies under `dir`, as a folder and not just as text.
fn within(path: &str, dir: &str) -> bool {
  !dir.is_empty()
    && path
      .get(..dir.len())
      .is_some_and(|start| start.eq_ignore_ascii_case(dir))
    && path.as_bytes().get(dir.len()) == Some(&b'\\')
}

fn member(p: &Proc, snapshot: &Snapshot, known: &Known) -> Member {
  let pid = p.raw.id.pid;
  let path = snapshot.paths.get(&p.raw.id).cloned();
  let window = snapshot.windows.get(&pid);
  let services = known.services.get(&pid);
  let described = path.as_ref().and_then(|p| known.descriptions.get(p));
  let mut name = described.map_or_else(
    || {
      let n = &p.raw.name;
      n.strip_suffix(".exe").unwrap_or(n).to_string()
    },
    Clone::clone,
  );
  let hosts = p.raw.name.eq_ignore_ascii_case("svchost.exe");
  let detail = match (window, services) {
    (Some(w), _) => w.title.clone(),
    (None, Some(s)) if hosts => {
      name = match s.as_slice() {
        [one] => format!("Service Host: {one}"),
        many => format!("Service Host ({})", many.len()),
      };
      if s.len() > 1 {
        s.join(", ")
      } else {
        String::new()
      }
    }
    _ => String::new(),
  };
  Member {
    id: p.raw.id,
    name,
    path,
    detail,
    usage: Usage {
      cpu: p.cpu,
      memory: p.raw.memory,
      io: p.io,
      gpu: known.gpu_by_pid.get(&pid).copied().unwrap_or(0.0),
    },
    hung: window.is_some_and(|w| w.hung),
    suspended: p.raw.suspended,
  }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
  Name,
  Cpu,
  Memory,
  Io,
  Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
  pub column: Column,
  pub descending: bool,
}

impl Sort {
  fn compare(self, (an, au): (&str, Usage), (bn, bu): (&str, Usage)) -> Ordering {
    let names = || an.to_lowercase().cmp(&bn.to_lowercase());
    // As finely as the figures are shown: lines that read the same don't
    // trade places.
    let tenths = |v: f32| (v * 10.0).round() as i64;
    let by = match self.column {
      Column::Name => names(),
      Column::Cpu => tenths(au.cpu).cmp(&tenths(bu.cpu)),
      Column::Memory => (au.memory / 1_000_000).cmp(&(bu.memory / 1_000_000)),
      Column::Io => ((au.io / 1e3) as i64).cmp(&((bu.io / 1e3) as i64)),
      Column::Gpu => tenths(au.gpu).cmp(&tenths(bu.gpu)),
    };
    let by = if self.descending { by.reverse() } else { by };
    by.then_with(names)
  }
}

/// One line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Row {
  Section(Kind),
  /// Index into the groups.
  Group(usize),
  /// Indexes of a group and one of its members.
  Member(usize, usize),
}

/// The order things were last shown in, to hold it while the pointer is there.
#[derive(Clone, Debug, Default)]
pub struct Order(HashMap<ProcId, usize>);

impl Order {
  #[must_use]
  pub fn of(groups: &[Group]) -> Self {
    let ids = groups
      .iter()
      .flat_map(|g| std::iter::once(g.id).chain(g.members.iter().skip(1).map(|m| m.id)));
    Self(ids.enumerate().map(|(i, id)| (id, i)).collect())
  }

  fn place(&self, id: ProcId) -> usize {
    self.0.get(&id).copied().unwrap_or(usize::MAX)
  }
}

/// Sorts groups and their members; with `held`, keeps that order instead and
/// puts newcomers after it. The leader stays first in its group.
pub fn arrange(groups: &mut [Group], sort: Sort, held: Option<&Order>) {
  for g in groups.iter_mut() {
    if let Some((_, rest)) = g.members.split_first_mut() {
      rest.sort_by(|a, b| {
        held
          .map_or(Ordering::Equal, |o| o.place(a.id).cmp(&o.place(b.id)))
          .then_with(|| sort.compare((&a.name, a.usage), (&b.name, b.usage)))
          .then_with(|| a.id.cmp(&b.id))
      });
    }
  }
  groups.sort_by(|a, b| {
    a.kind
      .cmp(&b.kind)
      .then_with(|| held.map_or(Ordering::Equal, |o| o.place(a.id).cmp(&o.place(b.id))))
      .then_with(|| sort.compare((&a.name, a.usage), (&b.name, b.usage)))
      .then_with(|| a.id.cmp(&b.id))
  });
}

/// What the list is narrowed to.
#[derive(Clone, Copy, Debug)]
pub enum Sought<'a> {
  /// Those that match; all, if it is empty.
  Words(&'a str),
  /// These processes; none while they aren't known.
  These(Option<&'a HashSet<ProcId>>),
}

/// The lines to show for arranged `groups`.
#[must_use]
pub fn rows<S: BuildHasher>(
  groups: &[Group],
  open: &HashSet<ProcId, S>,
  closed_sections: &HashSet<Kind, S>,
  sought: Sought,
) -> Vec<Row> {
  let needle = match sought {
    Sought::Words(words) => words.trim().to_lowercase(),
    Sought::These(_) => String::new(),
  };
  let these = match sought {
    Sought::These(ids) => Some(ids),
    Sought::Words(_) => None,
  };
  let is_one = |id: &ProcId| these.is_none_or(|ids| ids.is_some_and(|ids| ids.contains(id)));
  let fits = |g: &Group| match these {
    Some(_) => g.members.iter().any(|m| is_one(&m.id)),
    None => needle.is_empty() || g.matches(&needle),
  };
  let all = these.is_none() && needle.is_empty();
  let mut out = Vec::with_capacity(groups.len() + 3);
  for kind in Kind::ALL {
    let shown: Vec<usize> = groups
      .iter()
      .enumerate()
      .filter(|(_, g)| g.kind == kind && fits(g))
      .map(|(i, _)| i)
      .collect();
    if shown.is_empty() {
      continue;
    }
    out.push(Row::Section(kind));
    // A search looks everywhere, folded sections included.
    if all && closed_sections.contains(&kind) {
      continue;
    }
    for i in shown {
      out.push(Row::Group(i));
      let members = &groups[i].members;
      // Which one it is, is what was asked.
      if members.len() > 1 && (these.is_some() || open.contains(&groups[i].id)) {
        let shown = (0..members.len()).filter(|m| is_one(&members[*m].id));
        out.extend(shown.map(|m| Row::Member(i, m)));
      }
    }
  }
  out
}

/// Where a line goes while what it belongs to folds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
  pub row: Row,
  pub y: f32,
  /// Nothing of the line shows below this.
  pub end: f32,
}

/// The place of every one of `rows`, each `height` tall, and the height of
/// them all. `unfolded` says how much of what a section or a group holds
/// shows, from 0 to 1.
pub fn places(
  rows: &[Row],
  height: f32,
  mut unfolded: impl FnMut(Row) -> f32,
) -> (Vec<Place>, f32) {
  /// Ends a block at what shows of it and returns where that is.
  fn shut(out: &mut [Place], (first, top, shown): (usize, f32, f32), y: f32) -> f32 {
    if shown >= 1.0 {
      return y;
    }
    let end = top + (y - top) * shown.max(0.0);
    for p in &mut out[first..] {
      p.end = p.end.min(end);
    }
    end
  }
  let mut out: Vec<Place> = Vec::with_capacity(rows.len());
  let (mut section, mut group) = (None, None);
  let mut y = 0.0;
  for row in rows {
    if !matches!(row, Row::Member(..))
      && let Some(block) = group.take()
    {
      y = shut(&mut out, block, y);
    }
    if matches!(row, Row::Section(_))
      && let Some(block) = section.take()
    {
      y = shut(&mut out, block, y);
    }
    out.push(Place {
      row: *row,
      y,
      end: f32::INFINITY,
    });
    y += height;
    let block = |shown| Some((out.len(), y, shown));
    match row {
      Row::Section(_) => section = block(unfolded(*row)),
      Row::Group(_) => group = block(unfolded(*row)),
      Row::Member(..) => {}
    }
  }
  for block in [group, section].into_iter().flatten() {
    y = shut(&mut out, block, y);
  }
  (out, y)
}

/// Whether a chosen line, a process and if it stands for its whole group, is
/// among `rows`. Nothing chosen counts as shown.
#[must_use]
pub fn still_shown(rows: &[Row], groups: &[Group], chosen: Option<(ProcId, bool)>) -> bool {
  let Some((id, whole)) = chosen else {
    return true;
  };
  rows.iter().any(|r| match *r {
    Row::Section(_) => false,
    Row::Group(g) => whole && groups.get(g).is_some_and(|g| g.id == id),
    Row::Member(g, m) => {
      !whole
        && groups
          .get(g)
          .and_then(|g| g.members.get(m))
          .is_some_and(|m| m.id == id)
    }
  })
}

/// What a resource is busiest with, in a sentence.
#[must_use]
pub fn busiest(groups: &[Group], cpu: f32, memory_percent: f32) -> String {
  let top = |key: fn(&Group) -> f32| groups.iter().max_by(|a, b| key(a).total_cmp(&key(b)));
  if memory_percent >= 85.0
    && let Some(g) = top(|g| g.usage.memory as f32)
  {
    return format!(
      "Memory is nearly full. {} uses the most, {}.",
      g.name,
      crate::format::bytes(g.usage.memory)
    );
  }
  if cpu >= 25.0
    && let Some(g) = top(|g| g.usage.cpu)
  {
    return format!(
      "{} is using the most CPU, {}.",
      g.name,
      crate::format::percent(g.usage.cpu)
    );
  }
  if let Some(g) = top(|g| g.usage.gpu)
    && g.usage.gpu >= 40.0
  {
    return format!(
      "{} is using the most GPU, {}.",
      g.name,
      crate::format::percent(g.usage.gpu)
    );
  }
  "Nothing is under pressure.".to_string()
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{RawProc, WindowInfo};

  fn proc(pid: u32, parent: u32, name: &str, cpu: f32) -> Proc {
    Proc {
      raw: RawProc {
        id: ProcId {
          pid,
          created: i64::from(pid),
        },
        parent,
        name: name.into(),
        ..RawProc::default()
      },
      cpu,
      io: 0.0,
    }
  }

  fn snapshot(procs: Vec<Proc>) -> Snapshot {
    let paths = procs
      .iter()
      .map(|p| {
        let dir = if p.raw.name.starts_with("sys") {
          r"C:\Windows\System32"
        } else {
          r"C:\WindowsApps"
        };
        (p.raw.id, format!(r"{dir}\{}", p.raw.name))
      })
      .collect();
    Snapshot {
      procs,
      paths,
      ..Snapshot::default()
    }
  }

  fn build(s: &Snapshot) -> Vec<Group> {
    groups(
      s,
      &Known {
        descriptions: &HashMap::new(),
        gpu_by_pid: &HashMap::new(),
        services: &HashMap::new(),
        windows_dir: r"C:\Windows",
      },
    )
  }

  const CPU: Sort = Sort {
    column: Column::Cpu,
    descending: true,
  };

  #[test]
  fn an_app_gathers_its_own_and_its_helpers() {
    let mut s = snapshot(vec![
      proc(1, 0, "explorer.exe", 0.0),
      proc(10, 1, "app.exe", 1.0),
      proc(11, 10, "app.exe", 2.0),
      proc(12, 11, "msedgewebview2.exe", 4.0),
      proc(13, 12, "msedgewebview2.exe", 8.0),
      proc(20, 10, "other.exe", 16.0),
      proc(30, 1, "conhost.exe", 0.0),
    ]);
    s.windows.insert(11, WindowInfo::default());
    let g = build(&s);
    let app = g.iter().find(|g| g.id.pid == 10).expect("the app");
    assert_eq!(app.members.len(), 4);
    assert_eq!(app.members[0].id.pid, 10, "the leader comes first");
    assert!((app.usage.cpu - 15.0).abs() < 1e-3);
    assert_eq!(app.kind, Kind::App, "a child's window makes it an app");
    assert_eq!(app.name, "app");
    assert_eq!(
      g.len(),
      4,
      "explorer, the app, other, and explorer's conhost"
    );
  }

  #[test]
  fn a_parent_id_taken_by_a_younger_process_is_no_parent() {
    let g = build(&snapshot(vec![
      proc(10, 50, "app.exe", 0.0),
      proc(50, 10, "app.exe", 0.0),
    ]));
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].id.pid, 10);
  }

  #[test]
  fn kinds_come_from_windows_and_folders() {
    let g = build(&snapshot(vec![
      proc(1, 0, "system.exe", 0.0),
      proc(2, 0, "tool.exe", 0.0),
    ]));
    let kind = |pid| g.iter().find(|g| g.id.pid == pid).map(|g| g.kind);
    assert_eq!(kind(1), Some(Kind::Windows));
    assert_eq!(
      kind(2),
      Some(Kind::Background),
      r"C:\WindowsApps isn't C:\Windows"
    );
  }

  #[test]
  fn a_held_order_stays_while_values_change() {
    let mut g = build(&snapshot(vec![
      proc(1, 0, "a.exe", 9.0),
      proc(2, 0, "b.exe", 5.0),
    ]));
    arrange(&mut g, CPU, None);
    let order = Order::of(&g);
    let mut later = build(&snapshot(vec![
      proc(1, 0, "a.exe", 1.0),
      proc(2, 0, "b.exe", 5.0),
      proc(3, 0, "c.exe", 50.0),
    ]));
    let pids = |g: &[Group]| g.iter().map(|g| g.id.pid).collect::<Vec<_>>();
    arrange(&mut later, CPU, Some(&order));
    assert_eq!(pids(&later), [1, 2, 3]);
    arrange(&mut later, CPU, None);
    assert_eq!(pids(&later), [3, 2, 1]);
  }

  #[test]
  fn figures_that_read_the_same_stay_in_name_order() {
    let mut g = build(&snapshot(vec![
      proc(1, 0, "b.exe", 0.02),
      proc(2, 0, "a.exe", 0.01),
    ]));
    arrange(&mut g, CPU, None);
    assert_eq!(g[0].name, "a");
  }

  #[test]
  fn rows_fold_open_and_search() {
    let mut g = build(&snapshot(vec![
      proc(1, 0, "app.exe", 1.0),
      proc(2, 1, "app.exe", 0.0),
      proc(3, 0, "tool.exe", 0.0),
    ]));
    arrange(&mut g, CPU, None);
    let none = HashSet::new();
    let shut = rows(&g, &none, &HashSet::new(), Sought::Words(""));
    assert_eq!(
      shut,
      [Row::Section(Kind::Background), Row::Group(0), Row::Group(1)]
    );
    let open = HashSet::from([g[0].id]);
    assert_eq!(rows(&g, &open, &HashSet::new(), Sought::Words("")).len(), 5);
    let folded = HashSet::from([Kind::Background]);
    assert_eq!(rows(&g, &open, &folded, Sought::Words("")).len(), 1);
    assert_eq!(rows(&g, &none, &folded, Sought::Words("TOOL")).len(), 2);
    assert_eq!(rows(&g, &none, &folded, Sought::Words("nothing")), []);
  }

  #[test]
  fn a_hidden_line_is_not_chosen() {
    let mut g = build(&snapshot(vec![
      proc(1, 0, "app.exe", 1.0),
      proc(2, 1, "app.exe", 0.0),
      proc(3, 0, "tool.exe", 0.0),
    ]));
    arrange(&mut g, CPU, None);
    let (none, all) = (HashSet::new(), HashSet::new());
    let (app, child) = (g[0].id, g[0].members[1].id);
    let shut = rows(&g, &none, &all, Sought::Words(""));
    assert!(still_shown(&shut, &g, Some((app, true))));
    assert!(!still_shown(&shut, &g, Some((child, false))), "folded away");
    let open = rows(&g, &HashSet::from([app]), &all, Sought::Words(""));
    assert!(still_shown(&open, &g, Some((child, false))));
    // Those that have a file open, with the one of a group that does.
    let by = HashSet::from([g[0].members[0].id]);
    let held = rows(&g, &none, &all, Sought::These(Some(&by)));
    assert!(held.contains(&Row::Group(0)) && held.len() <= 3, "{held:?}");
    assert_eq!(rows(&g, &none, &all, Sought::These(None)), []);
    let searched = rows(&g, &none, &all, Sought::Words("tool"));
    assert!(!still_shown(&searched, &g, Some((app, true))));
    assert!(still_shown(&searched, &g, None));
  }

  #[test]
  fn the_sentence_names_the_culprit() {
    let mut g = build(&snapshot(vec![proc(1, 0, "hog.exe", 60.0)]));
    arrange(&mut g, CPU, None);
    assert_eq!(busiest(&g, 70.0, 10.0), "hog is using the most CPU, 60%.");
    assert_eq!(busiest(&g, 5.0, 10.0), "Nothing is under pressure.");
  }

  #[test]
  fn folding_uncovers_members_and_moves_what_is_below() {
    let rows = [
      Row::Section(Kind::ALL[0]),
      Row::Group(0),
      Row::Member(0, 0),
      Row::Member(0, 1),
      Row::Group(1),
      Row::Section(Kind::ALL[1]),
      Row::Group(2),
    ];
    let ys = |p: &[Place]| p.iter().map(|p| p.y as i32).collect::<Vec<_>>();
    let (at, all) = places(&rows, 10.0, |_| 1.0);
    assert_eq!((ys(&at), all as i32), (vec![0, 10, 20, 30, 40, 50, 60], 70));
    let half = |r| if r == Row::Group(0) { 0.5 } else { 1.0 };
    let (at, all) = places(&rows, 10.0, half);
    assert_eq!((ys(&at), all as i32), (vec![0, 10, 20, 30, 30, 40, 50], 60));
    assert_eq!((at[3].end as i32, at[4].end.is_finite()), (30, false));
    let (at, all) = places(&rows, 10.0, |r| if r == rows[0] { 0.0 } else { half(r) });
    assert_eq!((at[5].y as i32, all as i32), (10, 30));
    assert!(at[1..5].iter().all(|p| p.end as i32 == 10));
  }
}
