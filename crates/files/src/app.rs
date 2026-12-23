//! The window's state: where we are, what is there, what is selected, and
//! what is being done. Nothing here waits for a disk or another program.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use files_core::folder::{self, News};
use files_core::groups::{self, Group, Span};
use files_core::helper::{Helpers, Running};
use files_core::job::{Job, Word};
use files_core::order::{self, Column, Sort};
use files_core::past::Way;
use files_core::path::{bad_name, same};
use files_core::pins::{self, Edit};
use files_core::selection::{Reach, Selection};
use files_core::session::{self, Session};
use files_core::state;
use files_core::views::{self, Layout, View};
use files_core::{Drive, Entry, Place, sys};
use gpui::{
  App, AppContext as _, Context, DragMoveEvent, Entity, ExternalPaths, FocusHandle, Focusable as _,
  InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, NavigationDirection,
  ParentElement as _, Pixels, Point, Render, ScrollHandle, SharedString, Styled as _, Subscription,
  Task, Window, div, point, px,
};
use lithe::{Anchors, Host, Motion, Pointer, Scrollbars, TextField, TextFieldEvent};
use look::{AskHost as _, Asked, FONT, Menus, Pressed, Reply, Theme, Wave};
use plugin::{At, More};

use crate::address::{Address, Typed};
use crate::deep::Deep;
use crate::drag::{Aim, describe, title};
use crate::kept::{self, Turn};
use crate::menu::{Do, MenuOf, Offered};
use crate::pictures::{Fetched, Pictures};
use crate::places::Pins;
use crate::several::Several;
use crate::sweep::Sweep;
use crate::tabs::Tabs;
use crate::thumbs::Thumbs;

/// So many folders are remembered as they were left, in each window.
const REMEMBERED: usize = 256;

/// A folder as it was left.
#[derive(Clone, Debug)]
struct Left {
  lead: Option<OsString>,
  down: Pixels,
}

/// How far the folder has answered.
pub enum State {
  Reading(Instant),
  Ready,
  Failed(SharedString),
}

/// A job under way.
pub struct Under {
  pub id: u64,
  pub job: Job,
  /// The program that hasn't answered.
  pub waiting: Option<String>,
  /// How much it has done, and couldn't take back.
  pub did: (usize, usize),
  pub running: Running,
  /// Where it was asked for: the tab, and the folder it showed.
  from: (u64, PathBuf),
  /// It puts something on the clipboard, which is ours for as long.
  _turn: Option<Turn>,
}

pub struct Notice {
  pub text: SharedString,
  until: Instant,
}

/// Asked for where there was no window at hand; done with the next frame.
#[derive(Clone)]
enum Wish {
  Rename,
  Address,
  /// Pressed outside what was being typed in.
  Settle,
  /// The new names of all that is selected: give them, or not.
  Names(bool),
  Choose(Do),
  CloseTab,
}

pub struct Renaming {
  pub name: OsString,
  pub field: Entity<TextField>,
  _sub: Subscription,
}

/// How a folder is listed at first.
pub const SORT: Sort = Sort {
  column: Column::Name,
  descending: false,
};

/// How soon a folder that doesn't answer is mentioned.
pub const PATIENCE: Duration = Duration::from_millis(400);

/// What the latest press in the window turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
  Plain,
  /// On a row's name, which files are dragged by.
  Name,
  /// It drew a box, so that letting go isn't a click.
  Boxed,
}

pub struct Explorer {
  pub m: Motion,
  pub ptr: Pointer,
  pub anchors: Anchors,
  pub bars: Scrollbars,
  pub theme: Theme,
  pub focus: FocusHandle,
  pub search: Entity<TextField>,
  pub address: Option<Address>,
  pub was_typed: Option<Typed>,
  pub query: String,

  pub path: PathBuf,
  pub back: Vec<PathBuf>,
  pub forward: Vec<PathBuf>,
  /// Counts folders opened, so that late answers are told apart.
  pub visit: u64,
  pub state: State,
  /// What the folder holds, and after it what a search found further down.
  pub entries: Arc<Vec<Entry>>,
  pub deep: Deep,
  /// What is listed, from the top: indices into `entries`.
  pub shown: Vec<usize>,
  pub sort: Sort,
  pub hidden: bool,
  pub picked: Selection,
  /// The box being drawn over the rows.
  pub sweep: Option<Sweep>,
  pub press: Press,
  /// The paths of what is selected, ready for a drag.
  pub paths: Arc<Vec<PathBuf>>,
  /// To be selected once it turns up, and whether to rename it then.
  pub expected: Option<(OsString, bool)>,
  /// Its row, and for how many frames it has waited to be shown.
  to_show: Option<(usize, u8)>,
  /// How far down other contents are to be scrolled, as soon as they have been
  /// laid out: before that they can't be. And how many frames it waited.
  pub placed: Option<(f32, u8)>,
  /// How far down the folder is scrolled once it is read, and for which visit.
  pub resume: Option<(u64, Pixels)>,
  /// Where folders were left in this window, the latest last: what was
  /// pointed at and how far down, for when they are come back to.
  left: Vec<(PathBuf, Left)>,
  /// What was remembered last, for the next start.
  pub kept: Session,
  pub place: Option<session::Place>,
  pub saving: Option<Task<()>>,
  typed: (String, Instant),

  /// What is pinned to the sidebar.
  pub places: Vec<Place>,
  pub pins: Pins,
  /// What is pinned unless the user decides otherwise.
  pub usual: Vec<Place>,
  /// Unpinned, still fading away.
  pub leaving: Vec<Place>,
  pub drives: Vec<Drive>,
  pub pictures: Pictures,
  pub looks: Thumbs,
  pub view: View,
  /// How the entries are grouped, the groups shown, and those folded.
  pub group: Group,
  pub spans: Vec<Span>,
  /// A group folding or unfolding.
  pub fold: crate::folding::Folding,
  /// What of this folder was cut or copied, as of this frame.
  pub on_clipboard: (HashSet<OsString>, bool),
  /// Where the entries are, as last drawn.
  pub layout: Layout,
  /// Pixels of the screen to each of ours.
  pub scale: f32,
  /// What the wheel has turned toward the next view.
  pub turned: f32,

  /// Asks for another window.
  pub more: More,
  /// Files are being chosen for another app.
  pub chooser: Option<crate::choosing::Chooser>,
  pub helpers: Helpers,
  pub jobs: Vec<Under>,
  next_job: u64,
  pub notice: Option<Notice>,
  /// What is being taken back or done again, as the user is told then.
  pub undoing: Option<String>,
  pub aim: Option<Aim>,
  pub tabs: Tabs,
  pub menus: Menus<Do>,
  /// The files that may be deleted for good.
  pub asked: Asked<Vec<PathBuf>>,
  pub about: MenuOf,
  /// How many parts of the path there is no room for.
  pub folded: usize,
  pub menu_at: Point<Pixels>,
  pub offered: Offered,
  pub wave: Wave,
  /// What the rows were when the mark was last drawn: in another order, it
  /// doesn't slide.
  pub marked: (u64, Sort, usize),
  /// The rows of the folder just opened haven't been shown yet.
  fresh: bool,
  pub renaming: Option<Renaming>,
  pub several: Option<Several>,
  wish: Option<Wish>,
  /// A folder that is opened once its new name is there, and from where.
  after_rename: Option<((u64, PathBuf), PathBuf)>,
  /// The folder the window's title names.
  titled: PathBuf,

  pub list: ScrollHandle,
  pub side: ScrollHandle,
  born: Instant,
  /// Until the first full frame was reported.
  began: Option<Instant>,
  trace: bool,
  pub reader: Task<()>,
  pub sorter: Task<()>,
  /// What runs as long as the window: detached, it would outlive it.
  _follows: Vec<Task<()>>,
  _subs: Vec<Subscription>,
}

impl Host for Explorer {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Explorer {
  pub fn new(
    start: Option<At>,
    last: Session,
    more: More,
    began: Instant,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let theme = Theme::of(window.appearance());
    let search =
      cx.new(|cx| TextField::new(theme.search(), window, cx).placeholder("Search this folder"));
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("FILES_REDUCED_MOTION"));
    let subs = Self::hear(&search, window, cx);
    let focus = cx.focus_handle();
    focus.focus(window, cx);
    let (pictures, fetched) = Pictures::new();
    let (looks, seen) = Thumbs::new();
    let follows = Self::follows(fetched, seen, cx);
    let usual = sys::places();
    let places = pins::load(&usual);
    let first = home(&usual);
    let helpers = Helpers::default();
    helpers.warm();
    let mut new = Self {
      m,
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      bars: Scrollbars::default(),
      theme,
      focus,
      search,
      address: None,
      was_typed: None,
      query: String::new(),
      path: PathBuf::new(),
      back: Vec::new(),
      forward: Vec::new(),
      visit: 0,
      state: State::Ready,
      entries: Arc::default(),
      deep: Deep::default(),
      shown: Vec::new(),
      sort: SORT,
      hidden: state::hidden_shown(),
      picked: Selection::default(),
      sweep: None,
      press: Press::Plain,
      paths: Arc::default(),
      expected: None,
      placed: None,
      resume: None,
      left: Vec::new(),
      kept: Session::default(),
      place: None,
      saving: None,
      to_show: None,
      typed: (String::new(), began),
      places,
      pins: Pins::default(),
      usual,
      leaving: Vec::new(),
      drives: Vec::new(),
      pictures,
      looks,
      view: View::default(),
      layout: Layout::new(View::default(), 0.0),
      scale: 1.0,
      turned: 0.0,
      more,
      helpers,
      jobs: Vec::new(),
      next_job: 0,
      notice: None,
      undoing: None,
      aim: None,
      tabs: Tabs::default(),
      menus: Menus::default(),
      asked: Asked::default(),
      about: MenuOf::Folder,
      folded: 0,
      group: Group::None,
      spans: Vec::new(),
      fold: crate::folding::Folding::default(),
      on_clipboard: (HashSet::new(), false),
      menu_at: Point::default(),
      offered: Offered::default(),
      wave: Wave::default(),
      marked: (0, SORT, 0),
      fresh: true,
      renaming: None,
      several: None,
      wish: None,
      after_rename: None,
      titled: PathBuf::new(),
      list: ScrollHandle::new(),
      side: ScrollHandle::new(),
      born: began,
      began: Some(began),
      trace: std::env::var("FILES_TRACE").is_ok_and(|v| !v.is_empty()),
      reader: Task::ready(()),
      sorter: Task::ready(()),
      _follows: follows,
      _subs: subs,
      chooser: None,
    };
    new.begin(start, last, first, cx);
    new
  }

  /// What runs as long as the window does.
  fn follows(
    fetched: Receiver<Fetched>,
    seen: Receiver<files_core::looks::Seen>,
    cx: &mut Context<Self>,
  ) -> Vec<Task<()>> {
    vec![
      Self::show_pictures(fetched, cx),
      Self::show_looks(seen, cx),
      Self::follow_drives(cx),
    ]
  }

  fn hear(
    search: &Entity<TextField>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Vec<Subscription> {
    vec![
      cx.subscribe(search, |this, _, e: &TextFieldEvent, cx| {
        if matches!(e, TextFieldEvent::Changed) {
          this.searched(cx);
        }
      }),
      cx.observe_window_activation(window, |this: &mut Self, window, cx| {
        if window.is_window_active() {
          // Of several windows, the one used last is the one that comes back.
          this.kept = Session::default();
          Self::look_for_hidden(cx);
        }
      }),
      cx.on_release(Self::keep_session),
      cx.observe_window_appearance(window, |this, window, cx| {
        this.set_theme(&Theme::of(window.appearance()), cx);
      }),
    ]
  }

  fn set_theme(&mut self, theme: &Theme, cx: &mut Context<Self>) {
    self.theme = *theme;
    self
      .search
      .update(cx, |s, cx| s.set_style(theme.search(), cx));
    cx.notify();
  }

  /// Notices disks that come and go. Each is asked for its name and space
  /// once, on a thread of its own: one that sleeps holds up nobody.
  fn follow_drives(cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      loop {
        let now = cx.background_spawn(async { sys::drives() }).await;
        let updated = this.update(cx, |this, cx| {
          let before = std::mem::take(&mut this.drives);
          let changed = before.len() != now.len();
          for drive in now {
            if let Some(known) = before.iter().find(|d| d.root == drive.root) {
              this.drives.push(known.clone());
            } else {
              this.drives.push(drive.clone());
              Self::ask_drive(drive, cx);
            }
          }
          if changed {
            cx.notify();
          }
        });
        if updated.is_err() {
          return;
        }
        cx.background_executor().timer(Duration::from_secs(4)).await;
      }
    })
  }

  fn ask_drive(drive: Drive, cx: &mut Context<Self>) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
      let _ = tx.send_blocking(sys::ask(drive));
    });
    cx.spawn(async move |this, cx| {
      let Ok(answer) = rx.recv().await else { return };
      let _ = this.update(cx, |this, cx| {
        if let Some(d) = this.drives.iter_mut().find(|d| d.root == answer.root) {
          *d = answer;
        }
        cx.notify();
      });
    })
    .detach();
  }

  pub fn is_pinned(&self, path: &Path) -> bool {
    self.places.iter().any(|p| same(&p.path, path))
  }

  /// Opens a folder and remembers the one we leave.
  pub fn go(&mut self, to: &Path, cx: &mut Context<Self>) {
    // Renamed a moment ago, it isn't there yet under its new name.
    if self.is_being_named(to) {
      self.after_rename = Some((self.here(), to.to_path_buf()));
      return;
    }
    if same(to, &self.path) {
      self.reload(cx);
      return;
    }
    let from = self.path.clone();
    // Going up, the folder we come from is selected.
    let up = from.parent() == Some(to);
    self.expected = from.file_name().filter(|_| up).map(|n| (n.into(), false));
    self.back.push(from);
    self.forward.clear();
    self.enter(to, cx);
  }

  /// The tab that is shown, and its folder.
  fn here(&self) -> (u64, PathBuf) {
    let tab = self.tabs.id_at(self.tabs.at).unwrap_or_default();
    (tab, self.path.clone())
  }

  /// Opens a folder that took a while to be found, in the tab it was asked
  /// for in, unless that has gone on to another one.
  fn go_from(&mut self, from: &(u64, PathBuf), to: &Path, cx: &mut Context<Self>) {
    if *from == self.here() {
      self.go(to, cx);
    } else {
      self.send_tab(from, to);
    }
  }

  /// Whether a folder, or one it is in, is being given the name in `to`.
  fn is_being_named(&self, to: &Path) -> bool {
    self.jobs.iter().any(|j| match &j.job {
      Job::Rename { path, name } => path.parent().is_some_and(|p| to.starts_with(p.join(name))),
      _ => false,
    })
  }

  pub fn go_back(&mut self, cx: &mut Context<Self>) {
    if let Some(to) = self.back.pop() {
      self.forward.push(self.path.clone());
      self.expected = None;
      self.enter(&to, cx);
    }
  }

  pub fn go_forward(&mut self, cx: &mut Context<Self>) {
    if let Some(to) = self.forward.pop() {
      self.back.push(self.path.clone());
      self.expected = None;
      self.enter(&to, cx);
    }
  }

  pub fn go_up(&mut self, cx: &mut Context<Self>) {
    if let Some(up) = self.path.parent().map(Path::to_path_buf) {
      self.go(&up, cx);
    }
  }

  /// What is listed is complete already: its rows come in now.
  pub fn arrived(&mut self) {
    self.fresh = false;
    self.wave.begin();
  }

  pub fn enter(&mut self, to: &Path, cx: &mut Context<Self>) {
    self.leave();
    self.sweep = None;
    self.to_show = None;
    self.placed = None;
    if let Some(drive) = self.drives.iter().find(|d| to.starts_with(&d.root)) {
      Self::ask_drive(drive.clone(), cx);
    }
    // Windows' own functions don't all take what is typed, such as `C:\\Users`.
    self.path = to.components().collect();
    self.view = views::view(&self.path);
    self.group = views::grouping(&self.path);
    self.sort = views::sorting(&self.path);
    self.fold.shut.clear();
    self.spans.clear();
    self.visit += 1;
    // At once: what is listed must never belong to another folder.
    self.entries = Arc::default();
    self.deep = Deep::default();
    self.shown.clear();
    self.picked.clear();
    self.paths = Arc::default();
    self.close_menu();
    self.fresh = true;
    (self.renaming, self.several) = (None, None);
    self.close_address(cx);
    self.sorter = Task::ready(());
    if !self.query.is_empty() {
      self.query.clear();
      self.search.update(cx, |s, cx| s.set_text("", cx));
    }
    self.list.set_offset(Point::default());
    self.come_back();
    self.read(cx);
  }

  /// Notes where this folder is left.
  fn leave(&mut self) {
    if self.path.as_os_str().is_empty() || !matches!(self.state, State::Ready) {
      return;
    }
    let left = Left {
      lead: self.picked.lead().map(OsStr::to_os_string),
      down: -self.list.offset().y,
    };
    self.left.retain(|(path, _)| !same(path, &self.path));
    self.left.push((self.path.clone(), left));
    if self.left.len() > REMEMBERED {
      self.left.remove(0);
    }
  }

  /// Back in a folder: what was pointed at is again, as far down as it was.
  /// Going up without having been here, the folder come from is pointed at.
  fn come_back(&mut self) {
    let left = self.left.iter().find(|(path, _)| same(path, &self.path));
    let Some((_, left)) = left else {
      return;
    };
    if let Some(lead) = &left.lead {
      self.expected = Some((lead.clone(), false));
    }
    self.resume = Some((self.visit, left.down));
  }

  pub fn reload(&mut self, cx: &mut Context<Self>) {
    self.read(cx);
  }

  pub fn read(&mut self, cx: &mut Context<Self>) {
    self.state = State::Reading(Instant::now());
    let news = folder::open(self.path.clone());
    // Replacing the task drops the one before, and with it its thread's ear.
    self.reader = cx.spawn(async move |this, cx| {
      while let Ok(news) = news.recv().await {
        let taken = this.update(cx, |this, cx| match news {
          News::At(real) => {
            this.path = real;
            this.refresh_paths();
            cx.notify();
          }
          News::Read(entries) => this.arrange(entries, cx),
          News::Failed(why) => {
            this.entries = Arc::default();
            this.deep = Deep::default();
            this.state = State::Failed(why.into());
            this.refilter();
            cx.notify();
          }
        });
        if taken.is_err() {
          return;
        }
      }
    });
    let visit = self.visit;
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(PATIENCE).await;
      let _ = this.update(cx, |this, cx| {
        if this.visit == visit && matches!(this.state, State::Reading(_)) {
          cx.notify();
        }
      });
    })
    .detach();
    cx.notify();
  }

  /// Orders entries elsewhere: a folder can hold a hundred thousand.
  pub fn arrange(&mut self, mut entries: Vec<Entry>, cx: &mut Context<Self>) {
    let sort = self.sort;
    self.sorter = cx.spawn(async move |this, cx| {
      let entries = cx
        .background_spawn(async move {
          order::arrange(&mut entries, sort);
          entries
        })
        .await;
      let _ = this.update(cx, |this, cx| {
        if this.sort != sort {
          // Another order was chosen meanwhile.
          return this.arrange(entries, cx);
        }
        this.set_own(entries);
        this.state = State::Ready;
        // A new folder's rows come in one by one; a refresh changes in place.
        if std::mem::take(&mut this.fresh) {
          this.wave.begin();
        }
        this.refilter();
        if let Some((_, down)) = this.resume.take_if(|(visit, _)| *visit == this.visit) {
          this.list.set_offset(point(px(0.), -down));
          // Until it is laid out, it can't go so far.
          this.placed = Some((f32::from(down), 0));
        }
        this.meet_expected(cx);
        cx.notify();
      });
    });
  }

  pub fn sort_by(&mut self, column: Column, cx: &mut Context<Self>) {
    self.sort = Sort {
      column,
      descending: if self.sort.column == column {
        !self.sort.descending
      } else {
        // The latest and the largest are what one looks for.
        matches!(column, Column::Modified | Column::Size)
      },
    };
    // For this folder only, and remembered for it.
    views::set_sorting(&self.path, self.sort);
    cx.background_spawn(async {
      if let Err(e) = views::save_sorts() {
        eprintln!("explorer: the order isn't remembered: {e}");
      }
    })
    .detach();
    // What is still being read is ordered so once it is there.
    if !matches!(self.state, State::Reading(_)) {
      self.arrange(self.entries[..self.deep.own].to_vec(), cx);
    }
    self.sort_found();
    cx.notify();
  }

  fn searched(&mut self, cx: &mut Context<Self>) {
    self.query = self.search.read(cx).text().to_string();
    self.look_deeper(false, cx);
    self.refilter();
    self.list.set_offset(Point::default());
    cx.notify();
  }

  pub fn toggle_hidden(&mut self, cx: &mut Context<Self>) {
    self.hidden = !self.hidden;
    self.look_deeper(false, cx);
    self.refilter();
    state::show_hidden(self.hidden);
    let saved = cx.background_spawn(async { state::save_hidden() });
    cx.spawn(async move |this, cx| {
      if let Err(e) = saved.await {
        let _ = this.update(cx, |this, cx| {
          this.tell(format!("Not remembered for next time: {e}"), cx);
        });
      }
    })
    .detach();
    cx.notify();
  }

  /// Draws icons as they are found.
  fn show_pictures(fetched: Receiver<Fetched>, cx: &mut Context<Self>) -> Task<()> {
    cx.spawn(async move |this, cx| {
      while let Ok(first) = fetched.recv().await {
        let taken = this.update(cx, |this, cx| {
          this.pictures.take(first);
          while let Ok(more) = fetched.try_recv() {
            this.pictures.take(more);
          }
          cx.notify();
        });
        if taken.is_err() {
          return;
        }
      }
    })
  }

  /// Another window may have shown or hidden them meanwhile.
  fn look_for_hidden(cx: &mut Context<Self>) {
    let now = cx.background_spawn(async {
      // Asked again when a photo is opened.
      let _ = state::viewed_here();
      state::hidden_shown()
    });
    cx.spawn(async move |this, cx| {
      let now = now.await;
      let _ = this.update(cx, |this, cx| this.take_hidden(now, cx));
    })
    .detach();
  }

  pub fn take_hidden(&mut self, now: bool, cx: &mut Context<Self>) {
    if self.hidden != now {
      self.hidden = now;
      self.refilter();
      cx.notify();
    }
  }

  pub fn refilter(&mut self) {
    self.shown = order::shown(&self.entries, &self.query, self.hidden);
    let entries = self.entries.clone();
    let searching = !self.query.trim().is_empty();
    let by = match self.group {
      Group::None if searching => Group::Place,
      chosen => chosen,
    };
    self.spans = groups::group(&entries, &mut self.shown, by, &self.fold.shut, sys::day);
    self.picked.keep(&names(&entries, &self.shown));
    self.refresh_paths();
  }

  /// Keeps the paths in step with the selection.
  pub fn refresh_paths(&mut self) {
    self.paths = Arc::new(
      self
        .shown
        .iter()
        .map(|i| &self.entries[*i].name)
        .filter(|n| self.picked.has(n))
        .map(|n| self.path.join(n))
        .collect(),
    );
    self.plan_names();
  }

  fn meet_expected(&mut self, cx: &mut Context<Self>) {
    let Some((name, rename)) = self.expected.take() else {
      return;
    };
    let at = self
      .shown
      .iter()
      .position(|i| self.entries[*i].name == name);
    let Some(at) = at else {
      // Not there yet: the next reading may bring it.
      self.expected = Some((name, rename));
      return;
    };
    self.mark(&name, Reach::Only, cx);
    self.to_show = Some((at, 0));
    if rename {
      self.wish = Some(Wish::Rename);
    }
  }

  /// The user selects something: what was waited for isn't anymore.
  pub fn pick(&mut self, name: &OsStr, reach: Reach, cx: &mut Context<Self>) {
    self.forget_expected();
    self.mark(name, reach, cx);
  }

  pub fn pick_none(&mut self) {
    self.forget_expected();
    self.picked.clear();
    self.refresh_paths();
  }

  fn forget_expected(&mut self) {
    (self.expected, self.to_show) = (None, None);
  }

  fn mark(&mut self, name: &OsStr, reach: Reach, cx: &mut Context<Self>) {
    let entries = self.entries.clone();
    self.picked.pick(&names(&entries, &self.shown), name, reach);
    self.refresh_paths();
    cx.notify();
  }

  fn step(&mut self, by: isize, reach: Reach, cx: &mut Context<Self>) {
    self.forget_expected();
    let entries = self.entries.clone();
    if let Some(at) = self.picked.step(&names(&entries, &self.shown), by, reach) {
      self.show_row(at);
    }
    self.refresh_paths();
    cx.notify();
  }

  /// Up or down by so many rows of what is drawn.
  fn step_rows(&mut self, by: isize, reach: Reach, cx: &mut Context<Self>) {
    let by = self.layout.rows(self.lead_at(), by, self.shown.len());
    self.step(by, reach, cx);
  }

  /// Where the one last selected is listed.
  pub fn lead_at(&self) -> Option<usize> {
    let lead = self.picked.lead()?;
    let at = |i: &usize| self.entries[*i].name == lead;
    self.shown.iter().position(at)
  }

  pub fn view_height(&self) -> f32 {
    f32::from(self.list.bounds().size.height)
  }

  fn place_list(&mut self) {
    const FRAMES: u8 = 4;
    let Some((down, frames)) = self.placed.take() else {
      return;
    };
    self.list.set_offset(point(px(0.), px(-down)));
    if f32::from(self.list.max_offset().y) + 1.0 < down && frames < FRAMES {
      self.placed = Some((down, frames + 1));
    }
    self.m.request_frame();
  }

  /// Shows the row that was waited for, once the list has been laid out with
  /// it: before that it can't scroll so far.
  fn show_expected(&mut self) {
    const FRAMES: u8 = 60;
    let Some((row, frames)) = self.to_show else {
      return;
    };
    let needed = self.layout.at(row).1 + self.layout.tall - self.view_height();
    let laid_out = self.view_height() > 0.0 && f32::from(self.list.max_offset().y) + 1.0 > needed;
    // The scrollbar hears of it a frame later.
    self.to_show = Some((row, if laid_out { FRAMES } else { frames + 1 }));
    if frames >= FRAMES {
      self.to_show = None;
      self.show_row(row);
    }
    self.m.request_frame();
  }

  pub fn show_row(&mut self, row: usize) {
    let l = self.layout.clone();
    // With what is around it.
    let (top, view) = (l.at(row).1 - l.top, self.view_height());
    let tall = l.tall + l.top * 2.0;
    let at = -f32::from(self.list.offset().y);
    if top < at {
      self.bars.scroll_to("files", top);
    } else if view > 0.0 && top + tall > at + view {
      self.bars.scroll_to("files", top + tall - view);
    }
  }

  /// Opens what is selected: the one folder here, files in their programs.
  pub fn open_selected(&mut self, cx: &mut Context<Self>) {
    /// More at once is rather a slip than a wish.
    const MOST: usize = 15;
    let chosen: Vec<(PathBuf, bool, bool)> = self
      .shown
      .iter()
      .map(|i| &self.entries[*i])
      .filter(|e| self.picked.has(&e.name))
      .map(|e| {
        let path = self.path.join(&e.name);
        let seen = !e.folder && viewer_core::is_ours(&path) && !e.is_typescript();
        (path, e.folder, seen)
      })
      .collect();
    if let [(path, true, _)] = chosen.as_slice() {
      self.go(path, cx);
      return;
    }
    if self.open_in_chooser(cx) {
      return;
    }
    if chosen.len() > MOST {
      self.tell(
        format!("Select up to {MOST} files to open them together"),
        cx,
      );
      return;
    }
    // One window shows them one after the other: the first is enough.
    let mut viewed = false;
    for (path, folder, seen) in chosen {
      if seen && state::is_viewed_here() {
        if !std::mem::replace(&mut viewed, true) {
          self.more.home().view(&path);
        }
      } else if !folder && editor_core::is_project(&path) {
        self.more.home().edit(&[path]);
      } else if !folder {
        self.start(Job::Open(path), cx);
      }
    }
  }

  pub fn tell(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
    const FOR: Duration = Duration::from_secs(8);
    self.notice = Some(Notice {
      text: text.into(),
      until: Instant::now() + FOR,
    });
    cx.spawn(async move |this, cx| {
      cx.background_executor().timer(FOR).await;
      let _ = this.update(cx, |this, cx| {
        if this
          .notice
          .as_ref()
          .is_some_and(|n| n.until <= Instant::now())
        {
          this.notice = None;
          cx.notify();
        }
      });
    })
    .detach();
    cx.notify();
  }

  pub fn drags_out(&self) -> bool {
    self.jobs.iter().any(|j| matches!(j.job, Job::Drag(_)))
  }

  /// Hands a job to a helper process and listens for its answer.
  pub fn start(&mut self, job: Job, cx: &mut Context<Self>) -> u64 {
    self.start_at(job, None, cx)
  }

  fn start_at(&mut self, job: Job, turn: Option<Turn>, cx: &mut Context<Self>) -> u64 {
    let (running, words) = self.helpers.start(job.clone());
    let id = self.next_job;
    self.next_job += 1;
    self.jobs.push(Under {
      id,
      job,
      waiting: None,
      did: (0, 0),
      running,
      from: self.here(),
      _turn: turn,
    });
    cx.spawn(async move |this, cx| {
      while let Ok(word) = words.recv().await {
        let _ = this.update(cx, |this, cx| this.heard(id, word, cx));
      }
    })
    .detach();
    cx.notify();
    id
  }

  fn heard(&mut self, id: u64, word: Word, cx: &mut Context<Self>) {
    let Some(at) = self.jobs.iter().position(|j| j.id == id) else {
      return;
    };
    match word {
      Word::Waiting(who) => self.jobs[at].waiting = Some(who),
      Word::Offer(offer) => self.offered.take(id, offer),
      // Not for a job of this window.
      Word::Fact(_) | Word::Picture(..) => {}
      Word::Did(step) => {
        self.jobs[at].did.0 += 1;
        self.forget_found(&step, cx);
      }
      Word::Stay(count) => self.jobs[at].did.1 += count,
      Word::Folder(to) => {
        let from = self.jobs[at].from.clone();
        self.go_from(&from, &to, cx);
      }
      Word::Offered => self.show_offers(id, cx),
      Word::Done => {
        let Under { job, did, .. } = self.jobs.remove(at);
        if let Job::Undo(_) = &job {
          self.undone(did, cx);
        }
        // A reading in between may have missed some.
        if let Job::RenameAll(all) = &job {
          self.pick_renamed(all);
        }
        if let Job::Keep { paths, cut } = &job {
          let what = describe(paths);
          self.tell(
            if *cut {
              format!("{what} will move where you paste")
            } else {
              format!("{what} copied")
            },
            cx,
          );
        }
        if let Some((from, to)) = self.after_rename.take() {
          if self.is_being_named(&to) {
            self.after_rename = Some((from, to));
          } else {
            self.go_from(&from, &to, cx);
          }
        }
        // Where Windows can't tell us of changes, as on some shares.
        if !matches!(
          job,
          Job::Drag(_)
            | Job::Open(_)
            | Job::OpenWith(_)
            | Job::Terminal(_)
            | Job::Reveal(_)
            | Job::Properties(_)
            | Job::Facts(_)
            | Job::Keep { .. }
            // Asked for with every menu, and seldom chosen from.
            | Job::Offers { .. }
        ) {
          self.reload(cx);
          self.look_deeper(true, cx);
        }
      }
      Word::Failed(why) => {
        let Under { job, .. } = self.jobs.remove(at);
        // A menu without them is what one gets then.
        if matches!(job, Job::Offers { .. }) && !self.offered.chose(id) {
          self.offers_failed(id);
          return;
        }
        if matches!(
          job,
          Job::Rename { .. } | Job::NewFolder { .. } | Job::NewFile { .. }
        ) {
          self.expected = None;
        }
        if matches!(job, Job::Keep { .. }) {
          crate::kept::lost();
        }
        if matches!(job, Job::Undo(_)) {
          self.undoing = None;
          self.reload(cx);
        }
        if matches!(job, Job::Rename { .. } | Job::RenameAll(_)) {
          self.after_rename = None;
          // The old name is back in the list.
          self.reload(cx);
        }
        self.tell(format!("{}: {why}", about(&job)), cx);
      }
    }
    cx.notify();
  }

  pub fn keep(&mut self, cut: bool, cx: &mut Context<Self>) {
    if self.paths.is_empty() {
      return;
    }
    let paths = self.paths.to_vec();
    let n = kept::keep(paths.clone(), cut);
    cx.spawn(async move |this, cx| {
      let turn = kept::turn(Some(n)).await;
      let _ = this.update(cx, |this, cx| {
        this.start_at(Job::Keep { paths, cut }, Some(turn), cx);
      });
    })
    .detach();
    cx.notify();
  }

  pub fn paste(&mut self, cx: &mut Context<Self>) {
    let to = self.path.clone();
    cx.spawn(async move |this, cx| {
      drop(kept::turn(None).await);
      let _ = this.update(cx, |this, cx| {
        this.start(Job::Paste(to), cx);
      });
    })
    .detach();
  }

  pub fn new_folder(&mut self, cx: &mut Context<Self>) {
    if let Some(name) = self.free_name("New folder", "") {
      let within = self.path.clone();
      self.start(Job::NewFolder { within, name }, cx);
    }
  }

  /// An empty text file, named at once.
  pub fn new_file(&mut self, cx: &mut Context<Self>) {
    if let Some(name) = self.free_name("New file", ".txt") {
      let within = self.path.clone();
      self.start(Job::NewFile { within, name }, cx);
    }
  }

  /// A name nothing here has yet, expected to come and be renamed.
  fn free_name(&mut self, stem: &str, end: &str) -> Option<OsString> {
    if !matches!(self.state, State::Ready) {
      return None;
    }
    let own = &self.entries[..self.deep.own];
    let taken = |n: &str| own.iter().any(|e| e.label.eq_ignore_ascii_case(n));
    let mut name = format!("{stem}{end}");
    let mut n = 2;
    while taken(&name) {
      name = format!("{stem} ({n}){end}");
      n += 1;
    }
    self.expected = Some((name.clone().into(), true));
    Some(name.into())
  }

  pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.picked.len() > 1 {
      return self.rename_all(window, cx);
    }
    let Some(entry) = self
      .picked
      .lead()
      .filter(|l| self.picked.has(l))
      .and_then(|l| self.entries.iter().find(|e| e.name == l))
    else {
      return;
    };
    let (name, label) = (entry.name.clone(), entry.label.clone());
    // The extension stays unless it is chosen on purpose.
    let stem = if entry.folder {
      label.len()
    } else {
      Path::new(&label)
        .file_stem()
        .map_or(label.len(), |s| s.to_string_lossy().len())
    };
    let style = self.theme.search();
    let field = cx.new(|cx| TextField::new(style, window, cx));
    field.update(cx, |f, cx| {
      f.set_text(&label, cx);
      f.select_range(0..stem, cx);
    });
    let handle = field.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
    let sub = cx.subscribe_in(&field, window, |this, _, e: &TextFieldEvent, window, cx| {
      if matches!(e, TextFieldEvent::Submitted) {
        this.finish_rename(true, window, cx);
      }
    });
    self.renaming = Some(Renaming {
      name,
      field,
      _sub: sub,
    });
    cx.notify();
  }

  pub fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some(r) = self.renaming.take() else {
      return;
    };
    window.focus(&self.focus, cx);
    let text = r.field.read(cx).text().trim().to_string();
    cx.notify();
    let was = Path::new(&r.name);
    if !keep || was.file_name() == Some(OsStr::new(&text)) {
      return;
    }
    if let Some(why) = bad_name(&text) {
      self.tell(why, cx);
      return;
    }
    // One found further down stays in its folder.
    let name: OsString = was.with_file_name(&text).into();
    // Shown, and opened, by its new name at once.
    let mut entries = self.entries.to_vec();
    if let Some(e) = entries.iter_mut().find(|e| e.name == r.name) {
      e.name.clone_from(&name);
      e.label.clone_from(&text);
    }
    self.entries = Arc::new(entries);
    self.refilter();
    self.pick(&name, Reach::Only, cx);
    self.expected = Some((name, false));
    self.start(
      Job::Rename {
        path: self.path.join(&r.name),
        name: text.into(),
      },
      cx,
    );
  }

  /// Goes to the folder something is in, and points at it.
  pub fn locate(&mut self, path: &Path, cx: &mut Context<Self>) {
    if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
      self.go(folder, cx);
      (self.expected, self.resume) = (Some((name.into(), false)), None);
    }
  }

  /// Another window, at this folder.
  pub fn new_window(&self, at: &Path) {
    self.more.window(at.to_path_buf());
  }

  pub fn wish_names(&mut self, keep: bool) {
    self.wish = Some(Wish::Names(keep));
  }

  /// Done with the next frame, which has the window.
  pub fn wish_for(&mut self, act: Do) {
    self.wish = Some(Wish::Choose(act));
  }

  fn control_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let shift = e.keystroke.modifiers.shift;
    match e.keystroke.key.as_str() {
      "a" => {
        self.forget_expected();
        let entries = self.entries.clone();
        self.picked.all(&names(&entries, &self.shown));
        self.refresh_paths();
        cx.notify();
      }
      "c" if shift => self.copy_paths(cx),
      "c" => self.keep(false, cx),
      "x" => self.keep(true, cx),
      "v" => self.paste(cx),
      "n" if e.keystroke.modifiers.alt => self.new_file(cx),
      "n" if shift => self.new_folder(cx),
      "n" => self.new_window(&self.path),
      "t" if shift => self.reopen_tab(cx),
      "t" => self.open_tab(self.path.clone(), true, cx),
      "w" => self.close_tab(self.tabs.at, window, cx),
      "tab" => self.turn_tab(if shift { -1 } else { 1 }, cx),
      n @ ("1" | "2" | "3") if shift => {
        self.set_view(View::ALL[n.parse().unwrap_or(1) - 1], cx);
      }
      n @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") => {
        // The last one for 9, however many there are.
        let last = self.tabs.len() - 1;
        let at = n.parse::<usize>().unwrap_or(1) - 1;
        if n == "9" || at <= last {
          self.show_tab(at.min(last), cx);
        }
      }
      "h" => self.toggle_hidden(cx),
      "z" if e.keystroke.modifiers.shift => self.go_through(Way::Again, cx),
      "z" => self.go_through(Way::Back, cx),
      "y" => self.go_through(Way::Again, cx),
      "r" => self.reload(cx),
      "l" => self.edit_address(window, cx),
      "f" | "e" => {
        let field = self.search.read(cx).focus_handle(cx);
        window.focus(&field, cx);
        self.search.update(cx, TextField::select_everything);
      }
      _ => {}
    }
  }

  fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    let k = &e.keystroke;
    match self.asked.key(&k.key, e.is_held) {
      Reply::Ignored => {}
      Reply::Taken => return cx.notify(),
      Reply::Yes(act) => {
        self.agreed(act, window, cx);
        return cx.notify();
      }
    }
    match self.menus.key(&k.key) {
      Pressed::Ignored => {}
      Pressed::Taken => {
        if !self.menus.is_open() {
          self.close_menu();
        }
        return cx.notify();
      }
      Pressed::Chose(act) => return look::choose(self, act, window, cx),
    }
    if k.key == "escape" {
      self.escape(window, cx);
      return;
    }
    let searching = self.search.read(cx).focus_handle(cx).is_focused(window);
    let typing = self.renaming.is_some() || self.address.is_some();
    if self.several_key(&k.key, window, cx) || typing || self.names_several(window, cx) {
      return;
    }
    // Ctrl+Alt is how some keyboards type a character, but for this one.
    let new_file = k.modifiers.control && k.key == "n";
    if k.modifiers.alt && !new_file {
      match k.key.as_str() {
        "left" => self.go_back(cx),
        "right" => self.go_forward(cx),
        "up" => self.go_up(cx),
        "enter" => self.show_properties(window, cx),
        _ => {}
      }
      return;
    }
    if k.modifiers.control {
      // In the search field these are about its text.
      if !searching || !matches!(k.key.as_str(), "a" | "c" | "x" | "v" | "y" | "z") {
        self.control_key(e, window, cx);
      }
      return;
    }
    let reach = if k.modifiers.shift {
      Reach::Range
    } else {
      Reach::Only
    };
    let page = ((self.view_height() / self.layout.tall) as isize - 1).max(1);
    let grid = self.layout.columns > 1;
    match k.key.as_str() {
      "up" => self.step_rows(-1, reach, cx),
      "down" => self.step_rows(1, reach, cx),
      "pageup" => self.step_rows(-page, reach, cx),
      "pagedown" => self.step_rows(page, reach, cx),
      "enter" => self.open_selected(cx),
      "menu" => self.menu_by_key(false, cx),
      "f10" if k.modifiers.shift => self.menu_by_key(true, cx),
      "f5" => self.reload(cx),
      "f4" => self.edit_address(window, cx),
      "f2" => self.rename(window, cx),
      // With nothing typed, the search field has no use for them.
      "home" if self.query.is_empty() => self.step(isize::MIN, reach, cx),
      "end" if self.query.is_empty() => self.step(isize::MAX, reach, cx),
      _ if searching => {}
      "left" if grid => self.step(-1, reach, cx),
      "right" if grid => self.step(1, reach, cx),
      "home" => self.step(isize::MIN, reach, cx),
      "end" => self.step(isize::MAX, reach, cx),
      "delete" if k.modifiers.shift => self.ask_erase(cx),
      "delete" => self.recycle(cx),
      "backspace" => self.go_back(cx),
      _ => {
        if let Some(c) = &k.key_char {
          self.jump(&c.clone(), cx);
        }
      }
    }
  }

  fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    if self.renaming.is_some() {
      self.finish_rename(false, window, cx);
    } else if self.several.is_some() {
      self.finish_all(false, window, cx);
    } else if self.close_address(cx) {
      window.focus(&self.focus, cx);
    } else if !self.undo_grab() && !self.undo_sweep() {
      if self.query.is_empty() {
        self.pick_none();
      } else {
        self.search.update(cx, |s, cx| s.set_text("", cx));
        self.searched(cx);
      }
      window.focus(&self.focus, cx);
    }
    cx.notify();
  }

  /// Typing goes to the next name that starts like that.
  fn jump(&mut self, c: &str, cx: &mut Context<Self>) {
    let now = Instant::now();
    if now - self.typed.1 > Duration::from_secs(1) {
      self.typed.0.clear();
    }
    self.typed.0.push_str(&c.to_lowercase());
    self.typed.1 = now;
    let start = self.typed.0.clone();
    let found = self.shown.iter().position(|i| {
      self.entries[*i]
        .label
        .to_lowercase()
        .starts_with(start.as_str())
    });
    if let Some(at) = found {
      let name = self.entries[self.shown[at]].name.clone();
      self.pick(&name, Reach::Only, cx);
      self.show_row(at);
    }
  }

  /// Scripted steps for menus and tabs. Whether it was one.
  fn demo_menu(&mut self, name: &str, arg: &str, cx: &mut Context<Self>) -> bool {
    let at = || {
      let (x, y) = arg.split_once(',').unwrap_or(("520", "300"));
      let n = |n: &str| px(n.parse().unwrap_or(300.0));
      point(n(x), n(y))
    };
    match name {
      "menu" => self.open_menu(MenuOf::Selection, at(), cx),
      "foldermenu" => self.open_menu(MenuOf::Folder, at(), cx),
      "placemenu" => {
        let path = self.places.first().map(|p| p.path.clone());
        if let Some(path) = path {
          self.open_menu(MenuOf::Place(path), at(), cx);
        }
      }
      "key" => {
        if let Pressed::Chose(act) = self.menus.key(arg) {
          self.wish = Some(Wish::Choose(act));
        }
      }
      // By what the row says.
      "choose" => {
        if let Some(act) = self.act_called(arg) {
          self.wish = Some(Wish::Choose(act));
        } else {
          eprintln!("not in the menu: {arg}");
        }
      }
      "view" => {
        let named = |v: &View| v.name().eq_ignore_ascii_case(arg);
        if let Some(view) = View::ALL.into_iter().find(named) {
          self.set_view(view, cx);
        }
      }
      "shut" => self.close_menu(),
      "group" => {
        if let Some(group) = Group::called(arg) {
          self.group_by(group, cx);
        }
      }
      "fold" => {
        if let Some(kind) = self
          .spans
          .get(arg.parse().unwrap_or(0))
          .map(|s| s.kind.clone())
        {
          self.fold_group(&kind, cx);
        }
      }
      // A tab by its place, carried so far, then let go of.
      "grabtab" => {
        if let Some(tab) = self.tabs.id_at(arg.parse().unwrap_or(0)) {
          self.take_tab(tab, point(px(300.), px(20.)));
        }
      }
      "pulltab" => {
        let (x, y) = arg.split_once(',').unwrap_or((arg, "0"));
        let n = |n: &str| n.parse().unwrap_or(0.0);
        self.pull_tab(point(px(300. + n(x)), px(20. + n(y))), cx);
      }
      "letgotab" => self.let_tab_go(cx),
      "tab" => self.open_tab(self.path.join(arg), true, cx),
      "show" => self.show_tab(arg.parse().unwrap_or(0), cx),
      "closetab" => self.wish = Some(Wish::CloseTab),
      "reopen" => self.reopen_tab(cx),
      "pin" => self.edit_places(Edit::Pin(self.path.join(arg)), cx),
      // A pin by its name, then how far it is pulled in all.
      "grab" => {
        let found = self.places.iter().find(|p| p.name == arg);
        if let Some(path) = found.map(|p| p.path.clone()) {
          self.take_pin(&path, Point::default());
        }
      }
      "pull" => self.pull_pin(point(px(3.), px(arg.parse().unwrap_or(0.0))), cx),
      "letgo" => {
        self.let_pin_go(cx);
        self.end_sweep(cx);
      }
      "unpin" => {
        let found = self.places.iter().find(|p| p.name == arg);
        if let Some(path) = found.map(|p| p.path.clone()) {
          self.edit_places(Edit::Unpin(path), cx);
        }
      }
      _ => return false,
    }
    true
  }

  /// Scripted steps (`FILES_DEMO`), to check the app without a mouse.
  pub fn demo(&mut self, action: &str, cx: &mut Context<Self>) {
    let (name, arg) = action.split_once('=').unwrap_or((action, ""));
    if self.demo_menu(name, arg, cx) {
      cx.notify();
      return;
    }
    if self.demo_sheet(name, arg, cx) {
      return cx.notify();
    }
    if self.demo_typing(name, arg, cx) {
      return cx.notify();
    }
    match name {
      "go" => self.go(Path::new(arg), cx),
      "back" => self.go_back(cx),
      "up" => self.go_up(cx),
      "down" => self.step_rows(1, Reach::Only, cx),
      "right" => self.step(1, Reach::Only, cx),
      "more" => self.step_rows(1, Reach::Range, cx),
      // A box from one place in the window to another, then let go of.
      "sweep" | "sweepto" => {
        let n: Vec<f32> = arg.split(',').filter_map(|n| n.parse().ok()).collect();
        if let [x, y, rest @ ..] = n.as_slice() {
          if name == "sweep" {
            self.begin_sweep(
              point(px(*x), px(*y)),
              Selection::default(),
              gpui::Modifiers::default(),
            );
          }
          let to = if let [x, y] = rest {
            (*x, *y)
          } else {
            (*x, *y)
          };
          self.sweep_to(point(px(to.0), px(to.1)), cx);
        }
      }
      "pick" => self.pick(OsStr::new(arg), Reach::Only, cx),
      "open" => self.open_selected(cx),
      "enter-chooser" => self.choose(cx),
      "sort" => self.sort_by(
        match arg {
          "modified" => Column::Modified,
          "type" => Column::Type,
          "size" => Column::Size,
          _ => Column::Name,
        },
        cx,
      ),
      "search" => {
        self.search.update(cx, |s, cx| s.set_text(arg, cx));
        self.searched(cx);
      }
      "rename" => self.wish = Some(Wish::Rename),
      "above" => {
        self.toggle_above(cx);
      }
      "address" => self.wish = Some(Wish::Address),
      "scroll" => self.bars.fling("files", arg.parse().unwrap_or(400.0)),
      // With `FILES_REHEARSE_DRAG` set, the helper needs no mouse for this.
      "dragout" => self.drag_out(self.paths.to_vec(), cx),
      "giveup" => {
        for j in &self.jobs {
          j.running.give_up();
        }
      }
      "copy" => self.keep(false, cx),
      "cut" => self.keep(true, cx),
      "paste" => self.paste(cx),
      "newfolder" => self.new_folder(cx),
      "newfile" => self.new_file(cx),
      "recycle" => self.recycle(cx),
      "erase" => self.ask_erase(cx),
      "answer" if arg == "yes" => {
        if let Some(paths) = self.asked.yes() {
          self.start(Job::Erase(paths), cx);
        }
      }
      "answer" => {
        self.asked.shut();
      }
      "again" => self.press_tab(arg.parse().unwrap_or(self.tabs.at), cx),
      // What is being renamed gets this name.
      "name" => {
        if let Some(r) = &self.renaming {
          r.field.clone().update(cx, |f, cx| f.set_text(arg, cx));
          self.wish = Some(Wish::Settle);
        }
      }
      "moveto" | "copyto" => {
        let (paths, to) = (self.paths.to_vec(), self.path.join(arg));
        let job = if name == "moveto" {
          Job::Move { paths, to }
        } else {
          Job::Copy { paths, to }
        };
        self.start(job, cx);
      }
      "light" => self.set_theme(&Theme::of(gpui::WindowAppearance::Light), cx),
      _ => eprintln!("unknown step: {action}"),
    }
    cx.notify();
  }

  /// Steps for the path typed in and for tabs carried between windows.
  fn demo_typing(&mut self, name: &str, arg: &str, cx: &mut Context<Self>) -> bool {
    match name {
      "leave" => self.wish = Some(Wish::Settle),
      "names" => self.type_names(arg, cx),
      "give" => self.wish_names(true),
      "undo" => self.go_through(Way::Back, cx),
      "redo" => self.go_through(Way::Again, cx),
      "typed" => self.type_address(arg, cx),
      "offer" => drop(self.step_offer(arg.parse().unwrap_or(1), cx)),
      "complete" => drop(self.complete_offer(cx)),
      "window" => self.new_window(&self.path.join(arg)),
      // The tab held so far over another window's bar, from its left.
      "pullover" => {
        if let Some(at) = self.over_other(arg.parse().unwrap_or(0.0)) {
          self.pull_tab(at, cx);
        }
      }
      _ => return false,
    }
    true
  }

  fn pressed(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
    self.press = Press::Plain;
    // Beside the question, on the window's title bar: a no, too.
    if at.y < px(crate::tabs::BAR) && self.asked.shut() {
      cx.notify();
    }
    // The click on what a menu came out of closes it by itself.
    let own = self.above_open() && self.anchors.contains("above", at);
    if self.menus.is_open() && !self.menus.contains(at) && !own {
      self.close_menu();
      cx.notify();
    }
    if (self.renaming.is_some() && !self.anchors.contains("rename", at))
      || (self.address.is_some()
        && !self.anchors.contains("address", at)
        && !self.anchors.contains("address-list", at))
    {
      self.wish = Some(Wish::Settle);
      cx.notify();
    }
  }
}

/// Where a window opens that isn't told where.
fn home(usual: &[Place]) -> PathBuf {
  let first = usual.first();
  first.map_or_else(|| PathBuf::from("/"), |p| p.path.clone())
}

/// The names listed, from the top.
pub fn names<'a>(entries: &'a [Entry], shown: &[usize]) -> Vec<&'a OsStr> {
  shown.iter().map(|i| entries[*i].name.as_os_str()).collect()
}

/// What a job was about, for when it failed.
fn about(job: &Job) -> String {
  match job {
    Job::Drag(p) => format!("{} not dragged", describe(p)),
    Job::Copy { paths, to } => format!("{} not copied to {}", describe(paths), title(to)),
    Job::Move { paths, to } => format!("{} not moved to {}", describe(paths), title(to)),
    Job::Recycle(p) | Job::Erase(p) => format!("{} not deleted", describe(p)),
    Job::Rename { path, .. } => format!("{} not renamed", title(path)),
    Job::RenameAll(_) => "Not all of it renamed".into(),
    Job::NewFolder { .. } => "No new folder".into(),
    Job::NewFile { .. } => "No new file".into(),
    Job::Open(p) | Job::OpenWith(p) | Job::Reveal(p) | Job::Terminal(p) => {
      format!("{} not opened", title(p))
    }
    Job::Keep { paths, .. } => format!("{} not on the clipboard", describe(paths)),
    Job::Paste(_) => "Not pasted".into(),
    Job::Undo(_) => "Not all of it undone".into(),
    Job::Properties(p) => format!("No properties of {}", describe(p)),
    Job::Offers { .. } | Job::Facts(_) => "Not done".into(),
  }
}

impl Render for Explorer {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let drawing = Instant::now();
    match self.wish.take() {
      Some(Wish::Rename) => self.rename(window, cx),
      Some(Wish::Address) => self.edit_address(window, cx),
      Some(Wish::Settle) => {
        self.finish_rename(true, window, cx);
        if self.close_address(cx) {
          window.focus(&self.focus, cx);
        }
      }
      Some(Wish::Names(keep)) => self.finish_all(keep, window, cx),
      Some(Wish::Choose(act)) => look::choose(self, act, window, cx),
      Some(Wish::CloseTab) => self.close_tab(self.tabs.at, window, cx),
      None => {}
    }
    if !cx.has_active_drag() {
      self.aim = None;
    }
    if self.asked.is_open() && !self.focus.is_focused(window) {
      // Its keys are not for a text field.
      window.focus(&self.focus, cx);
    }
    if self.titled != self.path {
      window.set_window_title(&format!("{} - {}", self.window_title(), crate::TITLE));
      self.titled.clone_from(&self.path);
    }
    self.note_session(window, cx);
    self.m.begin_frame();
    self.place_list();
    self.show_expected();
    let t = self.theme;
    let (base, on_page) = t.over_mica();
    let tab_bar = self.tab_bar(window, cx);
    let toolbar = self.toolbar(window, cx);
    let sidebar = self.sidebar(cx);
    let page = self.page(window, cx);
    let footer = self.footer(cx);
    let menus = look::menus(self, &t, window, cx);
    let question = look::question(self, &t, crate::tabs::BAR, cx);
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
      .on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Back),
        cx.listener(|this, _, _, cx| this.go_back(cx)),
      )
      .on_mouse_down(
        MouseButton::Navigate(NavigationDirection::Forward),
        cx.listener(|this, _, _, cx| this.go_forward(cx)),
      )
      .on_drag_move(cx.listener(Self::drag_moved))
      .on_drag_move(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, _, _| this.aim = None))
      .child(lithe::any_press(cx, |this, e, cx| {
        this.pressed(e.position, cx);
      }))
      .child(lithe::press_guard(cx))
      .child(self.sweep_input(cx))
      .child(self.grab_input(cx))
      .child(self.tab_input(cx))
      .child(div().size_0().track_focus(&self.focus))
      .child(tab_bar)
      .child(toolbar)
      .child(
        div().flex_1().min_h_0().flex().child(sidebar).child(
          div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded_tl(px(10.))
            .overflow_hidden()
            .bg(on_page)
            .child(div().relative().flex_1().min_h_0().child(page))
            .child(footer),
        ),
      )
      .children(menus)
      .children(question);
    self.m.end_frame(window);
    if self.trace {
      eprintln!(
        "frame {:.2} ms at {} ms",
        drawing.elapsed().as_secs_f32() * 1e3,
        self.born.elapsed().as_millis()
      );
    }
    if matches!(self.state, State::Ready)
      && let Some(began) = self.began.take()
    {
      eprintln!("first full frame after {} ms", began.elapsed().as_millis());
    }
    root
  }
}

/// A listener that runs `act` on the view.
pub fn on_press(
  cx: &Context<Explorer>,
  act: impl Fn(&mut Explorer, &mut Context<Explorer>) + 'static,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
  cx.listener(move |this, _, _, cx| act(this, cx))
}
