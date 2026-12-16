//! Shutter's panels: the pictures taken last, and its settings. Winoxide's
//! menu leads to them. A panel grows out of the pointer, as the menu did, and
//! folds back into it once the user turns to something else. Its window covers
//! the monitor, see-through, and takes input only over the panel.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gpui::{
  AnyElement, AppContext, Bounds, Context, Entity, FocusHandle, Hsla, InteractiveElement,
  IntoElement, KeyDownEvent, MouseButton, ParentElement, PathPromptOptions, Pixels, Render,
  RenderImage, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity,
  Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, img, point,
  prelude::FluentBuilder, px, size,
};
use lithe::{
  Anchors, Expansion, Host, Motion, Pointer, Scrollbars, Shortcut, ShortcutEvent, ShortcutField,
  ShortcutLabels, ShortcutStyle, SpringCfg, Verdict, hp, interactive, lerp_bounds, mix,
  press_scale,
};
use shutter_core::settings::{After, Folder, Format, Keep, Language, Shortcuts};
use shutter_core::{Pt, roll};

use crate::app::Shutter;
use crate::platform::{self, Monitor};
use crate::shot::render_image;
use crate::theme::{self, Theme, darkroom, float_shadow};

/// A panel never comes closer than this to the monitor's edge.
const EDGE: f32 = 4.0;
/// The square at the pointer a panel grows out of.
const SEED: f32 = 16.0;
const PAD: f32 = 14.0;
const RADIUS: f32 = 8.0;
/// Room around a panel for its shadow (the window is cut to what is drawn).
const SHADOW_ROOM: f32 = 40.0;
const THUMB: (f32, f32) = (116.0, 76.0);
const GAP: f32 = 6.0;
const ACROSS: usize = 3;
/// How many pictures are shown.
const RECENT: usize = 12;
const SETTINGS_W: f32 = 320.0;
/// How long a picture says that it was copied.
const SAID: Duration = Duration::from_millis(1400);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
  Pictures,
  Settings,
}

impl Page {
  fn width(self) -> f32 {
    match self {
      Self::Pictures => ACROSS as f32 * (THUMB.0 + GAP) - GAP + 2.0 * PAD,
      Self::Settings => SETTINGS_W,
    }
  }

  /// Its content's height, until that is measured.
  fn guess(self) -> f32 {
    match self {
      Self::Pictures => 160.0,
      Self::Settings => 640.0,
    }
  }
}

struct Thumb {
  path: PathBuf,
  modified: SystemTime,
  /// None while it is being made small.
  image: Option<Arc<RenderImage>>,
}

pub struct Panel {
  app: WeakEntity<Shutter>,
  monitor: Monitor,
  m: Motion,
  ptr: Pointer,
  anchors: Anchors,
  focus: FocusHandle,
  /// Where it opens from (the pointer), window px.
  from: (f32, f32),
  open: bool,
  page: Page,
  /// The window takes input only over what it shows.
  region: lithe::platform::InputRegion,
  scroll: ScrollHandle,
  bars: Scrollbars,
  thumbs: Vec<Thumb>,
  /// All pictures in the folder. None until it was looked through.
  taken: Option<usize>,
  looking: Option<Task<()>>,
  /// The picture clicked last, and whether it was copied.
  copied: Option<(PathBuf, bool)>,
  saying: Option<Task<()>>,
  kept: Vec<gpui::Subscription>,
  /// Tells of presses outside it.
  _elsewhere: lithe::platform::elsewhere::Elsewhere,
  /// Settings: a field per shortcut from anywhere (`Shortcuts`' order).
  keys: Vec<Entity<ShortcutField>>,
  /// What they hold, for refusing one another's.
  assigned: Rc<RefCell<[Shortcut; 3]>>,
  /// The language and theme the fields were last styled in.
  keys_look: Option<(crate::i18n::Lang, Hsla)>,
}

impl Host for Panel {
  fn motion(&mut self) -> &mut Motion {
    &mut self.m
  }

  fn pointer(&mut self) -> &mut Pointer {
    &mut self.ptr
  }
}

/// Opens a panel at `at` (capture space), or closes it if it is open.
pub fn toggle(app: &mut Shutter, page: Page, at: Pt, cx: &mut Context<Shutter>) {
  if let Some(h) = app.panel
    && h.read(cx).is_ok_and(|p| p.open && p.page == page)
  {
    close(app, cx);
    return;
  }
  let monitors = platform::monitors();
  let Some(monitor) = monitors
    .iter()
    .find(|m| m.rect.contains(at))
    .or_else(|| monitors.iter().find(|m| m.primary))
    .cloned()
  else {
    return;
  };
  // Made again when the monitor differs (the window covers one monitor).
  if let Some(h) = app.panel
    && h.read(cx).is_ok_and(|p| {
      p.monitor.rect != monitor.rect || (p.monitor.scale - monitor.scale).abs() > 0.001
    })
  {
    h.update(cx, |_, window, _| window.remove_window()).ok();
    app.panel = None;
  }
  if app.panel.is_none() {
    // Opening (windows open asynchronously): it shows once it is there.
    if app.panel_opening {
      return;
    }
    app.panel_opening = true;
    let made = make_window(&monitor, &app.settings.shortcuts, cx);
    cx.spawn(async move |this, cx| {
      let made = made.await.ok();
      this
        .update(cx, |app, cx| {
          app.panel_opening = false;
          app.panel = made;
          if made.is_some() {
            show(app, page, at, cx);
          }
        })
        .ok();
    })
    .detach();
    return;
  }
  show(app, page, at, cx);
}

/// Opens the panel's window (there is one) at `at`.
fn show(app: &mut Shutter, page: Page, at: Pt, cx: &mut Context<Shutter>) {
  let Some(h) = app.panel else { return };
  let dir = app.folder();
  let reduced = lithe::platform::reduced_motion("SHUTTER_REDUCED_MOTION");
  h.update(cx, |p, _, cx| {
    let (s, r) = (p.monitor.scale, p.monitor.rect);
    p.from = ((at.x - r.x) / s, (at.y - r.y) / s);
    p.open = true;
    p.page = page;
    // It grows here, whatever is still folding away elsewhere.
    p.m.forget("open");
    p.m.forget("height");
    p.m.set_reduced(reduced);
    p.ptr = Pointer::default();
    p.scroll = ScrollHandle::new();
    p.copied = None;
    if page == Page::Pictures {
      p.look_through(dir, cx);
    }
    cx.notify();
  })
  .ok();
  // Placed from a task, outside this update (see `platform::place_overlay`).
  cx.spawn(async move |_, cx| {
    let Some((win, rect)) = h
      .update(cx, |m, w, _| {
        platform::window_id(w).map(|id| (id, m.monitor.rect))
      })
      .ok()
      .flatten()
    else {
      return;
    };
    platform::place_overlay(win, rect);
    h.update(cx, |m, window, cx| {
      platform::focus(window);
      window.focus(&m.focus, cx);
    })
    .ok();
  })
  .detach();
}

/// The panel's window: transparent, covering the monitor, hidden.
fn make_window(
  monitor: &Monitor,
  shortcuts: &Shortcuts,
  cx: &mut Context<Shutter>,
) -> gpui::Task<gpui::Result<gpui::WindowHandle<Panel>>> {
  let me = cx.entity().downgrade();
  let values = [&shortcuts.frame, &shortcuts.screen, &shortcuts.again].map(|s| Shortcut::parse(s));
  let defaults = {
    let d = Shortcuts::default();
    [d.frame, d.screen, d.again].map(|s| Shortcut::parse(&s))
  };
  let mon = monitor.clone();
  let bounds = Bounds::new(
    point(
      px(monitor.rect.x / monitor.scale),
      px(monitor.rect.y / monitor.scale),
    ),
    size(
      px(monitor.rect.w / monitor.scale),
      px(monitor.rect.h / monitor.scale),
    ),
  );
  let options = WindowOptions {
    window_bounds: Some(WindowBounds::Windowed(bounds)),
    titlebar: None,
    focus: false,
    show: false,
    kind: WindowKind::PopUp,
    is_movable: false,
    is_resizable: false,
    is_minimizable: false,
    display_id: cx.displays().get(monitor.index).map(|d| d.id()),
    window_background: WindowBackgroundAppearance::Transparent,
    app_id: Some("Shutter".into()),
    // Its motion runs at full rate while it isn't the active window too
    // (closing as it loses activation).
    inactive_frame_interval: None,
    ..WindowOptions::default()
  };
  cx.open_window(options, move |window, cx| {
    let assigned = Rc::new(RefCell::new(values.clone()));
    let keys: Vec<Entity<ShortcutField>> = (0..3)
      .map(|i| {
        let check = verdict(i, Rc::clone(&assigned));
        let value = values.get(i).cloned().unwrap_or_default();
        let default = defaults.get(i).cloned().unwrap_or_default();
        cx.new(|cx| {
          ShortcutField::new(value, key_style(&darkroom()), window, cx)
            .default_value(default)
            .check(check)
        })
      })
      .collect();
    let panel = cx.new(|cx| Panel {
      app: me,
      monitor: mon,
      m: Motion::new(),
      ptr: Pointer::default(),
      anchors: Anchors::default(),
      focus: cx.focus_handle(),
      from: (0.0, 0.0),
      open: false,
      page: Page::Pictures,
      region: lithe::platform::InputRegion::default(),
      scroll: ScrollHandle::new(),
      bars: Scrollbars::default(),
      thumbs: Vec::new(),
      taken: None,
      looking: None,
      copied: None,
      saying: None,
      kept: Vec::new(),
      _elsewhere: lithe::platform::elsewhere::Elsewhere::listen(window, cx, Panel::dismiss),
      keys: keys.clone(),
      assigned,
      keys_look: None,
    });
    panel.update(cx, |p, cx| {
      for (i, field) in keys.iter().enumerate() {
        p.kept
          .push(cx.subscribe(field, move |p, _, ev, cx| p.shortcut_event(i, ev, cx)));
      }
      p.kept
        .push(cx.observe_window_activation(window, |p, window, cx| {
          if !window.is_window_active() {
            p.dismiss(cx);
          }
        }));
    });
    panel
  })
}

/// Closes the panel.
pub fn close(app: &mut Shutter, cx: &mut Context<Shutter>) {
  if let Some(h) = app.panel {
    h.update(cx, |p, _, cx| p.dismiss(cx)).ok();
  }
}

impl Panel {
  /// Keys for a shortcut field (development scripts).
  pub fn demo_shortcut(&mut self, arg: &str, cx: &mut Context<Self>) {
    let mut words = arg.split_whitespace();
    let Some(field) = words
      .next()
      .and_then(|i| i.parse::<usize>().ok())
      .and_then(|i| self.keys.get(i))
    else {
      return;
    };
    let keys: Vec<&str> = words.collect();
    field.update(cx, |f, cx| {
      if keys.is_empty() {
        f.start(cx);
      }
      for key in keys {
        if let Ok(k) = gpui::Keystroke::parse_with_os(key, cx.platform_info().os) {
          f.feed(&k, cx);
        }
      }
    });
  }

  fn dismiss(&mut self, cx: &mut Context<Self>) {
    if !self.open {
      return;
    }
    self.open = false;
    cx.notify();
    // Hidden once it has folded away (see `render`); this is the fallback
    // when no frame comes.
    cx.spawn(async move |this, cx| {
      cx.background_executor()
        .timer(Duration::from_millis(1200))
        .await;
      this
        .update(cx, |m, cx| {
          if !m.open {
            // Drawn empty by now; hide it.
            Self::hide_soon(cx);
          }
        })
        .ok();
    })
    .detach();
  }

  fn hide_soon(cx: &mut Context<Self>) {
    let weak = cx.entity().downgrade();
    cx.defer(move |cx| {
      let Some(view) = weak.upgrade() else { return };
      let handle = cx.windows().into_iter().find_map(|w| {
        w.downcast::<Panel>()
          .filter(|h| h.entity(cx).ok().as_ref() == Some(&view))
      });
      if let Some(h) = handle {
        h.update(cx, |m, window, _| {
          if !m.open {
            platform::hide(window);
          }
        })
        .ok();
      }
    });
  }

  /// Finds the recent pictures and makes them small, one after another.
  fn look_through(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
    let found = cx.background_spawn(async move { roll::recent(&dir, usize::MAX) });
    self.looking = Some(cx.spawn(async move |this, cx| {
      let found = found.await;
      let Ok(missing) = this.update(cx, |p, cx| p.take(found, cx)) else {
        return;
      };
      for path in missing {
        let file = path.clone();
        let small = cx.background_spawn(async move {
          let whole = image::open(&file).ok()?;
          Some(whole.thumbnail(232, 152).to_rgba8())
        });
        let small = small.await;
        let told = this.update(cx, |p, cx| {
          match small {
            Some(small) => {
              if let Some(t) = p.thumbs.iter_mut().find(|t| t.path == path) {
                t.image = Some(render_image(&small));
              }
            }
            None => p.thumbs.retain(|t| t.path != path),
          }
          cx.notify();
        });
        if told.is_err() {
          return;
        }
      }
    }));
  }

  /// Shows these pictures, with what is already there of them. Which are
  /// still to be made small.
  fn take(&mut self, mut found: Vec<roll::Shot>, cx: &mut Context<Self>) -> Vec<PathBuf> {
    self.taken = Some(found.len());
    found.truncate(RECENT);
    let mut old = std::mem::take(&mut self.thumbs);
    for shot in found {
      let known = old
        .iter()
        .position(|t| t.path == shot.path && t.modified == shot.modified);
      self.thumbs.push(match known {
        Some(i) => old.swap_remove(i),
        None => Thumb {
          path: shot.path,
          modified: shot.modified,
          image: None,
        },
      });
    }
    for image in old.into_iter().filter_map(|t| t.image) {
      cx.drop_image(image, None);
    }
    cx.notify();
    let missing = self.thumbs.iter().filter(|t| t.image.is_none());
    missing.map(|t| t.path.clone()).collect()
  }

  /// Puts a picture on the clipboard and says so on it.
  fn copy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
    let file = path.clone();
    let done = cx.background_spawn(async move { copy_file(&file) });
    self.saying = Some(cx.spawn(async move |this, cx| {
      let done = done.await;
      if let Err(why) = &done {
        eprintln!("shutter: not copied: {why}");
      }
      let say = |said| {
        move |p: &mut Self, cx: &mut Context<Self>| {
          p.copied = said;
          cx.notify();
        }
      };
      this.update(cx, say(Some((path, done.is_ok())))).ok();
      cx.background_executor().timer(SAID).await;
      this.update(cx, say(None)).ok();
    }));
  }

  /// One choice out of a few (lithe's segmented control: its pill is made
  /// to stand apart from the track, whatever the theme).
  fn seg(
    &mut self,
    key: &str,
    options: &[&str],
    chosen: usize,
    t: &Theme,
    cx: &mut Context<Self>,
    pick: impl Fn(&mut Shutter, usize, &mut Context<Shutter>) + 'static,
  ) -> AnyElement {
    let style = lithe::SegmentedStyle {
      behind: Hsla {
        a: 1.0,
        ..t.surface
      },
      track: t.hover,
      indicator: t.raised,
      indicator_shadow: float_shadow(0.3),
      text: t.text_dim,
      text_selected: t.text,
      width: SETTINGS_W - 2.0 * PAD,
      height: 28.0,
      radius: 6.0,
      inset: 2.0,
      font_size: 12.0,
    };
    lithe::segmented(
      self,
      key,
      options,
      chosen,
      &style,
      cx,
      move |m: &mut Panel, i, cx| {
        if let Some(app) = m.app.upgrade() {
          app.update(cx, |a, cx| {
            pick(a, i, cx);
            a.settings_changed(cx);
          });
        }
      },
    )
  }

  fn switch(
    &mut self,
    key: &str,
    label: &str,
    on: bool,
    t: &Theme,
    cx: &mut Context<Self>,
    flip: impl Fn(&mut Shutter) + 'static,
  ) -> AnyElement {
    let style = lithe::widgets::ToggleStyle {
      off: t.hairline,
      on: t.accent,
      knob: gpui::white(),
      knob_shadow: float_shadow(0.4),
    };
    let (hover, _) = hp(self, key);
    let tg = lithe::widgets::toggle(self, key, on, style);
    let app = self.app.clone();
    let el = div()
      .id(SharedString::from(key.to_string()))
      .h(px(32.))
      .px(px(6.))
      .mx(px(-6.))
      .rounded(px(4.))
      .bg(Hsla {
        a: t.hover.a * hover,
        ..t.hover
      })
      .flex()
      .items_center()
      .justify_between()
      .child(
        div()
          .text_size(px(12.5))
          .text_color(t.text)
          .child(label.to_string()),
      )
      .child(tg)
      .on_click(move |_, _, cx| {
        if let Some(app) = app.upgrade() {
          app.update(cx, |a, cx| {
            flip(a);
            a.settings_changed(cx);
          });
        }
      });
    interactive(key, el, cx).into_any_element()
  }

  /// The shortcut fields in this theme and language (once per change).
  fn restyle_keys(&mut self, t: &Theme, cx: &mut Context<Self>) {
    let look = (crate::i18n::lang(), t.surface);
    if self.keys_look == Some(look) {
      return;
    }
    self.keys_look = Some(look);
    let tx = crate::i18n::tr();
    let labels = ShortcutLabels {
      empty: tx.no_shortcut.into(),
      prompt: tx.press_keys.into(),
      cancel: tx.cancel_shortcut.into(),
      clear: tx.no_shortcut.into(),
      reset: tx.default_shortcut.into(),
      confirm: tx.use_anyway.into(),
      decline: tx.pick_another.into(),
      ..ShortcutLabels::default()
    };
    for field in &self.keys {
      field.update(cx, |f, cx| {
        f.set_style(key_style(t), cx);
        f.set_labels(labels.clone(), cx);
      });
    }
  }

  fn shortcut_event(&mut self, i: usize, ev: &ShortcutEvent, cx: &mut Context<Self>) {
    match ev {
      ShortcutEvent::Recording(on) => platform::set_recording(*on),
      ShortcutEvent::Changed(s) => {
        if let Some(slot) = self.assigned.borrow_mut().get_mut(i) {
          *slot = s.clone();
        }
        let text = s.to_string();
        if let Some(app) = self.app.upgrade() {
          app.update(cx, |a, cx| {
            let k = &mut a.settings.shortcuts;
            match i {
              0 => k.frame = text,
              1 => k.screen = text,
              _ => k.again = text,
            }
            a.settings_changed(cx);
          });
        }
        cx.notify();
      }
    }
  }

  fn heading(text: &str, t: &Theme) -> AnyElement {
    div()
      .pt(px(8.))
      .pb(px(4.))
      .text_size(px(11.))
      .text_color(t.text_dim)
      .child(text.to_string())
      .into_any_element()
  }

  #[expect(
    clippy::too_many_lines,
    reason = "one view or one dispatch, built in order"
  )]
  fn settings(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let Some(app) = self.app.upgrade() else {
      return div().into_any_element();
    };
    let st = app.read(cx).settings.clone();
    let folder_path = app.read(cx).folder();
    let after = usize::from(st.after == After::Close);
    let folder = match st.folder {
      Folder::Pictures => 0,
      Folder::Temporary => 1,
      Folder::Custom(_) => 2,
    };
    let keep = match st.keep {
      Keep::Forever => 0,
      Keep::Days(d) if d >= 30 => 1,
      Keep::Days(d) if d >= 7 => 2,
      Keep::Days(_) => 3,
    };
    let format = usize::from(st.format == Format::Jpeg);
    let language = match st.language {
      Language::System => 0,
      Language::English => 1,
      Language::Russian => 2,
    };
    let tx = crate::i18n::tr();
    let mut col = div()
      .flex()
      .flex_col()
      .child(Self::title(tx.settings, String::new(), t));
    col = col.child(Self::heading(tx.after_taking, t));
    col = col.child(self.seg(
      "set.after",
      &[tx.keep_editing, tx.copy_and_close],
      after,
      t,
      cx,
      |a, i, _| {
        a.settings.after = if i == 1 { After::Close } else { After::Edit };
      },
    ));
    col = col.child(div().h(px(8.)));
    col = col.child(self.switch(
      "set.cursor",
      tx.pointer_in_pictures,
      st.cursor_in_shots,
      t,
      cx,
      |a| {
        a.settings.cursor_in_shots = !a.settings.cursor_in_shots;
      },
    ));
    col = col.child(self.switch("set.loupe", tx.loupe, st.loupe, t, cx, |a| {
      a.settings.loupe = !a.settings.loupe;
    }));
    col = col.child(self.switch(
      "set.snap",
      tx.snap_without_ctrl,
      st.snap_always,
      t,
      cx,
      |a| {
        a.settings.snap_always = !a.settings.snap_always;
      },
    ));
    col = col.child(Self::rule(t));
    col = col.child(Self::heading(tx.keep_in, t));
    col = col.child(self.seg(
      "set.folder",
      &[tx.folder_pictures, tx.folder_temporary, tx.folder_choose],
      folder,
      t,
      cx,
      |a, i, cx| match i {
        0 => a.settings.folder = Folder::Pictures,
        1 => a.settings.folder = Folder::Temporary,
        _ => pick_folder(cx),
      },
    ));
    col = col.child(
      div()
        .pt(px(4.))
        .text_size(px(11.))
        .text_color(t.text_dim)
        .truncate()
        .child(short(&folder_path)),
    );
    col = col.child(Self::heading(tx.forget_after, t));
    col = col.child(self.seg(
      "set.keep",
      &[tx.never, tx.days_30, tx.days_7, tx.day_1],
      keep,
      t,
      cx,
      |a, i, _| {
        a.settings.keep = match i {
          1 => Keep::Days(30),
          2 => Keep::Days(7),
          3 => Keep::Days(1),
          _ => Keep::Forever,
        };
      },
    ));
    col = col.child(Self::heading(tx.format, t));
    col = col.child(
      self.seg("set.format", &["PNG", "JPEG"], format, t, cx, |a, i, _| {
        a.settings.format = if i == 1 { Format::Jpeg } else { Format::Png };
      }),
    );
    col = col.child(Self::rule(t));
    col = col.child(Self::heading(tx.shortcuts, t));
    self.restyle_keys(t, cx);
    for (i, label) in [tx.frame_something, tx.take_screen, tx.same_area]
      .into_iter()
      .enumerate()
    {
      let Some(field) = self.keys.get(i) else {
        continue;
      };
      col = col.child(
        div()
          .h(px(34.))
          .flex()
          .items_center()
          .justify_between()
          .gap(px(10.))
          .child(
            div()
              .min_w_0()
              .truncate()
              .text_size(px(12.5))
              .text_color(t.text)
              .child(label),
          )
          .child(div().w(px(150.)).flex_none().child(field.clone())),
      );
    }
    col = col.child(Self::rule(t));
    // Each language by its own name: whoever can't read the current one
    // still finds theirs.
    col = col.child(Self::heading(tx.language, t));
    col = col.child(self.seg(
      "set.language",
      &[tx.language_system, "English", "Русский"],
      language,
      t,
      cx,
      |a, i, _| {
        a.settings.language = match i {
          1 => Language::English,
          2 => Language::Russian,
          _ => Language::System,
        };
      },
    ));
    col.into_any_element()
  }

  /// What the panel is, and whose: the mark is Shutter's.
  fn title(text: &str, aside: String, t: &Theme) -> AnyElement {
    div()
      .h(px(28.))
      .flex()
      .items_center()
      .gap(px(9.))
      .child(lithe::widgets::icon("aperture", 18.0, t.accent))
      .child(
        div()
          .flex_1()
          .text_size(px(13.))
          .font_weight(gpui::FontWeight::SEMIBOLD)
          .child(text.to_string()),
      )
      .child(div().text_size(px(11.)).text_color(t.text_dim).child(aside))
      .into_any_element()
  }

  fn rule(t: &Theme) -> AnyElement {
    div()
      .flex_none()
      .mt(px(12.))
      .mb(px(4.))
      .h(px(1.))
      .bg(t.hairline)
      .into_any_element()
  }

  fn pictures(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
    let tx = crate::i18n::tr();
    let app = self.app.upgrade();
    let keys = app.map(|a| a.read(cx).frame_keys()).unwrap_or_default();
    let count = self.taken.filter(|n| *n > 0).map(crate::i18n::pictures);
    let col = div()
      .flex()
      .flex_col()
      .child(Self::title(tx.recent, count.unwrap_or_default(), t));
    if self.thumbs.is_empty() {
      // Nothing is said before the folder was looked through.
      let empty = self.taken.map(|_| crate::i18n::roll_empty(&keys));
      return col
        .child(
          div()
            .h(px(THUMB.1))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .text_color(t.text_dim)
            .children(empty),
        )
        .into_any_element();
    }
    let thumbs: Vec<_> = self
      .thumbs
      .iter()
      .map(|t| (t.path.clone(), t.image.clone()))
      .collect();
    let mut grid = div().pt(px(6.)).flex().flex_wrap().gap(px(GAP));
    for (path, image) in thumbs {
      grid = grid.child(self.thumb(path, image, t, cx));
    }
    col
      .child(Self::heading(tx.roll_hint, t))
      .child(grid)
      .into_any_element()
  }

  fn thumb(
    &mut self,
    path: PathBuf,
    image: Option<Arc<RenderImage>>,
    t: &Theme,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let key = format!("thumb:{}", path.display());
    let (hover, press) = hp(self, &key);
    let there = f32::from(u8::from(image.is_some()));
    let there = self
      .m
      .spring(format!("{key}.there"), there, SpringCfg::DEFAULT);
    let said = self.copied.as_ref().filter(|(p, _)| *p == path);
    let word = said.map(|(_, done)| *done);
    let saying = f32::from(u8::from(word.is_some()));
    let saying = self
      .m
      .spring(format!("{key}.said"), saying, SpringCfg::SNAPPY);
    let tx = crate::i18n::tr();
    let word = match word {
      Some(false) => tx.not_copied,
      _ => tx.copied,
    };
    let shown = path.clone();
    let el = div()
      .id(SharedString::from(key.clone()))
      .relative()
      .w(px(THUMB.0))
      .h(px(THUMB.1))
      .rounded(px(6.))
      .overflow_hidden()
      .bg(t.hover)
      .border_1()
      .border_color(mix(t.hairline, t.accent, hover))
      .flex()
      .items_center()
      .justify_center()
      .children(image.map(|image| {
        lithe::layer(img(image).max_w(px(THUMB.0 - 2.)).max_h(px(THUMB.1 - 2.))).opacity(there)
      }))
      .when(saying > 0.01, |d| {
        d.child(
          div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::black().opacity(0.6 * saying))
            .text_size(px(12.))
            .text_color(gpui::white().opacity(saying))
            .child(word),
        )
      })
      .on_click(cx.listener(move |p, ev: &gpui::ClickEvent, _, cx| {
        if ev.click_count() >= 2 {
          platform::open(&path);
          p.dismiss(cx);
        } else {
          p.copy(path.clone(), cx);
        }
      }))
      .on_mouse_down(MouseButton::Right, move |_, _, _| platform::reveal(&shown));
    lithe::layer(interactive(&key, el, cx))
      .scale(press_scale(press, 0.04))
      .into_any_element()
  }
}

/// A folder's path with its middle left out if it is long: where it starts
/// and what it is called say the most.
fn short(path: &Path) -> String {
  const FITS: usize = 46;
  let whole = path.display().to_string();
  let parts: Vec<&str> = whole.split('\\').collect();
  if whole.chars().count() <= FITS || parts.len() < 4 {
    return whole;
  }
  let first = parts[0];
  let mut end = parts[parts.len() - 1].to_string();
  for part in parts[1..parts.len() - 1].iter().rev() {
    let longer = format!("{part}\\{end}");
    if first.chars().count() + 3 + longer.chars().count() > FITS {
      break;
    }
    end = longer;
  }
  format!("{first}\\…\\{end}")
}

/// Puts a saved picture on the clipboard.
fn copy_file(path: &Path) -> Result<(), String> {
  let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
  let image = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
  let rgba = image.to_rgba8();
  let is_png = path
    .extension()
    .is_some_and(|e| e.eq_ignore_ascii_case("png"));
  let png = if is_png {
    bytes
  } else {
    shutter_core::export::png(&rgba).unwrap_or_default()
  };
  // A scripted run leaves the user's clipboard alone.
  if platform::dev_run() {
    return Ok(());
  }
  platform::copy_image(&rgba, &png)
}

/// Asks for a folder for the pictures. It counts once it is chosen.
fn pick_folder(cx: &mut Context<Shutter>) {
  let picked = cx.prompt_for_paths(PathPromptOptions {
    files: false,
    directories: true,
    multiple: false,
    prompt: Some(crate::i18n::tr().folder_prompt.into()),
  });
  cx.spawn(async move |app, cx| {
    if let Ok(Ok(Some(paths))) = picked.await
      && let Some(folder) = paths.into_iter().next()
    {
      app
        .update(cx, |a, cx| {
          a.settings.folder = Folder::Custom(folder);
          a.settings_changed(cx);
        })
        .ok();
    }
  })
  .detach();
}

impl Render for Panel {
  fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    self.m.begin_frame();
    let look = look::Theme::of(window.appearance());
    let t = theme::panel(&look);
    let to = f32::from(u8::from(self.open));
    let open = self.m.spring_from("open", 0.0, to, SpringCfg::MORPH);
    let root = div()
      .size_full()
      .relative()
      .font_family(look::FONT)
      .text_color(t.text)
      .key_context("Panel")
      .child(div().size_0().track_focus(&self.focus));
    if open <= 0.002 && !self.open {
      // Folded away: hide the window.
      Self::hide_soon(cx);
      return root;
    }

    // Its content's height: measured, and followed as pictures turn up.
    let key = format!("content.{:?}", self.page);
    let whole = self.anchors.get(&key).map(|b| f32::from(b.size.height));
    let tallest = self.monitor.rect.h / self.monitor.scale - 2.0 * EDGE;
    let height = whole.unwrap_or(self.page.guess()).min(tallest);
    let height = if whole.is_some() && self.open {
      self
        .m
        .spring_from("height", height, height, SpringCfg::DEFAULT)
    } else {
      self.m.value("height").unwrap_or(height)
    };
    let s = self.monitor.scale;
    let screen = size(px(self.monitor.rect.w / s), px(self.monitor.rect.h / s));
    let placed = lithe::at_pointer(
      point(px(self.from.0), px(self.from.1)),
      size(px(self.page.width()), px(height)),
      Bounds::new(point(px(0.), px(0.)), screen),
      EDGE,
    );
    let content = match self.page {
      Page::Pictures => self.pictures(&t, cx),
      Page::Settings => self.settings(&t, cx),
    };
    let content = div()
      .flex_none()
      .relative()
      .w(px(self.page.width()))
      .p(px(PAD))
      .pt(px(8.))
      .child(self.anchors.track(key))
      .child(content);
    let (handle, bars) = (self.scroll.clone(), self.bars.clone());
    let content = lithe::scroll_area(self, "scroll", &handle, &bars, &look.bars(), cx, content);
    let (surface, at) = surface(open, &placed, &t, look.shadow, content);

    self.region.set(&[at], px(SHADOW_ROOM), window, cx);
    self.m.end_frame(window);
    root
      .child(lithe::press_guard(cx))
      .on_key_down(cx.listener(|p, ev: &KeyDownEvent, _, cx| {
        if ev.keystroke.key == "escape" {
          p.dismiss(cx);
        }
      }))
      .child(surface)
  }
}

/// The panel `open` this far, and where it is: one surface that grows out of
/// the pointer, its content laid out open and drawn at the surface's size.
fn surface(
  open: f32,
  placed: &lithe::AtPointer,
  t: &Theme,
  shadow: Hsla,
  content: AnyElement,
) -> (AnyElement, Bounds<Pixels>) {
  let full = placed.bounds;
  let ex = Expansion::at(open);
  let at = lerp_bounds(placed.seed(SEED), full, ex.geometry);
  let (zoom, about) = lithe::expansion::zoom(full, at);
  let content = lithe::layer(
    div()
      .absolute()
      .left(full.origin.x - at.origin.x)
      .top(full.origin.y - at.origin.y)
      .w(full.size.width)
      .h(full.size.height)
      .child(content),
  )
  .scale(zoom)
  .origin(about)
  .opacity(ex.content_in)
  .blur((1.0 - ex.content_in) * 6.0);
  let edge = div()
    .absolute()
    .inset_0()
    .rounded(px(RADIUS))
    .border_1()
    .border_color(t.hairline.opacity(ex.fill));
  let surface = div()
    .id("panel")
    .absolute()
    .left(at.origin.x)
    .top(at.origin.y)
    .w(at.size.width)
    .h(at.size.height)
    .rounded(px(RADIUS))
    .bg(ex.body(t.surface.opacity(0.0), t.surface))
    .when(ex.lift > 0.0, |d| {
      d.shadow(vec![look::shadow(shadow, ex.lift)])
    })
    .overflow_hidden()
    .occlude()
    .child(content)
    .child(edge);
  (surface.into_any_element(), at)
}

/// A key that would reach the hook from Print Screen's place (Windows gives
/// the window none): to the shortcut field listening, if one is.
pub fn feed_key(app: &mut Shutter, key: &gpui::Keystroke, cx: &mut Context<Shutter>) {
  let Some(h) = app.panel else { return };
  h.update(cx, |m, _, cx| {
    for field in &m.keys {
      field.update(cx, |f, cx| f.feed(key, cx));
    }
  })
  .ok();
}

/// `Ctrl+Shift+S`, a sequence's chords separated by spaces.
pub fn shortcut_text(s: &Shortcut) -> String {
  s.chords
    .iter()
    .map(|c| {
      c.caps()
        .iter()
        .map(AsRef::<str>::as_ref)
        .collect::<Vec<_>>()
        .join("+")
    })
    .collect::<Vec<_>>()
    .join(" ")
}

/// Shortcuts a keyboard hook never sees: Windows keeps them whatever.
const WINDOWS_NEVER: [&str; 2] = ["ctrl-alt-delete", "super-l"];

/// Windows' own shortcuts: taking one stops it working everywhere.
const WINDOWS_OWN: [&str; 6] = [
  "alt-tab",
  "alt-f4",
  "alt-escape",
  "ctrl-shift-escape",
  "super-d",
  "super-tab",
];

/// Keys that type nothing and do nothing on their own: a shortcut alone
/// without a cost.
fn types_nothing(key: &str) -> bool {
  matches!(key, "printscreen" | "pause" | "scrolllock" | "insert")
    || key
      .strip_prefix('f')
      .is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

/// What shortcut field `i` says to a shortcut. Refused only when it can't
/// work: a key the hook can't see, another action's. A key alone that other
/// apps use (Page Up, a letter) or one of Windows' own works, at a cost the
/// user is told and confirms.
fn verdict(
  i: usize,
  assigned: Rc<RefCell<[Shortcut; 3]>>,
) -> impl Fn(&Shortcut) -> Verdict + 'static {
  move |s| {
    let tx = crate::i18n::tr();
    let Some(chord) = s.chords.first() else {
      return Verdict::Take;
    };
    let text = s.to_string();
    if !platform::can_take(chord) {
      return Verdict::Refuse(tx.shortcut_unknown.into());
    }
    if WINDOWS_NEVER.contains(&text.as_str()) {
      return Verdict::Refuse(tx.shortcut_never.into());
    }
    let actions = [tx.frame_something, tx.take_screen, tx.same_area];
    let taken = assigned
      .borrow()
      .iter()
      .enumerate()
      .find(|(j, other)| *j != i && *other == s)
      .map(|(j, _)| j);
    if let Some(action) = taken.and_then(|j| actions.get(j)) {
      return Verdict::Refuse(format!("{} {action}", tx.shortcut_taken).into());
    }
    if WINDOWS_OWN.contains(&text.as_str()) {
      return Verdict::Confirm(tx.shortcut_windows.into());
    }
    let m = chord.mods;
    let held = m.control || m.alt || m.platform;
    if !held && !types_nothing(&chord.key) {
      return Verdict::Confirm(tx.shortcut_alone.into());
    }
    Verdict::Take
  }
}

/// How a shortcut field looks in `t`.
fn key_style(t: &Theme) -> ShortcutStyle {
  let dark = lithe::luminance(t.text) > 0.5;
  ShortcutStyle {
    height: 26.0,
    radius: 7.0,
    font_size: 11.5,
    field: t.hover,
    field_hover: Hsla {
      a: (t.hover.a * 1.8).min(1.0),
      ..t.hover
    },
    field_recording: t.hover,
    ring: t.accent,
    keycap: Hsla { a: 0.2, ..t.text },
    keycap_text: t.text,
    dim: t.text_dim,
    refuse: if dark {
      gpui::rgb(0xFF7A6B).into()
    } else {
      gpui::rgb(0xC93A2B).into()
    },
    warn: t.accent,
    hint: Hsla { a: 1.0, ..t.raised },
    hint_text: t.text_dim,
    hint_shadow: float_shadow(0.4),
    hint_at_end: true,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_long_path_keeps_its_ends() {
    let shown = |p: &str| short(Path::new(p));
    assert_eq!(shown(r"D:\Pictures"), r"D:\Pictures");
    assert_eq!(
      shown(r"C:\Users\somebody\AppData\Local\Temp\Shutter pictures"),
      r"C:\…\AppData\Local\Temp\Shutter pictures"
    );
    let name = "a".repeat(60);
    let long = format!(r"C:\one\two\{name}");
    assert_eq!(shown(&long), format!(r"C:\…\{name}"));
  }
}
