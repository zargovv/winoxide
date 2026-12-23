//! The way to a plugin, for those outside it. Nothing here waits for the
//! plugin's thread.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use async_channel::{Receiver, Sender};
use gpui::{Bounds, Point};
use lithe::Shortcut;

use crate::pulse::Pulse;
use crate::{About, Control, Keys, Kind, Plugin, Value, host};

/// What a plugin can have from Winoxide, on any thread.
pub trait Home: Send + Sync {
  /// A quiet notification.
  fn say(&self, title: &str, body: &str);
  /// Where Winoxide's icon is, in physical pixels of the screen.
  fn icon(&self) -> Option<Bounds<f32>>;
  /// Opens Winoxide's menu over something that is there and stays as it is,
  /// in physical pixels of the screen.
  fn menu(&self, at: Point<f32>);
  /// Opens an app of Winoxide's, or one more window of it.
  fn open(&self, app: &str, another: bool);
  /// Shows a folder in our Explorer, or a file in it.
  fn show(&self, at: At);
  /// Opens a photo or a video in our viewer.
  fn view(&self, file: &Path);
  /// Puts videos and sound on the editor's timeline.
  fn edit(&self, files: &[PathBuf]) {
    let _ = files;
  }
  /// Ends all of Winoxide, if nothing would be lost.
  fn quit(&self) {}
  /// Has our Explorer choose files. Without one, the question is dropped
  /// and its answer never comes.
  fn pick(&self, picking: crate::pick::Picking) {
    drop(picking);
  }
}

/// A place for an app that shows folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct At {
  pub folder: PathBuf,
  /// What is to be selected there.
  pub pick: Option<OsString>,
}

impl At {
  #[must_use]
  pub fn folder(folder: impl Into<PathBuf>) -> Self {
    Self {
      folder: folder.into(),
      pick: None,
    }
  }

  /// Where a file is. None if the path doesn't say.
  #[must_use]
  pub fn file(path: &Path) -> Option<Self> {
    let within = path.parent().filter(|p| !p.as_os_str().is_empty())?;
    Some(Self {
      folder: within.into(),
      pick: path.file_name().map(Into::into),
    })
  }
}

/// What an app is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
  /// What to show, for an app that shows folders.
  pub at: Option<At>,
  /// A window more, even if one is open.
  pub another: bool,
}

/// What reaches a plugin's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Order {
  Window(Ask),
  Set(&'static str, Value),
  /// To be answered, as a sign of life.
  Ping,
  /// A background plugin is switched on, or off.
  Start,
  Stop,
}

/// What a plugin's thread and those outside both know.
#[derive(Clone, Default)]
pub(crate) struct Shared {
  pub windows: Arc<AtomicUsize>,
  /// A background plugin runs.
  pub on: Arc<AtomicBool>,
  pub pulse: Pulse,
}

impl Shared {
  fn clear(&self) {
    self.windows.store(0, Ordering::SeqCst);
    self.on.store(false, Ordering::SeqCst);
    self.pulse.answer();
  }
}

struct Thread {
  orders: Sender<Order>,
  /// What this thread and the plugin share. A thread after it has its own:
  /// one that is ending can't speak for the next.
  shared: Shared,
  ended: Option<JoinHandle<()>>,
}

/// The way to a plugin. It costs nothing until the plugin is needed.
pub struct Door {
  plugin: &'static dyn Plugin,
  home: Arc<dyn Home>,
  thread: Mutex<Option<Thread>>,
}

impl Door {
  #[must_use]
  pub fn new(plugin: &'static dyn Plugin, home: Arc<dyn Home>) -> Self {
    Self {
      plugin,
      home,
      thread: Mutex::default(),
    }
  }

  #[must_use]
  pub fn about(&self) -> About {
    self.plugin.about()
  }

  fn thread(&self) -> MutexGuard<'_, Option<Thread>> {
    self.thread.lock().unwrap_or_else(PoisonError::into_inner)
  }

  /// Whether it has a window, or runs in the background.
  #[must_use]
  pub fn is_at_work(&self) -> bool {
    self.thread().as_ref().is_some_and(|t| {
      t.shared.windows.load(Ordering::SeqCst) > 0 || t.shared.on.load(Ordering::SeqCst)
    })
  }

  /// Asks it for a sign of life; [`is_stuck`](Self::is_stuck) tells later.
  pub fn ping(&self) {
    let at_work = self.is_at_work();
    if let Some(t) = &*self.thread()
      && at_work
      && t.shared.pulse.ask()
      && t.orders.try_send(Order::Ping).is_err()
    {
      t.shared.pulse.answer();
    }
  }

  /// Whether it owes an answer for too long.
  #[must_use]
  pub fn is_stuck(&self) -> bool {
    let thread = self.thread();
    thread.as_ref().is_some_and(|t| t.shared.pulse.is_stuck())
  }

  /// What there is to set. May wait for the disk.
  #[must_use]
  pub fn controls(&self) -> Vec<Control> {
    self.plugin.controls()
  }

  /// The user did something with a control. May wait for the disk.
  ///
  /// # Errors
  /// In words for the user, if it can't be kept.
  pub fn set(&self, control: &'static str, value: Value) -> Result<(), String> {
    self.plugin.set(control, value)?;
    if let Some(t) = &*self.thread() {
      // Not running, it finds the new value when it starts.
      let _ = t.orders.try_send(Order::Set(control, value));
    }
    Ok(())
  }

  /// Its shortcuts that work from anywhere. May wait for the disk.
  #[must_use]
  pub fn keys(&self) -> Vec<Keys> {
    self.plugin.keys()
  }

  /// The user chose a shortcut. May wait for the disk.
  ///
  /// # Errors
  /// In words for the user, if it can't be kept.
  pub fn assign(&self, keys: &'static str, to: &Shortcut) -> Result<(), String> {
    self.plugin.assign(keys, to)?;
    if let Some(t) = &*self.thread() {
      let _ = t.orders.try_send(Order::Set(keys, Value::Done));
    }
    Ok(())
  }

  /// Asks an app for a window. Returns at once.
  ///
  /// # Errors
  /// If the app has no thread yet and gets none.
  pub fn ask(&self, ask: Ask) -> std::io::Result<()> {
    self.order(Order::Window(ask), |orders, more, shared, before| {
      let home = self.home.clone();
      self.spawn(move |plugin| {
        join(before);
        host::serve(plugin, &orders, &host::More::new(more, home), &shared);
      })
    })?;
    // It will tell whether it was heard.
    self.ping();
    Ok(())
  }

  /// Starts a background plugin, or has it stop.
  ///
  /// # Errors
  /// If it gets no thread.
  pub fn switch(&self, on: bool) -> std::io::Result<()> {
    if on == self.is_at_work() || self.about().kind != Kind::Background {
      return Ok(());
    }
    if !on {
      if let Some(t) = &*self.thread() {
        let _ = t.orders.try_send(Order::Stop);
        t.shared.on.store(false, Ordering::SeqCst);
      }
      return Ok(());
    }
    // One run after the other, on a thread that stays: two at once would
    // fight over the same keys or places.
    self.order(Order::Start, |orders, _, shared, before| {
      let home = self.home.clone();
      self.spawn(move |plugin| {
        join(before);
        attend(plugin, &orders, &shared, &home);
      })
    })?;
    if let Some(t) = &*self.thread() {
      t.shared.on.store(true, Ordering::SeqCst);
    }
    // It will tell whether it got going.
    self.ping();
    Ok(())
  }

  fn spawn(
    &self,
    life: impl FnOnce(&'static dyn Plugin) + Send + 'static,
  ) -> std::io::Result<JoinHandle<()>> {
    let plugin = self.plugin;
    std::thread::Builder::new()
      .name(plugin.about().id.into())
      .spawn(move || life(plugin))
  }

  /// Sends an order to the thread. If there is none, or it died, `start`
  /// makes one that will hear it.
  fn order(
    &self,
    order: Order,
    start: impl FnOnce(
      Receiver<Order>,
      Sender<Order>,
      Shared,
      Option<JoinHandle<()>>,
    ) -> std::io::Result<JoinHandle<()>>,
  ) -> std::io::Result<()> {
    let mut thread = self.thread();
    let order = match &*thread {
      Some(t) => match t.orders.try_send(order) {
        Ok(()) => return Ok(()),
        Err(e) => e.into_inner(),
      },
      None => order,
    };
    let (tx, rx) = async_channel::unbounded();
    // The receiver is still here: it can't be refused.
    let _ = tx.try_send(order);
    let before = thread.as_mut().and_then(|t| t.ended.take());
    let shared = Shared::default();
    let ended = start(rx, tx.clone(), shared.clone(), before)?;
    *thread = Some(Thread {
      orders: tx,
      shared,
      ended: Some(ended),
    });
    Ok(())
  }
}

fn join(before: Option<JoinHandle<()>>) {
  if let Some(before) = before {
    // Whether it ended well is not our concern.
    let _ = before.join();
  }
}

/// A thread that ends, or dies, leaves nothing running.
pub(crate) struct Gone<'a>(pub &'a Shared);

impl Drop for Gone<'_> {
  fn drop(&mut self) {
    self.0.clear();
  }
}

/// A background plugin's thread, for as long as Winoxide runs.
fn attend(
  plugin: &'static dyn Plugin,
  orders: &Receiver<Order>,
  shared: &Shared,
  home: &Arc<dyn Home>,
) {
  let _gone = Gone(shared);
  while let Ok(order) = orders.recv_blocking() {
    match order {
      Order::Start => {
        let run = Run {
          name: plugin.about().name,
          told: Arc::default(),
          why: Arc::default(),
          shared,
          home,
        };
        plugin.run(Link {
          orders: orders.clone(),
          pulse: shared.pulse.clone(),
          told: run.told.clone(),
          why: run.why.clone(),
          home: home.clone(),
        });
      }
      Order::Ping => shared.pulse.answer(),
      // It finds the new value when it starts.
      Order::Set(..) | Order::Stop | Order::Window(_) => {}
    }
  }
}

/// One run of a background plugin. Its end is told if nobody asked for it.
struct Run<'a> {
  name: &'static str,
  told: Arc<AtomicBool>,
  why: Arc<Mutex<Option<String>>>,
  shared: &'a Shared,
  home: &'a Arc<dyn Home>,
}

impl Drop for Run<'_> {
  fn drop(&mut self) {
    if !self.told.load(Ordering::SeqCst) {
      self.shared.on.store(false, Ordering::SeqCst);
      let why = self.why.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some(why) = &*why {
        return self.home.say(&format!("{} is off", self.name), why);
      }
      let title = format!("{} stopped unexpectedly", self.name);
      self
        .home
        .say(&title, "Turn it on again in Winoxide's menu.");
    }
  }
}

/// A background plugin's end of the line.
pub struct Link {
  orders: Receiver<Order>,
  pulse: Pulse,
  /// It was told to stop.
  told: Arc<AtomicBool>,
  why: Arc<Mutex<Option<String>>>,
  home: Arc<dyn Home>,
}

impl Link {
  #[must_use]
  pub fn home(&self) -> Arc<dyn Home> {
    self.home.clone()
  }

  /// Says why the plugin can't go on, in words for the user. It ends itself
  /// next.
  pub fn give_up(&self, why: &str) {
    *self.why.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.into());
  }

  /// The next control the user touched. `None` says to stop, soon: the next
  /// run waits for this one to end.
  ///
  /// It is also what answers for the plugin, so it is to be awaited all the
  /// time, on the thread the plugin was given.
  pub async fn next(&self) -> Option<(&'static str, Value)> {
    loop {
      match self.orders.recv().await {
        Ok(Order::Set(control, value)) => return Some((control, value)),
        Ok(Order::Ping) => self.pulse.answer(),
        Ok(Order::Window(_) | Order::Start) => {}
        Ok(Order::Stop) | Err(_) => {
          self.told.store(true, Ordering::SeqCst);
          return None;
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use std::time::{Duration, Instant};

  use super::*;

  struct Nothing;
  impl Plugin for Nothing {
    fn about(&self) -> About {
      About::background("nothing", "Nothing", 1)
    }
  }

  /// Counts what it was told, and stops when told to.
  struct Counting(AtomicUsize, AtomicBool);
  impl Plugin for Counting {
    fn about(&self) -> About {
      About::background("counting", "Counting", 1)
    }
    fn run(&self, link: Link) {
      assert!(!self.1.swap(true, Ordering::SeqCst), "two at once");
      while let Some((control, value)) = gpui::block_on(link.next()) {
        assert_eq!(value, Value::Done);
        if control == "end" {
          break;
        }
        self.0.fetch_add(1, Ordering::SeqCst);
      }
      std::thread::sleep(Duration::from_millis(30));
      self.1.store(false, Ordering::SeqCst);
    }
  }

  #[derive(Default)]
  struct Quiet(AtomicUsize);
  impl Home for Quiet {
    fn say(&self, _: &str, _: &str) {
      self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn icon(&self) -> Option<Bounds<f32>> {
      None
    }
    fn menu(&self, _: Point<f32>) {}
    fn open(&self, _: &str, _: bool) {}
    fn show(&self, _: At) {}
    fn view(&self, _: &Path) {}
  }

  fn until(what: impl Fn() -> bool) {
    let began = Instant::now();
    while !what() {
      assert!(began.elapsed() < Duration::from_secs(5), "never happened");
      std::thread::sleep(Duration::from_millis(1));
    }
  }

  #[test]
  fn a_file_is_shown_in_its_folder() {
    let at = At::file(Path::new("/a b/c.txt")).expect("it has a folder");
    assert_eq!(at.folder, Path::new("/a b"));
    assert_eq!(at.pick, Some("c.txt".into()));
    assert_eq!(At::file(Path::new("c.txt")), None);
    assert_eq!(At::file(Path::new("/")), None);
  }

  #[test]
  fn an_app_that_died_is_started_again() {
    let door = Door::new(&Nothing, Arc::new(Quiet::default()));
    let window = |another| Order::Window(Ask { at: None, another });
    let idle = || Ok(std::thread::spawn(|| ()));
    let mut first = None;
    door
      .order(window(false), |rx, _, shared, _| {
        shared.windows.store(1, Ordering::SeqCst);
        first = Some(rx);
        idle()
      })
      .expect("started");
    // Alive, it is only told.
    door
      .order(window(true), |_, _, _, _| unreachable!("started twice"))
      .expect("told");
    let rx = first.take().expect("the first thread's end");
    assert_eq!(rx.try_recv(), Ok(window(false)));
    assert_eq!(rx.try_recv(), Ok(window(true)));
    assert!(door.is_at_work());
    drop(rx);
    let mut again = None;
    door
      .order(window(true), |rx, _, _, _| {
        again = Some(rx.try_recv());
        idle()
      })
      .expect("started again");
    assert_eq!(
      again,
      Some(Ok(window(true))),
      "what it was asked isn't lost"
    );
    assert!(!door.is_at_work(), "its windows went with it");
  }

  #[test]
  fn a_background_plugin_runs_while_it_is_on() {
    static IT: Counting = Counting(AtomicUsize::new(0), AtomicBool::new(false));
    let home = Arc::new(Quiet::default());
    let door = Door::new(&IT, home.clone());
    let told = || IT.0.load(Ordering::SeqCst);
    door.set("act", Value::Done).expect("kept");
    assert!(!door.is_at_work(), "a control doesn't start it");
    door.switch(true).expect("started");
    door.set("act", Value::Done).expect("kept");
    until(|| told() == 1);
    // Off and on at once: the next run waits for the last to end.
    door.switch(false).expect("stopped");
    assert!(!door.is_at_work());
    door.switch(true).expect("started again");
    door.set("act", Value::Done).expect("kept");
    until(|| told() == 2);
    assert!(door.is_at_work(), "the first run's end isn't the second's");
    door.ping();
    until(|| !door.is_stuck());
    assert_eq!(home.0.load(Ordering::SeqCst), 0, "it ended when told to");
    door.set("end", Value::Done).expect("kept");
    until(|| !door.is_at_work());
    assert_eq!(home.0.load(Ordering::SeqCst), 1, "it ended by itself");
  }
}
