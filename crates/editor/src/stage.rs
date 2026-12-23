//! The picture at the playhead, the strip with the window's name, and the
//! row of controls between the picture and the timeline.

use gpui::{
  AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea, canvas,
  div, prelude::FluentBuilder as _, px,
};
use lithe::widgets::{CaptionStyle, caption_buttons, caption_width, icon};
use lithe::{SpringCfg, hp, interactive, layer, mix, press_scale, video};

use crate::app::{Editor, Exporting};
use crate::view::clock;

pub const HEAD: f32 = 40.0;
const TRANSPORT: f32 = 48.0;

/// What a control of the transport row does.
type Act = fn(&mut Editor, &mut Context<Editor>);

/// A control: its glyph, what it says, and whether it can be used.
struct Knob {
  key: &'static str,
  glyph: &'static str,
  tip: &'static str,
  enabled: bool,
  on: bool,
}

const fn knob(key: &'static str, glyph: &'static str, tip: &'static str) -> Knob {
  Knob {
    key,
    glyph,
    tip,
    enabled: true,
    on: false,
  }
}

impl Editor {
  pub fn head(&mut self, window: &Window, cx: &Context<Self>) -> AnyElement {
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
    let count = self
      .project
      .tracks
      .iter()
      .map(|t| t.clips.len())
      .sum::<usize>();
    let hint = self.hint.map(SharedString::from);
    let beside: Option<SharedString> = self.notice().or(hint).or_else(|| {
      (count > 0).then(|| {
        let length = clock(self.project.length(), false);
        let clips = if count == 1 {
          "1 clip".into()
        } else {
          format!("{count} clips")
        };
        format!("{clips} • {length}").into()
      })
    });
    div()
      .relative()
      .flex_none()
      .h(px(HEAD))
      .w_full()
      .child(
        div()
          .absolute()
          .inset_0()
          .window_control_area(WindowControlArea::Drag),
      )
      .child(
        div()
          .absolute()
          .left(px(16.))
          .right(px(caption_width() + 12.))
          .top_0()
          .bottom_0()
          .flex()
          .items_center()
          .gap(px(10.))
          .child(self.project_button(cx))
          .children(beside.map(|b| div().min_w_0().truncate().text_color(t.faint).child(b))),
      )
      .children(captions.map(|c| div().absolute().top_0().right_0().occlude().child(c)))
      .into_any_element()
  }

  /// The picture, as large as fits.
  pub fn stage(&mut self, window: &Window, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let empty = self.project.length() == 0;
    let entity = cx.entity().downgrade();
    let cell = self.stage_cell.clone();
    let marks = self.hold_marks(window);
    let sizer = canvas(
      move |bounds, window, cx| {
        cell.set(bounds);
        let scale = window.scale_factor();
        let room = (
          (f32::from(bounds.size.width) * scale) as u32,
          (f32::from(bounds.size.height) * scale) as u32,
        );
        let _ = entity.update(cx, |this, _| {
          if this.room != room {
            this.room_is(room);
          }
        });
      },
      |_, (), _, _| {},
    )
    .absolute()
    .inset_0();
    let hint = empty.then(|| {
      div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .text_color(t.faint)
        .child(icon("videos", 40.0, t.faint))
        .child(
          div()
            .text_size(px(15.))
            .text_color(t.dim)
            .child("Drop videos, photos, songs or recordings here"),
        )
        .child("or press Ctrl+O to add them")
    });
    div()
      .id("stage")
      .relative()
      .flex_1()
      .min_h(px(120.))
      .mx(px(12.))
      .rounded(px(10.))
      .overflow_hidden()
      .bg(gpui::black().opacity(if t.is_dark() { 0.45 } else { 0.85 }))
      .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::stage_pressed))
      .child(sizer)
      .when(!empty, |el| {
        el.child(div().absolute().inset_0().child(video(self.frame.clone())))
      })
      .children(marks)
      .children(hint)
      .into_any_element()
  }

  fn knob(&mut self, k: &Knob, cx: &Context<Self>, act: Act) -> AnyElement {
    let t = self.theme;
    let (hover, press) = if k.enabled {
      hp(self, k.key)
    } else {
      (0.0, 0.0)
    };
    let ink = if !k.enabled {
      t.faint.opacity(0.5)
    } else if k.on {
      t.accent
    } else {
      mix(t.dim, t.text, hover)
    };
    let ink = self.m.color(k.key, ink, SpringCfg::SNAPPY);
    let el = div()
      .id(k.key)
      .flex_none()
      .size(px(34.))
      .rounded(px(8.))
      .flex()
      .items_center()
      .justify_center()
      .bg(t.row.opacity(hover))
      .child(icon(k.glyph, 18.0, ink));
    if hover > 0.5 {
      self.hint = Some(k.tip);
    }
    let el = if k.enabled {
      interactive(k.key, el, cx).on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
    } else {
      el
    };
    layer(el).scale(press_scale(press, 0.08)).into_any_element()
  }

  /// Play, the time, and what is done to clips.
  pub fn transport(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let some = self.project.length() > 0;
    let targets = !self.targets().is_empty();
    let play = Knob {
      enabled: some,
      ..knob(
        "play",
        if self.playing { "pause" } else { "play" },
        "Play (Space)",
      )
    };
    let time = format!(
      "{} / {}",
      clock(self.at, true),
      clock(self.project.length(), true)
    );
    let mut row = div()
      .flex_none()
      .h(px(TRANSPORT))
      .px(px(8.))
      .flex()
      .items_center()
      .gap(px(2.));
    row = row
      .child(self.knob(&knob("add", "plus", "Add media (Ctrl+O)"), cx, Editor::pick))
      .child(self.knob(
        &knob("title", "text", "Add a title (T)"),
        cx,
        Editor::add_title,
      ))
      .child(self.knob(&play, cx, Editor::toggle_play))
      .child(
        div()
          .flex_none()
          .w(px(150.))
          .pl(px(8.))
          .text_color(t.dim)
          .child(time),
      )
      .child(div().flex_1());
    let tools = [
      (
        Knob {
          enabled: some,
          ..knob("split", "cut", "Split at the playhead (S)")
        },
        Editor::split as Act,
      ),
      (
        Knob {
          enabled: targets,
          ..knob("delete", "trash", "Delete (Del) • Shift+Del closes the gap")
        },
        |this: &mut Editor, cx: &mut Context<Editor>| this.remove(false, cx),
      ),
      (
        Knob {
          enabled: targets,
          ..knob("level", "level", "Usual loudness (L)")
        },
        Editor::normalize as Act,
      ),
      (
        Knob {
          on: self.snapping,
          ..knob("snap", "fit", "Snap to edges (N)")
        },
        |this: &mut Editor, cx: &mut Context<Editor>| {
          this.snapping = !this.snapping;
          cx.notify();
        },
      ),
      (
        knob("undo", "undo", "Undo (Ctrl+Z)"),
        |this: &mut Editor, cx: &mut Context<Editor>| this.undo(true, cx),
      ),
      (
        knob("redo", "redo", "Redo (Ctrl+Y)"),
        |this: &mut Editor, cx: &mut Context<Editor>| this.undo(false, cx),
      ),
    ];
    for (k, act) in tools {
      row = row.child(self.knob(&k, cx, act));
    }
    row
      .child(div().w(px(8.)))
      .child(self.export_button(cx))
      .into_any_element()
  }

  /// Export, its progress, and the way to the file once it is there.
  fn export_button(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let key = "export";
    let (hover, press) = hp(self, key);
    let busy = match self.exporting {
      Exporting::Busy(share) => Some(share),
      _ => None,
    };
    let share = self
      .m
      .spring("export:share", busy.unwrap_or(0.0), SpringCfg::DEFAULT);
    let label: SharedString = match busy {
      Some(s) => format!("Cancel • {:.0}%", s * 100.0).into(),
      None => "Export".into(),
    };
    let fill: Hsla = mix(t.accent, t.text, hover * 0.12);
    let el = div()
      .id(key)
      .relative()
      .flex_none()
      .h(px(32.))
      .min_w(px(112.))
      .px(px(14.))
      .rounded(px(8.))
      .overflow_hidden()
      .flex()
      .items_center()
      .justify_center()
      .gap(px(8.))
      .bg(if busy.is_some() { t.field } else { fill })
      .text_color(if busy.is_some() {
        t.text
      } else {
        t.on_accent()
      })
      .when(busy.is_some(), |el| {
        el.child(
          div()
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(gpui::relative(share.clamp(0.0, 1.0)))
            .bg(t.accent.opacity(0.35)),
        )
      })
      .child(icon(
        "export",
        16.0,
        if busy.is_some() {
          t.text
        } else {
          t.on_accent()
        },
      ))
      .child(label);
    let cell = self.export_cell.clone();
    let el = el.child(
      canvas(move |bounds, _, _| cell.set(bounds), |_, (), _, _| {})
        .absolute()
        .inset_0(),
    );
    let el = interactive(key, el, cx).on_click(cx.listener(|this, _, _, cx| {
      if this.is_busy() {
        this.cancel_export(cx);
      } else {
        this.export_menu(cx);
      }
    }));
    layer(el).scale(press_scale(press, 0.05)).into_any_element()
  }

  /// The project's name, a dot while it isn't saved, and its menu.
  fn project_button(&mut self, cx: &Context<Self>) -> AnyElement {
    let t = self.theme;
    let (hover, press) = hp(self, "project");
    let unsaved = self.m.spring(
      "unsaved",
      f32::from(u8::from(self.is_unsaved())),
      SpringCfg::SNAPPY,
    );
    let cell = self.name_cell.clone();
    let dot = div()
      .flex_none()
      .size(px(7.))
      .rounded_full()
      .bg(t.accent.opacity(unsaved));
    let el = div()
      .id("project")
      .relative()
      .flex_none()
      .h(px(28.))
      .px(px(8.))
      .ml(px(-8.))
      .flex()
      .items_center()
      .gap(px(7.))
      .rounded(px(7.))
      .bg(t.hover.opacity(hover))
      .occlude()
      .child(self.project_name())
      .child(dot)
      .child(
        canvas(move |bounds, _, _| cell.set(bounds), |_, (), _, _| {})
          .absolute()
          .inset_0(),
      );
    let el = interactive("project", el, cx).on_click(cx.listener(|this, _, _, cx| {
      this.project_menu(cx);
    }));
    layer(el).scale(press_scale(press, 0.04)).into_any_element()
  }
}
