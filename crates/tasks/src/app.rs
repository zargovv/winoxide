//! The window's state: what the workers sent, what is selected, and what
//! the user asked for. Nothing here waits for the system.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gpui::{
  AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _,
  InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
  RenderImage, ScrollHandle, SharedString, Styled as _, Subscription, Task, Window, div, point, px,
};
use lithe::{Host, Key, Motion, Pointer, Scrollbars, TextField, TextFieldEvent, layer};
use look::{FONT, Menus, Pressed, Theme, Wave, picture};
use plugin::Home;
use tasks_core::action::{Action, Failure};
use tasks_core::history::History;
use tasks_core::startup::StartupItem;
use tasks_core::tree::{self, Column, Group, Kind, Order, Row, Sort};
use tasks_core::{Counters, Machine, ProcId, Service, Snapshot, Update, sys};

use crate::held::Held;
use crate::menu::Do;
use crate::processes::ROW;
use crate::run::Running;
use crate::split::Flow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
  Processes,
  Performance,
  Startup,
  Services,
}

impl Page {
  pub const ALL: [Page; 4] = [
    Page::Processes,
    Page::Performance,
    Page::Startup,
    Page::Services,
  ];

  pub fn title(self) -> &'static str {
    match self {
      Page::Processes => "Processes",
      Page::Performance => "Performance",
      Page::Startup => "Startup apps",
      Page::Services => "Services",
    }
  }

  pub fn icon(self) -> &'static str {
    match self {
      Page::Processes => "processes",
      Page::Performance => "performance",
      Page::Startup => "startup",
      Page::Services => "services",
    }
  }
}

/// A line of the process list that can be chosen: a whole app, or one
/// process inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chosen {
  pub id: ProcId,
  pub whole: bool,
}

/// Something in the process list that folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
  Section(Kind),
  Group(ProcId),
}

impl Fold {
  pub fn key(self) -> Key {
    match self {
      Fold::Section(k) => Key::new("fold:").join(k.title()),
      Fold::Group(id) => Key::from(("fold", id.pid as usize)),
    }
  }
}

/// What the Performance page can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Resource {
  Cpu,
  Memory,
  Disk(String),
  Net(String),
  Gpu(String),
}

impl Resource {
  pub fn id(&self) -> u64 {
    let mut h = DefaultHasher::new();
    self.hash(&mut h);
    h.finish()
  }
}

/// What ending something comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
  Task,
  /// Windows may need it.
  Windows,
  /// The desktop: it is started again.
  Shell(ProcId),
  /// Winoxide itself, with this window.
  Us,
}

pub struct Notice {
  pub text: SharedString,
  /// Something to do again with admin rights.
  pub retry: Option<Action>,
  pub bad: bool,
  until: Instant,
}

/// The last minute of everything.
#[derive(Default)]
pub struct Past {
  pub cpu: History,
  pub cores: Vec<History>,
  pub memory: History,
  pub disks: BTreeMap<String, History>,
  pub nets: BTreeMap<String, History>,
  pub gpus: BTreeMap<String, History>,
  /// When the latest samples came: of processor and memory, and of the rest.
  pub sampled: [Option<Instant>; 2],
}

/// Between samples.
const SECOND: f32 = 1.0;

impl Past {
  /// How far the graphs still are from showing the latest samples at the
  /// edge, in samples: they run on evenly instead of jumping once a second.
  pub fn behind(&self, counters: bool) -> f32 {
    self.sampled[usize::from(counters)].map_or(0.0, |at| {
      (1.0 - at.elapsed().as_secs_f32() / SECOND).clamp(0.0, 1.0)
    })
  }
}

/// What a fold's spring goes to: far enough that its precision is below a
/// pixel for hundreds of lines.
const UNFOLDED: f32 = 4000.0;
/// No overshoot: there is nothing beyond open to show.
const FOLD: lithe::SpringCfg = lithe::SpringCfg::new(0.4, 1.0);

/// How long a second press has to confirm.
const CONFIRM: Duration = Duration::from_secs(4);

pub struct Tasks {
  pub home: Arc<dyn Home>,
  pub m: Motion,
  pub ptr: Pointer,
  pub bars: Scrollbars,
  pub theme: Theme,
  pub focus: FocusHandle,
  pub search: Entity<TextField>,
  pub page: Page,
  pub query: String,
  /// The file the search is about, if it is a path, and who has it open.
  pub held: Option<Held>,
  pub run: Running,

  pub machine: Machine,
  pub snapshot: Option<Box<Snapshot>>,
  pub counters: Box<Counters>,
  pub past: Past,
  descriptions: HashMap<String, String>,
  pub icons: HashMap<String, Arc<RenderImage>>,
  pub services: Vec<Service>,
  /// Titles of running services by the process that hosts them.
  hosted: HashMap<u32, Vec<String>>,
  pub startup: Vec<StartupItem>,

  pub groups: Vec<Group>,
  pub rows: Vec<Row>,
  order: Order,
  pub sort: Sort,
  pub open: HashSet<ProcId>,
  pub closed: HashSet<Kind>,
  pub chosen: Option<Chosen>,
  pub over_list: bool,
  /// Ending this was asked for once and waits for the second press.
  armed: Option<(Chosen, Instant)>,
  pub notice: Option<Notice>,
  pub menus: Menus<Do>,
  /// The line the menu is about, where none is chosen.
  pub asked: String,
  /// What is folding open or shut now; its lines stay until it has.
  pub folding: HashSet<Fold>,
  pub wave: Wave,
  /// The page being drawn, which may be one on its way out.
  drawing: Page,
  /// Until when the mark of the chosen line slides to it.
  slide: Instant,

  pub resource: Resource,
  pub each_core: bool,
  pub flow: Flow,
  /// The place in the list of the resource last drawn.
  pub was: usize,
  /// How tall the figures of the chosen resource are.
  pub facts_tall: Rc<Cell<f32>>,
  /// A frame of the running graphs is on its way.
  pub running: Option<Task<()>>,
  /// Services being started or stopped.
  pub working: HashSet<String>,

  pub list: ScrollHandle,
  pub lists: [ScrollHandle; 2],
  pub cards: ScrollHandle,
  /// When it was asked for, until the first full frame was reported.
  began: Option<Instant>,
  /// Where lines were last drawn.
  pub drawn: HashMap<Key, f32>,
  /// Where they were before the user sorted: they glide from there. When a
  /// new sample moves them, they don't.
  pub before: Option<HashMap<Key, f32>>,
  trace: bool,
  _urgent: Urgent,
  _reader: Task<()>,
  _subs: Vec<Subscription>,
}

/// The program goes first while the Task Manager is open.
struct Urgent;

impl Urgent {
  fn new() -> Self {
    sys::urgent(true);
    Self
  }
}

impl Drop for Urgent {
  fn drop(&mut self) {
    sys::urgent(false);
  }
}

impl Host for Tasks {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Tasks {
  pub fn new(
    updates: Receiver<Update>,
    home: Arc<dyn Home>,
    began: Instant,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let theme = Theme::of(window.appearance());
    let search = cx.new(|cx| {
      TextField::new(theme.search(), window, cx)
        .placeholder("Search, or drop a file to see what has it open")
    });
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("TASKS_REDUCED_MOTION"));
    let subs = vec![
      cx.subscribe(&search, |this, _, e: &TextFieldEvent, cx| {
        if matches!(e, TextFieldEvent::Changed) {
          this.searched(cx);
        }
      }),
      cx.observe_window_appearance(window, |this, window, cx| {
        this.theme = Theme::of(window.appearance());
        let style = this.theme.search();
        this.search.update(cx, |s, cx| s.set_style(style, cx));
        this.run.restyle(&this.theme, cx);
        cx.notify();
      }),
    ];
    let run = Running::new(&theme, window, cx);
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    // Kept by the window: detached, it and the workers would outlive it.
    let reader = cx.spawn(async move |this, cx| {
      while let Ok(first) = updates.recv().await {
        // What has piled up is taken in one go, and drawn once.
        let applied = this.update(cx, |this, cx| {
          this.take(first);
          while let Ok(more) = updates.try_recv() {
            this.take(more);
          }
          this.look_again(cx);
          cx.notify();
        });
        if applied.is_err() {
          return;
        }
      }
    });
    Self {
      home,
      m,
      ptr: Pointer::default(),
      bars: Scrollbars::default(),
      theme,
      focus,
      search,
      page: Page::Processes,
      query: String::new(),
      held: None,
      run,
      machine: Machine::default(),
      snapshot: None,
      counters: Box::default(),
      past: Past::default(),
      descriptions: HashMap::new(),
      icons: HashMap::new(),
      services: Vec::new(),
      hosted: HashMap::new(),
      startup: Vec::new(),
      groups: Vec::new(),
      rows: Vec::new(),
      order: Order::default(),
      sort: Sort {
        column: Column::Cpu,
        descending: true,
      },
      open: HashSet::new(),
      closed: HashSet::new(),
      chosen: None,
      over_list: false,
      armed: None,
      notice: None,
      menus: Menus::default(),
      asked: String::new(),
      folding: HashSet::new(),
      wave: Wave::default(),
      drawing: Page::Processes,
      slide: began,
      resource: Resource::Cpu,
      each_core: false,
      flow: Flow::default(),
      was: 0,
      facts_tall: Rc::default(),
      running: None,
      working: HashSet::new(),
      list: ScrollHandle::new(),
      lists: [ScrollHandle::new(), ScrollHandle::new()],
      cards: ScrollHandle::new(),
      began: Some(began),
      drawn: HashMap::new(),
      before: None,
      trace: std::env::var("TASKS_TRACE").is_ok_and(|v| !v.is_empty()),
      _urgent: Urgent::new(),
      _reader: reader,
      _subs: subs,
    }
  }

  fn take(&mut self, update: Update) {
    match update {
      Update::Machine(m) => self.machine = m,
      Update::Meta(path, meta) => {
        if let Some(d) = meta.description {
          self.descriptions.insert(path.clone(), d);
        }
        if let Some(icon) = meta.icon.and_then(picture) {
          self.icons.insert(path, icon);
        }
      }
      Update::Services(list) => {
        self.hosted.clear();
        for s in list.iter().filter(|s| s.pid != 0) {
          self.hosted.entry(s.pid).or_default().push(s.title.clone());
        }
        self.services = list;
      }
      Update::Startup(list) => self.startup = list,
      Update::Counters(c) => self.take_counters(c),
      Update::Snapshot(s) => {
        self.past.sampled[0] = Some(Instant::now());
        self.past.cpu.push(s.cpu);
        self.past.memory.push(s.memory.percent());
        self.past.cores.resize_with(s.cores.len(), History::default);
        for (past, now) in self.past.cores.iter_mut().zip(&s.cores) {
          past.push(*now);
        }
        if self.snapshot.replace(s).is_none() {
          self.wave.begin();
        }
        self.regroup();
      }
    }
    let now = Instant::now();
    if self.notice.as_ref().is_some_and(|n| n.until < now) {
      self.notice = None;
    }
    if self.armed.is_some_and(|(_, until)| until < now) {
      self.armed = None;
    }
  }

  fn take_counters(&mut self, c: Box<Counters>) {
    self.past.sampled[1] = Some(Instant::now());
    for d in &c.disks {
      self
        .past
        .disks
        .entry(d.name.clone())
        .or_default()
        .push(d.active);
    }
    for n in &c.nets {
      let sum = n.received + n.sent;
      // Machines list a dozen virtual adapters that never carry anything.
      if sum > 0.0 || self.past.nets.contains_key(&n.name) {
        self.past.nets.entry(n.name.clone()).or_default().push(sum);
      }
    }
    for g in &c.gpus {
      self
        .past
        .gpus
        .entry(g.name.clone())
        .or_default()
        .push(g.busy);
    }
    self.counters = c;
  }

  pub fn holds_order(&self) -> bool {
    self.over_list || self.menus.is_open()
  }

  /// Groups and orders the latest snapshot again.
  pub fn regroup(&mut self) {
    let Some(snapshot) = &self.snapshot else {
      return;
    };
    self.groups = tree::groups(
      snapshot,
      &tree::Known {
        descriptions: &self.descriptions,
        gpu_by_pid: &self.counters.gpu_by_pid,
        services: &self.hosted,
        windows_dir: &self.machine.windows_dir,
      },
    );
    self.rearrange(self.holds_order());
  }

  fn rearrange(&mut self, keep: bool) {
    let held = keep.then(|| self.order.clone());
    tree::arrange(&mut self.groups, self.sort, held.as_ref());
    self.order = Order::of(&self.groups);
    self.refold();
  }

  pub fn refold(&mut self) {
    self.rows = tree::rows(&self.groups, &self.open, &self.closed, self.sought());
    // Only what can be seen can be chosen, or End task would end something
    // a search or a folded line hides. What has ended goes the same way.
    let chosen = tree::still_shown(
      &self.rows,
      &self.groups,
      self.chosen.map(|c| (c.id, c.whole)),
    );
    if !chosen {
      self.chosen = None;
      self.menus.shut();
      self.armed = None;
    }
  }

  pub fn searched(&mut self, cx: &mut Context<Self>) {
    self.query = self.search.read(cx).text().to_string();
    self.follow_file(cx);
    if self.page == Page::Performance && !self.query.is_empty() {
      self.page = Page::Processes;
    }
    self.refold();
    self.bars.scroll_to("processes", 0.0);
    cx.notify();
  }

  pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
    if self.page != page {
      self.wave.begin_after(0.09);
    }
    self.page = page;
    self.menus.shut();
    cx.notify();
  }

  pub fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
    self.sort = if self.sort.column == column {
      Sort {
        column,
        descending: !self.sort.descending,
      }
    } else {
      Sort {
        column,
        descending: column != Column::Name,
      }
    };
    self.before = Some(std::mem::take(&mut self.drawn));
    self.rearrange(false);
    cx.notify();
  }

  pub fn hover_list(&mut self, over: bool, cx: &mut Context<Self>) {
    self.over_list = over;
    if !self.holds_order() {
      self.rearrange(false);
    }
    cx.notify();
  }

  pub fn fold(&mut self, row: Row, cx: &mut Context<Self>) {
    match row {
      Row::Section(kind) => {
        let open = self.closed.contains(&kind);
        self.set_fold(Fold::Section(kind), open, cx);
      }
      Row::Group(g) => {
        if let Some(g) = self.groups.get(g)
          && g.members.len() > 1
        {
          let open = !self.open.contains(&g.id);
          self.set_fold(Fold::Group(g.id), open, cx);
        }
      }
      Row::Member(..) => {}
    }
  }

  /// Folds something open or shut, from wherever it is.
  pub fn set_fold(&mut self, fold: Fold, open: bool, cx: &mut Context<Self>) {
    if self.held.is_some() && matches!(fold, Fold::Group(_)) {
      return;
    }
    let changed = match (fold, open) {
      (Fold::Section(k), true) => self.closed.remove(&k),
      (Fold::Section(k), false) => self.closed.insert(k),
      (Fold::Group(id), true) => self.open.insert(id),
      (Fold::Group(id), false) => self.open.remove(&id),
    };
    if changed && self.folding.insert(fold) {
      self.m.set(fold.key(), if open { 0.0 } else { UNFOLDED });
    }
    self.refold();
    cx.notify();
  }

  /// The page being drawn is the one that stays.
  pub fn arriving(&self) -> bool {
    self.drawing == self.page
  }

  fn is_unfolded(&self, fold: Fold) -> bool {
    match fold {
      Fold::Section(k) => !self.closed.contains(&k),
      Fold::Group(id) => self.open.contains(&id),
    }
  }

  /// How much of what is folding shows now. What has folded is let go.
  pub fn unfolding(&mut self) -> HashMap<Fold, f32> {
    let now: Vec<Fold> = self.folding.iter().copied().collect();
    let mut out = HashMap::new();
    for fold in now {
      let target = if self.is_unfolded(fold) {
        UNFOLDED
      } else {
        0.0
      };
      let at = self.m.px(fold.key(), target, FOLD);
      if self.m.is_settled(fold.key()) {
        self.folding.remove(&fold);
        self.m.forget(fold.key());
      } else {
        out.insert(fold, (at / UNFOLDED).clamp(0.0, 1.0));
      }
    }
    out
  }

  /// The lines to draw: what folds shut is still there while it does.
  pub fn drawn_rows(&self, unfolding: &HashMap<Fold, f32>) -> Vec<Row> {
    if unfolding.is_empty() {
      return self.rows.clone();
    }
    let (mut open, mut closed) = (self.open.clone(), self.closed.clone());
    for fold in unfolding.keys() {
      match fold {
        Fold::Section(k) => {
          closed.remove(k);
        }
        Fold::Group(id) => {
          open.insert(*id);
        }
      }
    }
    tree::rows(&self.groups, &open, &closed, self.sought())
  }

  /// Chooses a line; the mark slides there.
  pub fn choose(&mut self, chosen: Option<Chosen>) {
    if self.chosen != chosen {
      self.chosen = chosen;
      self.slide = Instant::now() + Duration::from_secs(1);
    }
  }

  pub fn slides(&self) -> bool {
    Instant::now() < self.slide
  }

  pub fn group_of(&self, c: Chosen) -> Option<&Group> {
    self
      .groups
      .iter()
      .find(|g| g.members.iter().any(|m| m.id == c.id))
  }

  pub fn chosen_at(&self, row: Row) -> Option<Chosen> {
    match row {
      Row::Section(_) => None,
      Row::Group(g) => self.groups.get(g).map(|g| Chosen {
        id: g.id,
        whole: true,
      }),
      Row::Member(g, m) => Some(Chosen {
        id: self.groups.get(g)?.members.get(m)?.id,
        whole: false,
      }),
    }
  }

  /// Its name, and whether it is one of Windows' own.
  pub fn describe(&self, c: Chosen) -> Option<(String, bool)> {
    let g = self.group_of(c)?;
    let name = if c.whole {
      g.name.clone()
    } else {
      g.members.iter().find(|m| m.id == c.id)?.name.clone()
    };
    Some((name, g.kind == Kind::Windows))
  }

  pub fn path_of(&self, c: Chosen) -> Option<String> {
    let g = self.group_of(c)?;
    g.members.iter().find(|m| m.id == c.id)?.path.clone()
  }

  /// What End task means for what is chosen.
  pub fn ending(&self, c: Chosen) -> Ending {
    let Some(g) = self.group_of(c) else {
      return Ending::Task;
    };
    let is_in = |pid: u32| {
      let mut members = g.members.iter().filter(|m| c.whole || m.id == c.id);
      members.find(|m| m.id.pid == pid).map(|m| m.id)
    };
    let shell = self.snapshot.as_ref().and_then(|s| s.shell);
    if is_in(std::process::id()).is_some() {
      Ending::Us
    } else if let Some(id) = shell.and_then(is_in) {
      Ending::Shell(id)
    } else if g.kind == Kind::Windows {
      Ending::Windows
    } else {
      Ending::Task
    }
  }

  pub fn is_armed(&self, c: Chosen) -> bool {
    self.armed.is_some_and(|(a, _)| a == c)
  }

  /// Ends what is chosen; Windows' own processes are asked about once more,
  /// and so are we.
  pub fn end(&mut self, c: Chosen, cx: &mut Context<Self>) {
    let Some(g) = self.group_of(c) else { return };
    let ids = if c.whole { g.ids() } else { vec![c.id] };
    let ending = self.ending(c);
    if matches!(ending, Ending::Windows | Ending::Us) && !self.is_armed(c) {
      self.armed = Some((c, Instant::now() + CONFIRM));
      cx.notify();
      return;
    }
    self.armed = None;
    match ending {
      // Only it knows how to put everything back.
      Ending::Us => self.home.quit(),
      Ending::Shell(id) => self.act(Action::RestartShell(id), false, cx),
      Ending::Task | Ending::Windows => self.act(Action::End(ids), false, cx),
    }
  }

  /// Hands an action to a worker thread and reports how it went.
  pub fn act(&mut self, action: Action, as_admin: bool, cx: &mut Context<Self>) {
    if let Action::Service { name, .. } = &action {
      self.working.insert(name.clone());
    }
    if let Action::Startup {
      scope,
      name,
      enable,
    } = &action
    {
      // Shown at once; the next reading corrects it if it didn't happen.
      for i in &mut self.startup {
        if i.scope == *scope && i.name == *name {
          i.enabled = *enable;
        }
      }
    }
    self.notice = None;
    let (tx, rx) = async_channel::bounded(1);
    let job = action.clone();
    // A thread of its own: a service may take half a minute to answer.
    std::thread::spawn(move || {
      let result = if as_admin {
        sys::perform_elevated(&job)
      } else {
        sys::perform(&job)
      };
      let _ = tx.send_blocking(result);
    });
    cx.spawn(async move |this, cx| {
      let Ok(result) = rx.recv().await else { return };
      let _ = this.update(cx, |this, cx| {
        if let Action::Service { name, .. } = &action {
          this.working.remove(name);
        }
        if let Err(failure) = result {
          this.refused(failure, action);
        }
        cx.notify();
      });
    })
    .detach();
    cx.notify();
  }

  fn refused(&mut self, failure: Failure, action: Action) {
    let retry = failure.needs_admin.then_some(action);
    self.notice = Some(Notice {
      text: failure.message.into(),
      bad: true,
      until: Instant::now() + Duration::from_secs(if retry.is_some() { 20 } else { 8 }),
      retry,
    });
  }

  /// Asks Windows to show something, from a thread that may wait for it.
  pub fn ask_system(
    cx: &mut Context<Self>,
    ask: impl FnOnce() -> Result<(), Failure> + Send + 'static,
  ) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
      let _ = tx.send_blocking(ask());
    });
    cx.spawn(async move |this, cx| {
      if let Ok(Err(f)) = rx.recv().await {
        let _ = this.update(cx, |this, cx| {
          this.notice = Some(Notice {
            text: f.message.into(),
            retry: None,
            bad: true,
            until: Instant::now() + Duration::from_secs(8),
          });
          cx.notify();
        });
      }
    })
    .detach();
  }

  /// Says in the footer that something went well.
  pub fn say(&mut self, text: &'static str, cx: &mut Context<Self>) {
    self.notice = Some(Notice {
      text: text.into(),
      retry: None,
      bad: false,
      until: Instant::now() + Duration::from_secs(3),
    });
    cx.notify();
  }

  /// Moves the selection by a line and keeps it in sight.
  fn step(&mut self, by: isize, cx: &mut Context<Self>) {
    let lines: Vec<(usize, Chosen)> = self
      .rows
      .iter()
      .enumerate()
      .filter_map(|(i, r)| Some((i, self.chosen_at(*r)?)))
      .collect();
    let now = lines.iter().position(|(_, c)| Some(*c) == self.chosen);
    let next = match now {
      Some(i) => i
        .saturating_add_signed(by)
        .min(lines.len().saturating_sub(1)),
      None => 0,
    };
    let Some((row, chosen)) = lines.get(next) else {
      return;
    };
    let (row, chosen) = (*row, *chosen);
    self.choose(Some(chosen));
    let (top, view) = (row as f32 * ROW, f32::from(self.list.bounds().size.height));
    let at = -f32::from(self.list.offset().y);
    if top < at {
      self.bars.scroll_to("processes", top);
    } else if top + ROW > at + view {
      self.bars.scroll_to("processes", top + ROW - view);
    }
    cx.notify();
  }

  fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let typing = self.search.read(cx).focus_handle(cx).is_focused(window);
    let k = &e.keystroke;
    if self.run.open {
      // The rest is typed into it.
      if k.key == "escape" {
        self.ask_to_run(false, window, cx);
      }
      return;
    }
    if k.modifiers.control {
      match k.key.as_str() {
        "n" => self.ask_to_run(true, window, cx),
        "f" => {
          let field = self.search.read(cx).focus_handle(cx);
          window.focus(&field, cx);
          self.search.update(cx, TextField::select_everything);
        }
        n => {
          let page = n.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
          if let Some(page) = page.and_then(|n| Page::ALL.get(n)) {
            self.go(*page, cx);
          }
        }
      }
      return;
    }
    match self.menus.key(&k.key) {
      Pressed::Ignored => {}
      Pressed::Taken => return cx.notify(),
      Pressed::Chose(act) => return look::choose(self, act, window, cx),
    }
    if k.key == "escape" {
      if self.armed.take().is_none() {
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.searched(cx);
        window.focus(&self.focus, cx);
      }
      cx.notify();
      return;
    }
    if self.page != Page::Processes {
      return;
    }
    let chosen = self.chosen;
    match k.key.as_str() {
      // The menu key, or what stands for it.
      "menu" | "f10" if k.key == "menu" || k.modifiers.shift => {
        if let Some(c) = chosen {
          let at = self.line_at(c);
          self.ask(c, at, cx);
        }
      }
      "up" => self.step(-1, cx),
      "down" => self.step(1, cx),
      // In the search field these belong to its text.
      "delete" if !typing => {
        if let Some(c) = chosen {
          self.end(c, cx);
        }
      }
      key @ ("left" | "right") if !typing => {
        let Some(c) = chosen else { return };
        let Some(id) = self.group_of(c).map(|g| g.id) else {
          return;
        };
        if key == "left" {
          self.choose(Some(Chosen { id, whole: true }));
        }
        self.set_fold(Fold::Group(id), key == "right", cx);
      }
      _ => {}
    }
  }

  /// Scripted steps (`TASKS_DEMO`), to check the app without a mouse. None
  /// of them changes anything on the system.
  pub fn demo(&mut self, action: &str, cx: &mut Context<Self>) {
    let (name, arg) = action.split_once('=').unwrap_or((action, ""));
    match name {
      "page" => {
        if let Some(p) = arg.parse::<usize>().ok().and_then(|i| Page::ALL.get(i)) {
          self.go(*p, cx);
        }
      }
      "sort" => self.sort_by(
        match arg {
          "name" => Column::Name,
          "memory" => Column::Memory,
          "gpu" => Column::Gpu,
          "io" => Column::Io,
          _ => Column::Cpu,
        },
        cx,
      ),
      "down" => self.step(1, cx),
      "open" => {
        if let Some(c) = self.chosen {
          let open = !self.open.contains(&c.id);
          self.set_fold(Fold::Group(c.id), open, cx);
        }
      }
      "section" => self.fold(Row::Section(Kind::ALL[0]), cx),
      "menu" => {
        let (x, y) = arg.split_once(',').unwrap_or(("420", "260"));
        let at = |n: &str| px(n.parse().unwrap_or(300.0));
        if let Some(c) = self.chosen {
          self.ask(c, point(at(x), at(y)), cx);
        } else {
          self.ask_list(point(at(x), at(y)), cx);
        }
      }
      // Of the first line of the page.
      "linemenu" => match self.page {
        Page::Services => {
          if let Some(s) = self.services.first().cloned() {
            let key = format!("service:{}", s.name);
            self.ask_service(key, &s, point(px(520.), px(140.)), cx);
          }
        }
        Page::Startup => {
          if let Some(i) = self.startup.first().cloned() {
            let key = format!("startup:{}:{}", i.scope.code(), i.name);
            self.ask_startup(key, &i, point(px(520.), px(140.)), cx);
          }
        }
        _ => {}
      },
      "key" => {
        // Nothing that is chosen is done.
        self.menus.key(arg);
        cx.notify();
      }
      // Shows the program's file. Not for the rest: those may end something.
      "location" => {
        let rows = self.menus.contents().map(|m| m.rows.iter().chain(&m.strip));
        let act = rows.and_then(|mut r| r.find(|i| i.label == "Location")?.act.clone());
        if let Some(Do::Reveal(path)) = act {
          self.reveal(path, cx);
        }
      }
      // Only shown: a demo runs nothing.
      "run" => {
        self.run.open = arg != "shut";
        cx.notify();
      }
      "shut" => {
        self.menus.shut();
        cx.notify();
      }
      "cores" => {
        self.each_core = !self.each_core;
        cx.notify();
      }
      "resource" => {
        self.resource = self.resource_at(arg.parse().unwrap_or(0));
        cx.notify();
      }
      "scroll" => self.bars.fling("processes", arg.parse().unwrap_or(400.0)),
      "search" => {
        self.search.update(cx, |s, cx| s.set_text(arg, cx));
        self.searched(cx);
      }
      "light" => {
        self.theme = Theme::of(gpui::WindowAppearance::Light);
        let style = self.theme.search();
        self.search.update(cx, |s, cx| s.set_style(style, cx));
        self.run.restyle(&self.theme, cx);
        cx.notify();
      }
      _ => eprintln!("unknown step: {action}"),
    }
  }

  /// Where a line of the list is in the window.
  fn line_at(&self, c: Chosen) -> Point<Pixels> {
    let row = self
      .rows
      .iter()
      .position(|r| self.chosen_at(*r) == Some(c))
      .unwrap_or(0);
    let list = self.list.bounds().origin;
    let y = (row as f32 + 0.5) * ROW;
    point(list.x + px(60.), list.y + px(y) + self.list.offset().y)
  }

  fn pages(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
    let reduced = self.m.reduced();
    let layers = self.m.swap("page", self.page as u64);
    layers
      .into_iter()
      .map(|l| {
        let st = lithe::swap_style(l, reduced);
        let page = Page::ALL
          .get(l.id as usize)
          .copied()
          .unwrap_or(Page::Processes);
        self.drawing = page;
        let content = match page {
          Page::Processes => self.processes(cx),
          Page::Performance => self.performance(cx),
          Page::Startup => self.startup_page(cx),
          Page::Services => self.services_page(cx),
        };
        layer(div().absolute().inset_0().child(content))
          .blur(st.blur)
          .offset(0.0, st.dy)
          .opacity(st.opacity)
          .into_any_element()
      })
      .collect()
  }
}

impl Render for Tasks {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let drawing = Instant::now();
    self.m.begin_frame();
    if std::mem::take(&mut self.run.is_over) {
      window.focus(&self.focus, cx);
    }
    let t = self.theme;
    let (base, page) = t.over_mica();
    let pages = self.pages(cx);
    let sidebar = self.sidebar(cx);
    let title_bar = self.title_bar(window, cx);
    let footer = self.footer(cx);
    let menus = look::menus(self, &t, window, cx);
    let root = div()
      .id("root")
      .relative()
      .size_full()
      .flex()
      .flex_col()
      .bg(base)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(cx.listener(Self::key))
      .on_drop(cx.listener(|this, files: &gpui::ExternalPaths, _, cx| this.dropped(files, cx)))
      .child(lithe::any_press(cx, |this, e, cx| {
        if this.run.open && !this.run.holds(e.position) {
          this.run.open = false;
          this.run.is_over = true;
          cx.notify();
        }
        if !this.menus.contains(e.position) && this.menus.shut() {
          cx.notify();
        }
      }))
      .child(lithe::press_guard(cx))
      .child(div().size_0().track_focus(&self.focus))
      .child(title_bar)
      .child(
        div().flex_1().min_h_0().flex().child(sidebar).child(
          div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded_tl(px(10.))
            .overflow_hidden()
            .bg(page)
            .child(div().relative().flex_1().min_h_0().children(pages))
            .child(footer),
        ),
      )
      .children(menus);
    self.m.end_frame(window);
    if self.trace {
      eprintln!("frame {:.2} ms", drawing.elapsed().as_secs_f32() * 1e3);
    }
    if self.snapshot.is_some()
      && let Some(began) = self.began.take()
    {
      eprintln!("first full frame after {} ms", began.elapsed().as_millis());
    }
    root
  }
}

/// Whether any of `texts` contains the search.
pub fn found(query: &str, texts: &[&str]) -> bool {
  let q = query.trim().to_lowercase();
  q.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&q))
}

/// A listener that runs `act` on the view.
pub fn on_press(
  cx: &Context<Tasks>,
  act: impl Fn(&mut Tasks, &mut Context<Tasks>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
  cx.listener(move |this, _, _, cx| act(this, cx))
}
