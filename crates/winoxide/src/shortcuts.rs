//! The window with every shortcut of Winoxide's that works from anywhere. What
//! is chosen counts at once.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use async_channel::Sender;
use gpui::{
  App as Gpui, AppContext as _, Bounds, Context, Div, Entity, InteractiveElement as _, IntoElement,
  Keystroke, OperatingSystem, ParentElement as _, Render, Styled as _, Subscription, Task,
  WeakEntity, Window, WindowControlArea, div, px, size,
};
use keys::Judged;
use lithe::widgets::{CaptionStyle, caption_buttons};
use lithe::{Host, Motion, Pointer, Shortcut, ShortcutEvent, ShortcutField, Verdict};
use look::{FONT, Theme};
use plugin::{About, Keys, Opening, Windows};

use crate::apps::{App, Doors};
use crate::shell::Shell;

const NAME: &str = "Shortcuts";
const WIDE: f32 = 500.0;
const BAR: f32 = 40.0;
const HEAD: f32 = 36.0;
const ROW: f32 = 38.0;
/// What a field says while it listens goes below it, also below the last.
const BELOW: f32 = 64.0;

/// Opens it with the shortcuts as they are.
pub fn open(
  found: Vec<(App, bool, Keys)>,
  doors: Arc<Doors>,
  shell: WeakEntity<Shell>,
  cx: &mut Gpui,
) -> Opening {
  let groups = (0..found.len()).filter(|i| heads(&found, *i)).count();
  let tall = BAR + groups as f32 * HEAD + found.len() as f32 * ROW + BELOW;
  let size = size(px(WIDE), px(tall));
  let about = About {
    windows: Windows {
      title: NAME,
      taskbar: "Winoxide.Shortcuts",
      ..Windows::default()
    },
    ..About::background("shortcuts", NAME, 1)
  };
  let sheet = plugin::Sheet {
    title: NAME.into(),
    bounds: Bounds::centered(None, size, cx),
    smallest: size,
  };
  plugin::open_sheet(&about, sheet, cx, move |window, cx| {
    let view = cx.new(|cx| Shortcuts::new(found, doors, shell, window, cx));
    if let Ok(script) = std::env::var("SHORTCUTS_DEMO") {
      lithe::script::run(view.downgrade(), &script, cx, Shortcuts::demo);
    }
    view
  })
}

/// Whether a plugin's shortcuts begin with this one.
fn heads(found: &[(App, bool, Keys)], i: usize) -> bool {
  i == 0 || found[i - 1].0 != found[i].0
}

struct Row {
  app: App,
  on: bool,
  id: &'static str,
  label: String,
  field: Entity<ShortcutField>,
}

/// What each is now, and what it is for: no two may be the same, whether
/// their plugins run or not.
type Chosen = Rc<RefCell<Vec<(Shortcut, String)>>>;

type Save = (App, &'static str, Shortcut);

/// Remembers them one after the other, in the order they were chosen.
fn saving(doors: Arc<Doors>, shell: WeakEntity<Shell>, cx: &Gpui) -> Sender<Save> {
  let (tx, rx) = async_channel::unbounded::<Save>();
  cx.spawn(async move |cx| {
    while let Ok((app, id, now)) = rx.recv().await {
      let doors = doors.clone();
      let done = cx.background_spawn(async move { doors.assign(app, id, &now) });
      if let Err(why) = done.await {
        let title = "The shortcut is not remembered";
        shell.update(cx, |s, _| s.say(title, &why)).ok();
      }
    }
  })
  .detach();
  tx
}

struct Shortcuts {
  m: Motion,
  ptr: Pointer,
  theme: Theme,
  rows: Vec<Row>,
  chosen: Chosen,
  /// What was chosen, to be remembered.
  saves: Sender<Save>,
  _hears: Task<()>,
  _kept: Vec<Subscription>,
}

impl Host for Shortcuts {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }
  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

/// What is to be said about a shortcut that is to be the `i`th.
fn verdict(app: App, i: usize, keys: &Keys, chosen: &Chosen, to: &Shortcut) -> Verdict {
  let all = chosen.borrow();
  let mut others = all.iter().enumerate().filter(|(n, _)| *n != i);
  if !to.is_empty()
    && let Some((_, (_, what))) = others.find(|(_, (other, _))| other == to)
  {
    return Verdict::Refuse(format!("Already used for: {what}").into());
  }
  match keys::judge(app.id(), to) {
    Judged::Unknown => Verdict::Refuse("This key can't be taken from anywhere".into()),
    Judged::Never => Verdict::Refuse("Windows never lets go of this one".into()),
    Judged::Taken(what) => Verdict::Refuse(format!("Already used for: {what}").into()),
    _ if !(keys.is_free)(to) => Verdict::Refuse("Windows or another program has it".into()),
    // What it had from the start is no news.
    Judged::Windows if *to == keys.usual => Verdict::Take,
    Judged::Windows => Verdict::Confirm("This is Windows' own: it stops working".into()),
    Judged::Alone => Verdict::Confirm("Every other app loses this key".into()),
    Judged::Fine => Verdict::Take,
  }
}

impl Shortcuts {
  fn new(
    found: Vec<(App, bool, Keys)>,
    doors: Arc<Doors>,
    shell: WeakEntity<Shell>,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Self {
    let theme = Theme::of(window.appearance());
    let reduced = lithe::platform::reduced_motion("WINOXIDE_REDUCED_MOTION");
    let mut m = Motion::new();
    m.set_reduced(reduced);
    let chosen = found.iter().map(|(.., k)| (k.now.clone(), k.label.clone()));
    let chosen: Chosen = Rc::new(RefCell::new(chosen.collect()));
    let mut kept = Vec::new();
    let mut rows = Vec::new();
    for (i, (app, on, keys)) in found.into_iter().enumerate() {
      let (id, label) = (keys.id, keys.label.clone());
      let all = chosen.clone();
      let field = cx.new(|cx| {
        let mut field = ShortcutField::new(keys.now.clone(), theme.shortcut(), window, cx)
          .default_value(keys.usual.clone())
          .check(move |to| verdict(app, i, &keys, &all, to));
        field.set_reduced(reduced);
        field
      });
      kept.push(cx.subscribe(&field, move |this, _, event, _| match event {
        ShortcutEvent::Recording(on) => keys::listen(*on),
        ShortcutEvent::Changed(now) => this.assign(i, now),
      }));
      rows.push(Row {
        app,
        on,
        id,
        label,
        field,
      });
    }
    kept.push(
      cx.observe_window_appearance(window, |this: &mut Self, window, cx| {
        this.theme = Theme::of(window.appearance());
        let style = this.theme.shortcut();
        for row in &this.rows {
          row.field.update(cx, |f, cx| f.set_style(style.clone(), cx));
        }
        cx.notify();
      }),
    );
    Self {
      m,
      ptr: Pointer::default(),
      theme,
      rows,
      chosen,
      saves: saving(doors, shell, cx),
      _hears: Self::hears(cx),
      _kept: kept,
    }
  }

  /// Windows gives Print Screen and its neighbors to no window: a plugin that
  /// hears the whole keyboard passes them on.
  fn hears(cx: &mut Context<Self>) -> Task<()> {
    let (tx, rx) = async_channel::unbounded();
    keys::hear(Some(Box::new(move |key| {
      let _ = tx.try_send(key.clone());
    })));
    cx.spawn(async move |this, cx| {
      while let Ok(key) = rx.recv().await {
        if this.update(cx, |this, cx| this.feed(&key, cx)).is_err() {
          return;
        }
      }
    })
  }

  /// To the field that listens, if one does.
  fn feed(&self, key: &Keystroke, cx: &mut Context<Self>) {
    for row in &self.rows {
      row.field.update(cx, |field, cx| field.feed(key, cx));
    }
  }

  fn assign(&self, i: usize, now: &Shortcut) {
    let Some(row) = self.rows.get(i) else { return };
    if let Some((was, _)) = self.chosen.borrow_mut().get_mut(i) {
      *was = now.clone();
    }
    // Heard until the window is gone, and what is left after that too.
    let _ = self.saves.try_send((row.app, row.id, now.clone()));
  }

  /// One step of a development script
  /// (`SHORTCUTS_DEMO="1:listen 0; 2:press f9"`).
  fn demo(&mut self, step: &str, cx: &mut Context<Self>) {
    let (name, arg) = step.split_once(' ').unwrap_or((step, ""));
    if name == "listen" {
      let row = arg.parse().ok().and_then(|i: usize| self.rows.get(i));
      if let Some(row) = row {
        row.field.update(cx, ShortcutField::start);
      }
    } else if let Ok(key) = Keystroke::parse_with_os(arg, OperatingSystem::Windows) {
      self.feed(&key, cx);
    }
  }

  fn bar(&mut self, window: &Window, cx: &Context<Self>) -> Div {
    let t = self.theme;
    let captions = cfg!(target_os = "windows").then(|| {
      let style = CaptionStyle {
        fg: t.dim,
        fg_hover: t.text,
        hover: t.hover,
        close: t.danger,
      };
      caption_buttons(self, style, window, cx)
    });
    let title = div().absolute().left(px(20.)).top(px(12.));
    let held = div().absolute().inset_0();
    div()
      .relative()
      .flex_none()
      .h(px(BAR))
      .child(held.window_control_area(WindowControlArea::Drag))
      .child(title.line_height(px(16.)).text_color(t.dim).child(NAME))
      .children(captions)
  }
}

impl Drop for Shortcuts {
  fn drop(&mut self) {
    keys::hear(None);
    // Whatever listened is gone with the window.
    if keys::is_listening() {
      keys::listen(false);
    }
  }
}

impl Render for Shortcuts {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let t = self.theme;
    let (base, on_page) = t.over_mica();
    let bar = self.bar(window, cx);
    let mut page = div().flex_1().flex().flex_col().px(px(20.)).bg(on_page);
    let mut before = None;
    for row in &self.rows {
      if before != Some(row.app) {
        before = Some(row.app);
        let off = (!row.on).then(|| div().child("Work once it is switched on"));
        let head = div()
          .flex_none()
          .h(px(HEAD))
          .pb(px(6.))
          .flex()
          .items_end()
          .justify_between()
          .text_size(px(12.))
          .line_height(px(16.))
          .text_color(t.dim);
        page = page.child(head.child(row.app.label()).children(off));
      }
      let field = div().flex_none().w(px(210.)).child(row.field.clone());
      page = page.child(
        div()
          .flex_none()
          .h(px(ROW))
          .flex()
          .items_center()
          .justify_between()
          .gap(px(16.))
          .child(row.label.clone())
          .child(field),
      );
    }
    let root = div()
      .id("shortcuts")
      .size_full()
      .flex()
      .flex_col()
      .bg(base)
      .text_color(t.text)
      .font_family(FONT)
      .text_size(px(13.))
      .child(lithe::press_guard(cx))
      .child(bar)
      .child(page);
    self.m.end_frame(window);
    root
  }
}
