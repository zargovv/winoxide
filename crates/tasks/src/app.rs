//! The window's state: what the workers sent, what is selected, and what
//! the user asked for. Nothing here waits for the system.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gpui::{
  AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable as _,
  InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
  RenderImage, ScrollHandle, SharedString, Styled as _, Subscription, Window, div, point, px,
};
use lithe::{Anchors, Host, Motion, Pointer, Scrollbars, TextField, TextFieldEvent, layer};
use tasks_core::action::{Action, Failure};
use tasks_core::history::History;
use tasks_core::startup::StartupItem;
use tasks_core::tree::{self, Column, Group, Kind, Order, Row, Sort};
use tasks_core::{Counters, Icon, Machine, ProcId, Service, Snapshot, Update, sys};

use crate::processes::ROW;
use crate::theme::{FONT, Theme};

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

/// What the Performance page can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resource {
  Cpu,
  Memory,
  Disk(String),
  Net(String),
  Gpu(String),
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
}

/// How long a second press has to confirm.
const CONFIRM: Duration = Duration::from_secs(4);

pub struct Tasks {
  pub m: Motion,
  pub ptr: Pointer,
  pub anchors: Anchors,
  pub bars: Scrollbars,
  pub theme: Theme,
  pub focus: FocusHandle,
  pub search: Entity<TextField>,
  pub page: Page,
  pub query: String,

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
  pub menu: Option<Chosen>,
  pub menu_at: Point<Pixels>,

  pub resource: Resource,
  pub each_core: bool,
  /// Services being started or stopped.
  pub working: HashSet<String>,

  pub list: ScrollHandle,
  pub lists: [ScrollHandle; 2],
  pub cards: ScrollHandle,
  /// When the program began, until the first full frame was reported.
  began: Option<Instant>,
  /// Until when lines glide to their places: after the user moved them, not
  /// when a new sample did.
  glide: Instant,
  trace: bool,
  _subs: Vec<Subscription>,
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
    began: Instant,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let theme = Theme::of(window.appearance());
    let search = cx.new(|cx| TextField::new(theme.search(), window, cx).placeholder("Search"));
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
        cx.notify();
      }),
    ];
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    cx.spawn(async move |this, cx| {
      while let Ok(first) = updates.recv().await {
        // What has piled up is taken in one go, and drawn once.
        let applied = this.update(cx, |this, cx| {
          this.take(first);
          while let Ok(more) = updates.try_recv() {
            this.take(more);
          }
          cx.notify();
        });
        if applied.is_err() {
          return;
        }
      }
    })
    .detach();
    Self {
      m,
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      bars: Scrollbars::default(),
      theme,
      focus,
      search,
      page: Page::Processes,
      query: String::new(),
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
      menu: None,
      menu_at: Point::default(),
      resource: Resource::Cpu,
      each_core: false,
      working: HashSet::new(),
      list: ScrollHandle::new(),
      lists: [ScrollHandle::new(), ScrollHandle::new()],
      cards: ScrollHandle::new(),
      began: Some(began),
      glide: began,
      trace: std::env::var("TASKS_TRACE").is_ok_and(|v| !v.is_empty()),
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
        self.past.cpu.push(s.cpu);
        self.past.memory.push(s.memory.percent());
        self.past.cores.resize_with(s.cores.len(), History::default);
        for (past, now) in self.past.cores.iter_mut().zip(&s.cores) {
          past.push(*now);
        }
        self.snapshot = Some(s);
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
    self.over_list || self.menu.is_some()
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

  /// Lines glide for as long as a spring takes to settle.
  fn let_glide(&mut self) {
    self.glide = Instant::now() + Duration::from_secs(1);
  }

  pub fn glides(&self) -> bool {
    Instant::now() < self.glide
  }

  fn refold(&mut self) {
    self.rows = tree::rows(&self.groups, &self.open, &self.closed, &self.query);
    // Only what can be seen can be chosen, or End task would end something
    // a search or a folded line hides. What has ended goes the same way.
    let chosen = tree::still_shown(
      &self.rows,
      &self.groups,
      self.chosen.map(|c| (c.id, c.whole)),
    );
    if !chosen {
      self.chosen = None;
      self.menu = None;
      self.armed = None;
    }
  }

  pub fn searched(&mut self, cx: &mut Context<Self>) {
    self.query = self.search.read(cx).text().to_string();
    if self.page == Page::Performance && !self.query.is_empty() {
      self.page = Page::Processes;
    }
    self.refold();
    self.bars.scroll_to("processes", 0.0);
    cx.notify();
  }

  pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
    self.page = page;
    self.menu = None;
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
    self.let_glide();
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
        if !self.closed.remove(&kind) {
          self.closed.insert(kind);
        }
      }
      Row::Group(g) => {
        if let Some(g) = self.groups.get(g)
          && g.members.len() > 1
          && !self.open.remove(&g.id)
        {
          self.open.insert(g.id);
        }
      }
      Row::Member(..) => {}
    }
    self.let_glide();
    self.refold();
    cx.notify();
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

  pub fn is_armed(&self, c: Chosen) -> bool {
    self.armed.is_some_and(|(a, _)| a == c)
  }

  /// Ends what is chosen; Windows' own processes are asked about once more.
  pub fn end(&mut self, c: Chosen, cx: &mut Context<Self>) {
    let Some(g) = self.group_of(c) else { return };
    let ids = if c.whole { g.ids() } else { vec![c.id] };
    let windows = g.kind == Kind::Windows;
    if windows && !self.is_armed(c) {
      self.armed = Some((c, Instant::now() + CONFIRM));
      cx.notify();
      return;
    }
    self.armed = None;
    self.act(Action::End(ids), false, cx);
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

  pub fn reveal(&mut self, c: Chosen, cx: &mut Context<Self>) {
    let Some(path) = self.path_of(c) else { return };
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
      let _ = tx.send_blocking(sys::reveal(&path));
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

  pub fn copy(&mut self, c: Chosen, cx: &mut Context<Self>) {
    let Some((name, _)) = self.describe(c) else {
      return;
    };
    let path = self.path_of(c).unwrap_or_default();
    let text = format!("{name}\nPID {}\n{path}", c.id.pid);
    cx.write_to_clipboard(ClipboardItem::new_string(text.trim_end().to_string()));
    self.notice = Some(Notice {
      text: "Name, PID and path copied".into(),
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
    self.chosen = Some(*chosen);
    let (top, view) = (*row as f32 * ROW, f32::from(self.list.bounds().size.height));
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
    if k.modifiers.control {
      match k.key.as_str() {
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
    if k.key == "escape" {
      if self.menu.take().is_none() && self.armed.take().is_none() {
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
        if key == "right" {
          self.open.insert(id);
        } else {
          self.open.remove(&id);
          self.chosen = Some(Chosen { id, whole: true });
        }
        self.let_glide();
        self.refold();
        cx.notify();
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
          self.open.insert(c.id);
          self.refold();
          cx.notify();
        }
      }
      "menu" => {
        self.menu = self.chosen;
        self.menu_at = point(px(420.), px(260.));
        cx.notify();
      }
      "shut" => {
        self.menu = None;
        cx.notify();
      }
      "cores" => {
        self.each_core = !self.each_core;
        cx.notify();
      }
      "memory" => {
        self.resource = Resource::Memory;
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
        cx.notify();
      }
      _ => eprintln!("unknown step: {action}"),
    }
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

/// An icon as gpui draws it.
fn picture(icon: Icon) -> Option<Arc<RenderImage>> {
  // gpui takes BGRA in an RGBA buffer.
  let buffer = image::RgbaImage::from_raw(icon.side, icon.side, icon.bgra)?;
  Some(Arc::new(RenderImage::new(smallvec::smallvec![
    image::Frame::new(buffer)
  ])))
}

impl Render for Tasks {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let drawing = Instant::now();
    self.m.begin_frame();
    let t = self.theme;
    let pages = self.pages(cx);
    let sidebar = self.sidebar(cx);
    let title_bar = self.title_bar(window, cx);
    let footer = self.footer(cx);
    let menu = self.context_menu(window, cx);
    let root = div()
      .id("root")
      .relative()
      .size_full()
      .flex()
      .flex_col()
      .bg(t.base)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(cx.listener(Self::key))
      .child(lithe::any_press(cx, |this, e, cx| {
        if this.menu.is_some() && !this.anchors.contains("menu", e.position) {
          this.menu = None;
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
            .bg(t.page)
            .child(div().relative().flex_1().min_h_0().children(pages))
            .child(footer),
        ),
      )
      .children(menu);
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
