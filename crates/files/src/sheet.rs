//! The properties of files and folders, in a window of their own. What is
//! changed here is changed at once: there is no OK to press. What Windows
//! alone can do (who may open it, earlier versions) is one click away.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use files_core::about::{self, Basics, Disk, Learned, Tally, Trait};
use files_core::format::{exact, size as short};
use files_core::helper::{Helpers, Running};
use files_core::job::{Fact, Job, Word};
use files_core::path::bad_name;
use files_core::sys;
use gpui::{
  AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, FocusHandle,
  Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
  Render, RenderImage, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
  Subscription, Task, Window, WindowControlArea, div, img, prelude::FluentBuilder as _, px, size,
};
use lithe::widgets::{CaptionStyle, ToggleStyle, caption_buttons, icon, toggle};
use lithe::{
  Host, Key, Motion, Pointer, Scrollbars, SpringCfg, TextField, TextFieldEvent, hp, interactive,
  layer, mix, press_scale, scroll_area,
};
use look::{FONT, Face, Theme, Tone, button};
use plugin::Plugin as _;

use crate::drag::{describe, title};

const BAR: f32 = 40.0;
const PICTURE: f32 = 56.0;
const LABEL: f32 = 112.0;
/// How long something said at the bottom stays.
const SAID: Duration = Duration::from_secs(6);
const COPIED: Duration = Duration::from_millis(1400);

/// What Explorer knows already, so that the window isn't empty at first.
#[derive(Clone, Default)]
pub struct Known {
  pub kind: SharedString,
  pub picture: Option<Arc<RenderImage>>,
}

pub struct Sheet {
  m: Motion,
  ptr: Pointer,
  bars: Scrollbars,
  scroll: ScrollHandle,
  theme: Theme,
  focus: FocusHandle,
  paths: Vec<PathBuf>,
  known: Known,
  basics: Option<Basics>,
  disk: Option<Disk>,
  tally: Option<(Tally, bool)>,
  facts: Vec<Fact>,
  helpers: Helpers,
  /// The helper that looks into the file.
  asking: Option<Running>,
  renaming: Option<(Entity<TextField>, Subscription)>,
  said: Option<(SharedString, Instant)>,
  copied: Option<(SharedString, Instant)>,
  /// What listens to those at work; it ends with the window.
  study: Task<()>,
  facing: Task<()>,
  work: Vec<Task<()>>,
  /// Windows was asked for another program: there may be one by the time the
  /// user is back here.
  choosing: bool,
  _look: Subscription,
  _back: Subscription,
}

impl Host for Sheet {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

impl Drop for Sheet {
  fn drop(&mut self) {
    if let Some(asking) = &self.asking {
      asking.give_up();
    }
  }
}

/// Opens the window, or brings the one there is for these to the front.
pub fn open(
  paths: Vec<PathBuf>,
  known: Known,
  helpers: Helpers,
  over: Bounds<Pixels>,
  cx: &mut App,
) -> Task<gpui::Result<gpui::AnyWindowHandle>> {
  for window in cx.windows() {
    if let Some(sheet) = window.downcast::<Sheet>() {
      let brought = sheet.update(cx, |this, window, _| {
        let same = this.paths == paths;
        if same {
          window.activate_window();
        }
        same
      });
      if brought.unwrap_or(false) {
        return Task::ready(Ok(window));
      }
    }
  }
  let name = format!("{} - Properties", describe(&paths));
  // Several of them don't hide each other.
  let others = cx.windows().into_iter();
  let others = others.filter(|w| w.downcast::<Sheet>().is_some()).count();
  let aside = px((others % 6) as f32 * 28.0);
  let middle = over.center() + gpui::point(aside, aside);
  let sheet = plugin::Sheet {
    title: name.into(),
    bounds: Bounds::centered_at(middle, size(px(420.), px(600.))),
    smallest: size(px(360.), px(380.)),
  };
  plugin::open_sheet(&crate::Explorer.about(), sheet, cx, move |window, cx| {
    cx.new(|cx| Sheet::new(paths, known, helpers, window, cx))
  })
}

/// "1.2 MB (1,234,567 bytes)".
fn in_full(bytes: u64) -> String {
  if bytes < 1024 {
    return format!(
      "{} {}",
      exact(bytes),
      if bytes == 1 { "byte" } else { "bytes" }
    );
  }
  format!("{} ({} bytes)", short(bytes), exact(bytes))
}

fn contains(tally: &Tally) -> String {
  let some = |n: u64, one: &str| match n {
    1 => format!("1 {one}"),
    n => format!("{} {one}s", exact(n)),
  };
  let mut out = format!(
    "{}, {}",
    some(tally.files, "file"),
    some(tally.folders, "folder")
  );
  if tally.closed > 0 {
    out = format!("{out}\n{} could not be read", some(tally.closed, "folder"));
  }
  out
}

/// A path may go on in the next line after each folder.
fn breakable(value: &str) -> String {
  value.replace('\\', "\\\u{200b}")
}

/// The facts under their headings, in the order they came.
fn grouped(facts: &[Fact]) -> Vec<(&str, Vec<&Fact>)> {
  let mut out: Vec<(&str, Vec<&Fact>)> = Vec::new();
  for fact in facts.iter().filter(|f| !f.group.is_empty()) {
    match out.iter_mut().find(|(g, _)| *g == fact.group) {
      Some((_, all)) => all.push(fact),
      None => out.push((&fact.group, vec![fact])),
    }
  }
  out
}

impl Sheet {
  fn new(
    paths: Vec<PathBuf>,
    known: Known,
    helpers: Helpers,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let mut m = Motion::new();
    m.set_reduced(lithe::platform::reduced_motion("FILES_REDUCED_MOTION"));
    let focus = cx.focus_handle();
    window.focus(&focus, cx);
    let mut new = Self {
      m,
      ptr: Pointer::default(),
      bars: Scrollbars::default(),
      scroll: ScrollHandle::new(),
      theme: Theme::of(window.appearance()),
      focus,
      paths,
      known,
      basics: None,
      disk: None,
      tally: None,
      facts: Vec::new(),
      helpers,
      asking: None,
      renaming: None,
      said: None,
      copied: None,
      study: Task::ready(()),
      facing: Task::ready(()),
      work: Vec::new(),
      choosing: false,
      _back: cx.observe_window_activation(window, |this, window, cx| {
        if window.is_window_active() && std::mem::take(&mut this.choosing) {
          this.ask(cx);
        }
      }),
      _look: cx.observe_window_appearance(window, |this, window, cx| {
        this.theme = Theme::of(window.appearance());
        cx.notify();
      }),
    };
    new.look(cx);
    new.ask(cx);
    new
  }

  fn one(&self) -> Option<&Path> {
    match self.paths.as_slice() {
      [one] => Some(one),
      _ => None,
    }
  }

  fn is_disk(&self) -> bool {
    self.one().is_some_and(about::is_root)
  }

  fn look(&mut self, cx: &Context<Self>) {
    let found = about::study(self.paths.clone());
    self.study = cx.spawn(async move |this, cx| {
      while let Ok(now) = found.recv().await {
        let heard = this.update(cx, |this, cx| {
          match now {
            Learned::Basics(b) => this.basics = Some(b),
            Learned::Disk(d) => this.disk = Some(d),
            Learned::Tally(t, all) => this.tally = Some((t, all)),
          }
          cx.notify();
        });
        if heard.is_err() {
          return;
        }
      }
    });
  }

  /// Has a helper look into the file.
  fn ask(&mut self, cx: &Context<Self>) {
    if let Some(before) = self.asking.take() {
      before.give_up();
    }
    let Some(path) = self.one().map(Path::to_path_buf) else {
      return;
    };
    let (running, words) = self.helpers.start(Job::Facts(path));
    self.asking = Some(running);
    self.facing = cx.spawn(async move |this, cx| {
      let mut first = true;
      while let Ok(word) = words.recv().await {
        let heard = this.update(cx, |this, cx| {
          match word {
            Word::Fact(fact) => {
              // What was known stays until there is something in its place.
              if std::mem::take(&mut first) {
                this.facts.clear();
              }
              this.facts.push(fact);
            }
            Word::Picture(side, bgra) => {
              this.known.picture = look::picture(icons::Icon { side, bgra });
            }
            // Without it the window just says less.
            Word::Done | Word::Failed(_) => this.asking = None,
            _ => {}
          }
          cx.notify();
        });
        if heard.is_err() {
          return;
        }
      }
    });
  }

  fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
    self.said = Some((text.into(), Instant::now() + SAID));
    self.later(SAID, cx);
    cx.notify();
  }

  /// Draws again once something has been there for long enough.
  fn later(&mut self, after: Duration, cx: &Context<Self>) {
    self.work.push(cx.spawn(async move |this, cx| {
      let soon = Duration::from_millis(20);
      cx.background_executor().timer(after + soon).await;
      // The window may be gone.
      let _ = this.update(cx, |_, cx| cx.notify());
    }));
  }

  /// Switches something, shows it at once, and then what it really is.
  fn mark(&mut self, what: Trait, on: bool, cx: &mut Context<Self>) {
    if let Some(basics) = &mut self.basics {
      match what {
        Trait::ReadOnly => basics.read_only = Some(on),
        Trait::Hidden => basics.hidden = Some(on),
      }
    }
    self.change(move |paths| about::mark(paths, what, on), cx);
  }

  fn change(
    &mut self,
    act: impl FnOnce(&[PathBuf]) -> Result<(), String> + Send + 'static,
    cx: &mut Context<Self>,
  ) {
    let paths = self.paths.clone();
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
      let done = act(&paths);
      // The window may be gone; the change is made.
      let _ = tx.send_blocking((done, about::basics(&paths)));
    });
    self.work.push(cx.spawn(async move |this, cx| {
      let Ok((done, basics)) = rx.recv().await else {
        return;
      };
      let _ = this.update(cx, |this, cx| {
        this.basics = Some(basics);
        if let Err(why) = done {
          this.say(format!("Not changed: {why}"), cx);
        }
        cx.notify();
      });
    }));
    cx.notify();
  }

  /// Has a helper do something; `after` is done when it went well.
  fn job(
    &mut self,
    job: Job,
    after: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    cx: &Context<Self>,
  ) {
    let (_, words) = self.helpers.start(job);
    self.work.push(cx.spawn(async move |this, cx| {
      let mut last = None;
      while let Ok(word) = words.recv().await {
        last = Some(word);
      }
      let _ = this.update(cx, |this, cx| {
        if let Some(Word::Failed(why)) = last {
          this.say(why, cx);
        } else {
          after(this, cx);
        }
        cx.notify();
      });
    }));
  }

  fn copy(&mut self, key: &SharedString, value: &str, cx: &mut Context<Self>) {
    cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
    self.copied = Some((key.clone(), Instant::now() + COPIED));
    self.later(COPIED, cx);
    cx.notify();
  }

  fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
    let Some(name) = self.one().filter(|p| !about::is_root(p)).map(title) else {
      return;
    };
    if self.renaming.is_some() {
      return;
    }
    let folder = self.basics.as_ref().is_some_and(|b| b.folders);
    // The extension stays unless it is chosen on purpose.
    let stem = Path::new(&name).file_stem().filter(|_| !folder);
    let stem = stem.map_or(name.len(), |s| s.to_string_lossy().len());
    let style = self.theme.search();
    let field = cx.new(|cx| TextField::new(style, window, cx));
    field.update(cx, |f, cx| {
      f.set_text(&name, cx);
      f.select_range(0..stem, cx);
    });
    let handle = field.read(cx).focus_handle(cx);
    window.focus(&handle, cx);
    let sub = cx.subscribe_in(&field, window, |this, _, e: &TextFieldEvent, window, cx| {
      if matches!(e, TextFieldEvent::Submitted) {
        this.settle(true, window, cx);
      }
    });
    self.renaming = Some((field, sub));
    cx.notify();
  }

  fn settle(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
    let Some((field, _)) = self.renaming.take() else {
      return;
    };
    window.focus(&self.focus, cx);
    cx.notify();
    let name = field.read(cx).text().trim().to_string();
    self.call(&name, keep, cx);
  }

  fn call(&mut self, name: &str, keep: bool, cx: &mut Context<Self>) {
    let Some(path) = self.one().map(Path::to_path_buf) else {
      return;
    };
    if !keep || title(&path) == name {
      return;
    }
    if let Some(why) = bad_name(name) {
      return self.say(why, cx);
    }
    let to = path.with_file_name(name);
    let job = Job::Rename {
      path,
      name: name.into(),
    };
    self.job(
      job,
      move |this, cx| {
        // It may have been called off, or got another name for being taken.
        let there = cx.background_spawn(async move {
          let found = std::fs::symlink_metadata(&to).is_ok();
          found.then_some(to)
        });
        this.work.push(cx.spawn(async move |this, cx| {
          let Some(to) = there.await else { return };
          let _ = this.update(cx, |this, cx| {
            this.paths = vec![to];
            this.look(cx);
            this.ask(cx);
            cx.notify();
          });
        }));
      },
      cx,
    );
  }

  fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    match e.keystroke.key.as_str() {
      "escape" if self.renaming.is_some() => self.settle(false, window, cx),
      "escape" => window.remove_window(),
      "f2" => self.rename(window, cx),
      _ => {}
    }
  }

  /// Scripted steps, to check the window without a mouse.
  pub fn demo(&mut self, step: &str, window: &mut Window, cx: &mut Context<Self>) {
    let (name, arg) = step.split_once(' ').unwrap_or((step, ""));
    match name {
      "rename" => self.rename(window, cx),
      "call" => {
        self.renaming = None;
        self.call(arg, true, cx);
      }
      "readonly" => self.mark(Trait::ReadOnly, arg == "on", cx),
      "hidden" => self.mark(Trait::Hidden, arg == "on", cx),
      "unblock" => self.change(about::unblock, cx),
      "scroll" => self.bars.fling("sheet", arg.parse().unwrap_or(300.0)),
      "program" => self.program(cx),
      "light" => self.theme = Theme::of(gpui::WindowAppearance::Light),
      "close" => window.remove_window(),
      _ => eprintln!("no such step: {step}"),
    }
    cx.notify();
  }

  /// Windows' question which program to open it with. "Always" in it is the
  /// one way Windows has to change that for good.
  fn program(&mut self, cx: &Context<Self>) {
    if let Some(path) = self.one().map(Path::to_path_buf) {
      self.choosing = true;
      self.job(Job::OpenWith(path), |_, _| {}, cx);
    }
  }

  fn alone(&self, label: &str) -> Option<String> {
    let fact = self
      .facts
      .iter()
      .find(|f| f.group.is_empty() && f.label == label);
    fact.map(|f| f.value.clone())
  }
}

/// The parts of the window.
impl Sheet {
  /// What it is called, with its picture.
  fn head(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let mut kind: Vec<String> = Vec::new();
    if self.is_disk() {
      kind.push("Disk".into());
      if let Some(d) = self.disk.as_ref().filter(|d| !d.system.is_empty()) {
        kind.push(d.system.clone());
      }
    } else if self.one().is_some() && !self.known.kind.is_empty() {
      kind.push(self.known.kind.to_string());
    }
    if let Some((tally, _)) = self.tally {
      kind.push(short(tally.size));
    }
    let name = match (&self.disk, self.one()) {
      (Some(d), Some(one)) if !d.label.is_empty() => format!("{} ({})", d.label, title(one)),
      _ => describe(&self.paths),
    };
    let may = self.one().is_some() && !self.is_disk();
    let called = if let Some((field, _)) = &self.renaming {
      div()
        .h(px(30.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(t.page)
        .border_1()
        .border_color(t.accent)
        .child(div().flex_1().min_w_0().child(field.clone()))
        .into_any_element()
    } else {
      let (hover, press) = hp(self, "name");
      let words = div()
        .min_w_0()
        .line_clamp(2)
        .text_size(px(16.))
        .line_height(px(21.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(name);
      let pen =
        layer(icon("rename", 15.0, mix(t.faint, t.text, hover))).scale(press_scale(press, 0.1));
      let row = div()
        .id("name")
        .flex()
        .items_center()
        .gap(px(8.))
        .child(words)
        .when(may, |d| d.child(div().flex_none().child(pen)));
      if may {
        let rename = cx.listener(|this, _: &gpui::ClickEvent, window, cx| this.rename(window, cx));
        interactive("name", row, cx)
          .on_click(rename)
          .into_any_element()
      } else {
        row.into_any_element()
      }
    };
    let picture = match &self.known.picture {
      Some(p) => img(p.clone()).size(px(PICTURE)).into_any_element(),
      None => icon(
        if self.is_disk() { "disk" } else { "copy" },
        PICTURE * 0.6,
        t.dim,
      )
      .into_any_element(),
    };
    div()
      .flex_none()
      .px(px(20.))
      .pb(px(16.))
      .flex()
      .items_center()
      .gap(px(14.))
      .child(
        div()
          .flex_none()
          .size(px(PICTURE))
          .flex()
          .items_center()
          .justify_center()
          .child(picture),
      )
      .child(
        div()
          .flex_1()
          .min_w_0()
          .flex()
          .flex_col()
          .gap(px(3.))
          .child(called)
          .child(div().truncate().text_color(t.dim).child(kind.join(" · "))),
      )
      .into_any_element()
  }

  /// One thing known. A click takes it along.
  fn row(
    &mut self,
    key: &str,
    label: &str,
    value: String,
    then: Option<AnyElement>,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let key: SharedString = format!("row:{key}").into();
    let (hover, _) = hp(self, &key);
    let now = Instant::now();
    let copied = self
      .copied
      .as_ref()
      .is_some_and(|(k, until)| *k == key && *until > now);
    let said = self.m.spring(
      Key::new(&key).join(".copied"),
      f32::from(u8::from(copied)),
      SpringCfg::SNAPPY,
    );
    let sign = div()
      .relative()
      .flex_none()
      .w(px(16.))
      .h(px(18.))
      .flex()
      .items_center()
      .child(layer(icon("copy", 14.0, t.dim)).opacity(hover * (1.0 - said)))
      .child(
        layer(
          div()
            .absolute()
            .right_0()
            .top_0()
            .w(px(50.))
            .text_right()
            .text_color(t.accent)
            .child("Copied"),
        )
        .opacity(said)
        .offset((1.0 - said) * 4.0, 0.0),
      );
    let id = key.clone();
    let words = div()
      .flex_1()
      .min_w_0()
      .opacity(1.0 - 0.75 * if then.is_none() { 0.0 } else { said })
      .child(breakable(&value));
    let row = div()
      .id(key.clone())
      .px(px(12.))
      .py(px(6.))
      .flex()
      .items_start()
      .gap(px(8.))
      .line_height(px(18.))
      .bg(t.hover.opacity(hover))
      .child(
        div()
          .flex_none()
          .w(px(LABEL))
          .text_color(t.dim)
          .child(label.to_string()),
      )
      .child(words)
      .child(sign)
      .children(then)
      .on_click(cx.listener(move |this, _, _, cx| this.copy(&id, &value, cx)));
    interactive(&key, row, cx).into_any_element()
  }

  fn switch(
    &mut self,
    what: Trait,
    (key, label, hint): (&'static str, &'static str, &'static str),
    now: Option<bool>,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let (hover, _) = hp(self, key);
    let style = ToggleStyle {
      off: t.faint.opacity(0.5),
      on: t.accent,
      knob: gpui::white(),
      knob_shadow: vec![look::shadow(t.shadow, 0.2)],
    };
    let on = now == Some(true);
    let knob = toggle(self, key, on, style);
    let hint = if now.is_none() {
      "Some of them are"
    } else {
      hint
    };
    let row = div()
      .id(key)
      .px(px(12.))
      .py(px(7.))
      .flex()
      .items_center()
      .gap(px(8.))
      .line_height(px(18.))
      .bg(t.hover.opacity(hover))
      .child(div().flex_none().w(px(LABEL)).child(label))
      .child(div().flex_1().min_w_0().text_color(t.dim).child(hint))
      .child(knob)
      .on_click(cx.listener(move |this, _, _, cx| this.mark(what, !on, cx)));
    interactive(key, row, cx).into_any_element()
  }

  /// Rows that belong together. They come in one after the other.
  fn group(
    &mut self,
    at: usize,
    name: &str,
    heading: Option<&str>,
    rows: Vec<AnyElement>,
  ) -> AnyElement {
    let t = self.theme;
    let wait = 0.03 * at.min(5) as f32;
    let key = Key::new("group:").join(name);
    let there = self.m.delayed_from(key, 0.0, 1.0, SpringCfg::DEFAULT, wait);
    let heading = heading.map(|h| {
      div()
        .px(px(12.))
        .pb(px(6.))
        .text_color(t.dim)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(h.to_string())
    });
    let body = div()
      .rounded(px(10.))
      .overflow_hidden()
      .bg(t.field)
      .py(px(4.))
      .flex()
      .flex_col()
      .children(rows);
    layer(div().pb(px(12.)).children(heading).child(body))
      .opacity(there.clamp(0.0, 1.0))
      .offset(0.0, (1.0 - there) * 8.0)
      .into_any_element()
  }

  fn space(&mut self, disk: &Disk, cx: &Context<Self>) -> Vec<AnyElement> {
    let t = self.theme;
    let used = disk.total.saturating_sub(disk.free);
    let part = used as f32 / disk.total.max(1) as f32;
    let full = self.m.spring_from("used", 0.0, part, SpringCfg::DEFAULT);
    let color = if part > 0.9 { t.danger } else { t.accent };
    let bar = div()
      .mx(px(12.))
      .my(px(10.))
      .h(px(8.))
      .rounded_full()
      .overflow_hidden()
      .bg(t.line)
      .child(
        div()
          .h_full()
          .w(gpui::relative(full.clamp(0.0, 1.0)))
          .rounded_full()
          .bg(color),
      );
    vec![
      bar.into_any_element(),
      self.row("used", "Used", in_full(used), None, cx),
      self.row("free", "Free", in_full(disk.free), None, cx),
      self.row("total", "Capacity", in_full(disk.total), None, cx),
    ]
  }

  fn content(&mut self, cx: &Context<Self>) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if let Some(disk) = self.disk.clone() {
      let rows = self.space(&disk, cx);
      out.push(self.group(0, "space", None, rows));
    }
    let Some(basics) = self.basics.clone() else {
      return out;
    };
    if let Some(why) = basics.gone {
      let row = self.row("gone", "Not there", why, None, cx);
      out.push(self.group(0, "gone", None, vec![row]));
      return out;
    }
    if self.is_disk() {
      return out;
    }
    let rows = self.what(&basics, cx);
    out.push(self.group(0, "what", None, rows));
    if basics.blocked {
      let row = self.blocked(cx);
      out.push(self.group(1, "blocked", None, vec![row]));
    }
    let mut rows = Vec::new();
    let dates = [
      ("Created", basics.created),
      ("Modified", basics.modified),
      ("Opened", basics.opened),
    ];
    for (label, when) in dates {
      if let Some(when) = when {
        rows.push(self.row(label, label, sys::when(when), None, cx));
      }
    }
    if !rows.is_empty() {
      out.push(self.group(1, "dates", None, rows));
    }
    let mut rows = Vec::new();
    if !basics.folders {
      let words = ("readonly", "Read-only", "Programs can't change it");
      rows.push(self.switch(Trait::ReadOnly, words, basics.read_only, cx));
    }
    let words = ("hidden", "Hidden", "Only seen with “Show hidden files”");
    rows.push(self.switch(Trait::Hidden, words, basics.hidden, cx));
    out.push(self.group(2, "marks", None, rows));
    let facts = std::mem::take(&mut self.facts);
    for (i, (group, all)) in grouped(&facts).into_iter().enumerate() {
      let mut rows = Vec::new();
      for fact in all {
        let key = format!("{group}:{}", fact.label);
        rows.push(self.row(&key, &fact.label, fact.value.clone(), None, cx));
      }
      out.push(self.group(i, group, Some(group), rows));
    }
    self.facts = facts;
    out
  }

  fn what(&mut self, basics: &Basics, cx: &Context<Self>) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    let within = self.paths.first().and_then(|p| p.parent());
    if let Some(within) = within.map(|p| p.display().to_string()) {
      rows.push(self.row("where", "Location", within, None, cx));
    }
    if let Some(to) = self.alone("target") {
      rows.push(self.row("target", "Leads to", to, None, cx));
    }
    if let Some(with) = self.alone("opens with") {
      let change = Face {
        glyph: None,
        label: "Open with…",
        tone: Tone::Quiet,
        enabled: true,
      };
      let t = self.theme;
      let change = button(self, &t, "program", change, cx, |this, cx| this.program(cx));
      let change = div().flex_none().my(px(-6.)).child(change);
      rows.push(self.row(
        "with",
        "Opens with",
        with,
        Some(change.into_any_element()),
        cx,
      ));
    }
    let Some((tally, all)) = self.tally else {
      return rows;
    };
    let so_far = |s: String| if all { s } else { format!("{s}…") };
    rows.push(self.row("size", "Size", so_far(in_full(tally.size)), None, cx));
    rows.push(self.row("disk", "On disk", so_far(in_full(tally.on_disk)), None, cx));
    if basics.folders || self.paths.len() > 1 {
      let within = so_far(contains(&tally));
      rows.push(self.row("contains", "Contains", within, None, cx));
    }
    rows
  }

  fn blocked(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let face = Face {
      glyph: None,
      label: "Unblock",
      tone: Tone::Quiet,
      enabled: true,
    };
    let go = button(self, &t, "unblock", face, cx, |this, cx| {
      this.change(about::unblock, cx);
    });
    let words = "It came from the internet, so Windows may warn about it or refuse to open it.";
    div()
      .px(px(12.))
      .py(px(8.))
      .flex()
      .items_center()
      .gap(px(12.))
      .line_height(px(18.))
      .child(div().flex_1().min_w_0().child(words))
      .child(go)
      .into_any_element()
  }

  fn foot(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let now = Instant::now();
    let said = self.said.as_ref().filter(|(_, until)| *until > now);
    let words = said.map_or("Security, sharing, earlier versions".into(), |s| {
      s.0.clone()
    });
    let color = if said.is_some() { t.text } else { t.dim };
    let face = Face {
      glyph: Some("window"),
      label: "More in Windows",
      tone: Tone::Quiet,
      enabled: true,
    };
    let more = button(self, &t, "more", face, cx, |this, cx| {
      let paths = this.paths.clone();
      this.job(Job::Properties(paths), |_, _| {}, cx);
    });
    div()
      .flex_none()
      .px(px(16.))
      .py(px(10.))
      .border_t_1()
      .border_color(t.line)
      .flex()
      .items_center()
      .gap(px(12.))
      .child(
        div()
          .flex_1()
          .min_w_0()
          .line_clamp(2)
          .text_color(color)
          .child(words),
      )
      .child(more)
      .into_any_element()
  }
}

impl Render for Sheet {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let t = self.theme;
    let (base, on_page) = t.over_mica();
    window.set_window_title(&format!("{} - Properties", describe(&self.paths)));
    let captions = cfg!(target_os = "windows").then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
    let head = self.head(cx);
    let content = self.content(cx);
    let foot = self.foot(cx);
    let content = div()
      .p(px(16.))
      .pb(px(4.))
      .flex()
      .flex_col()
      .children(content);
    let (handle, bars, style) = (self.scroll.clone(), self.bars.clone(), t.bars());
    let content = scroll_area(self, "sheet", &handle, &bars, &style, cx, content);
    let root = div()
      .id("sheet-root")
      .relative()
      .size_full()
      .flex()
      .flex_col()
      .bg(base)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .on_key_down(cx.listener(Self::key))
      .child(lithe::press_guard(cx))
      .child(div().size_0().track_focus(&self.focus))
      .child(
        div()
          .relative()
          .flex_none()
          .h(px(BAR))
          .child(
            div()
              .absolute()
              .inset_0()
              .window_control_area(WindowControlArea::Drag),
          )
          .child(
            div()
              .absolute()
              .left(px(20.))
              .top(px(12.))
              .line_height(px(16.))
              .text_color(t.dim)
              .child("Properties"),
          )
          .children(captions),
      )
      .child(head)
      .child(
        div()
          .flex_1()
          .min_h_0()
          .flex()
          .flex_col()
          .bg(on_page)
          .child(div().relative().flex_1().min_h_0().child(content))
          .child(foot),
      );
    self.m.end_frame(window);
    root
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn sizes_are_said_both_ways() {
    assert_eq!(in_full(1), "1 byte");
    assert_eq!(in_full(512), "512 bytes");
    assert_eq!(in_full(5 << 20), "5.0 MB (5,242,880 bytes)");
  }

  #[test]
  fn what_could_not_be_read_is_said() {
    let mut tally = Tally {
      files: 1,
      folders: 1200,
      ..Tally::default()
    };
    assert_eq!(contains(&tally), "1 file, 1,200 folders");
    tally.closed = 2;
    assert!(contains(&tally).ends_with("2 folders could not be read"));
  }

  #[test]
  fn facts_keep_the_order_of_their_headings() {
    let fact = |group: &str, label: &str| Fact {
      group: group.into(),
      label: label.into(),
      value: "x".into(),
    };
    let all = [
      fact("", "target"),
      fact("Image", "Width"),
      fact("Camera", "Maker"),
      fact("Image", "Height"),
    ];
    let groups = grouped(&all);
    let names: Vec<_> = groups.iter().map(|(g, f)| (*g, f.len())).collect();
    assert_eq!(names, [("Image", 2), ("Camera", 1)]);
  }
}
