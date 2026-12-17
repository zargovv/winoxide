//! What goes with the pointer: the box with the pixels up close, the color's
//! name and its numbers. The same card unfolds into the list of formats.

use std::sync::Arc;

use gpui::{
  AnyElement, BorderStyle, Bounds, Context, Corners, InteractiveElement as _, IntoElement,
  ParentElement as _, RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _,
  Window, canvas, div, point, px, quad, size,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, hp, interactive, layer, mix, press_scale};
use look::Theme;

use crate::app::{LEVELS, Phase, Picker};
use crate::color::Color;
use crate::format::{Choices, Format};
use crate::lens::Lens;
use crate::overlay::Overlay;
use crate::place;

const WIDE: f32 = 236.0;
/// With the list of formats.
const WIDEST: f32 = 396.0;
const PAD: f32 = 6.0;
const BOX: f32 = 140.0;
const HEAD: f32 = 46.0;
const ROW: f32 = 22.0;
const LISTED: f32 = 34.0;
const TITLES: f32 = 24.0;
const HINT: f32 = 24.0;
const ROUND: f32 = 14.0;
const COLUMN: f32 = 44.0;

type Act = fn(&mut Picker, Format, &mut Context<Picker>);

/// What the card shows, as it is now.
struct Told {
  phase: Phase,
  color: Color,
  level: f32,
  choices: Choices,
  /// What was copied.
  said: Option<SharedString>,
}

impl Overlay {
  /// The next card has nothing of the last one's shape.
  pub fn unfolded(&mut self) {
    for key in [
      "card", "open", "hugs", "box", "hint", "below", "cell", "done",
    ] {
      self.m.forget(key);
    }
    for format in Format::ALL {
      self.m.forget(("row", format as u64));
    }
  }

  pub fn card(
    &mut self,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<Self>,
  ) -> Option<AnyElement> {
    let picker = self.picker.read(cx);
    let at = picker.at;
    let told = Told {
      phase: picker.phase.clone(),
      color: picker.color,
      level: LEVELS[picker.level],
      choices: picker.choices.clone(),
      said: picker.said.clone(),
    };
    let here = self.monitor.rect.contains(at) && told.phase != Phase::Gone;
    let stays = here && told.phase != Phase::Leaving;
    let shown = self
      .m
      .spring_from("card", 0.0, f32::from(u8::from(stays)), SpringCfg::SNAPPY);
    if !here || (!stays && shown < 0.01) {
      self.forget_lens(window);
      return None;
    }
    let listed = told.phase == Phase::Formats;
    let open = self
      .m
      .px("open", f32::from(u8::from(listed)), SpringCfg::DEFAULT)
      .clamp(0.0, 1.1);
    // What was copied is said whole.
    let hugs = told.said.as_ref().map_or(WIDE, |text| {
      (100.0 + 8.0 * text.chars().count() as f32).clamp(170.0, 330.0)
    });
    let hugs = self.m.px("hugs", hugs, SpringCfg::SNAPPY);
    let wide = hugs + (WIDEST - hugs) * open;
    let scale = self.monitor.scale;
    // Left without a color, it goes as it is.
    let picks = told.said.is_none();
    let boxed = if picks && told.level > 0.0 { BOX } else { 0.0 };
    let boxed = self.m.px("box", boxed, SpringCfg::DEFAULT).max(0.0);
    let mut y = PAD + boxed;
    let head = self.head(t, &told, y);
    y += HEAD;
    let titles = (TITLES * open.min(1.0)).max(0.0);
    let heading = (open > 0.02).then(|| heading(t, y, open));
    y += titles;
    let (rows, end) = self.rows(t, &told, (y, open), cx);
    y = end;
    let hinted = told.phase == Phase::Picking && !told.choices.known;
    let hint = self
      .m
      .px("hint", f32::from(u8::from(hinted)), SpringCfg::DEFAULT)
      .clamp(0.0, 1.0);
    let hint_row = (hint > 0.02).then(|| hint_row(t, y, hint));
    y += HINT * hint;
    let tall = y
      + if end > PAD + boxed + HEAD + titles {
        PAD + 2.0
      } else {
        0.0
      };

    let pointer = (
      (at.x + 0.5 - self.monitor.rect.x) / scale,
      (at.y + 0.5 - self.monitor.rect.y) / scale,
    );
    let room = (self.monitor.rect.w / scale, self.monitor.rect.h / scale);
    let below = place::is_below(pointer.1, tallest(&told), room.1);
    let below = self
      .m
      .px("below", f32::from(u8::from(below)), SpringCfg::SNAPPY);
    let (left, top) = place::corner(pointer, (wide, tall), room, below);
    // On whole pixels of the screen: the squares in the box are.
    let whole = |v: f32| (v * scale).round() / scale;
    let (left, top) = (whole(left), whole(top));
    let lens = (boxed > 2.0)
      .then(|| self.lens(&told, (wide - 2.0 * PAD, boxed), window, cx))
      .flatten();
    if lens.is_none() {
      self.forget_lens(window);
    }
    let card = div()
      .id("card")
      .absolute()
      .left(px(left))
      .top(px(top))
      .w(px(wide))
      .h(px(tall))
      .child(body(t, (wide, tall)))
      .child(
        div()
          .absolute()
          .inset_0()
          .overflow_hidden()
          .children(lens)
          .child(head)
          .children(heading)
          .children(rows)
          .children(hint_row),
      );
    // While picking, the pointer goes through it.
    let card = if listed { card.occlude() } else { card };
    let el = layer(card)
      .opacity(shown.clamp(0.0, 1.0))
      .scale(0.94 + 0.06 * shown);
    Some(el.into_any_element())
  }

  fn forget_lens(&mut self, window: &mut Window) {
    if let Some((_, image)) = self.lens.take() {
      let _ = window.drop_image(image);
    }
  }

  /// The pixels around the pointer. Painted anew only when they changed.
  fn lens(
    &mut self,
    told: &Told,
    (wide, tall): (f32, f32),
    window: &mut Window,
    cx: &Context<Self>,
  ) -> Option<AnyElement> {
    let scale = self.monitor.scale;
    let cell = (told.level.max(LEVELS[1]) * scale).round();
    let cell = self.m.px("cell", cell, SpringCfg::SNAPPY).max(2.0);
    let picker = self.picker.read(cx);
    let long = |v: f32| ((v * scale).round() as u32).max(1);
    let lens = Lens {
      wide: long(wide),
      tall: long(tall),
      at: (picker.at.x as i32, picker.at.y as i32),
      cell,
    };
    if self.lens.as_ref().is_none_or(|(was, _)| *was != lens)
      // Given back, it folds away as it was.
      && let Some(frozen) = &picker.frozen
    {
      let bgra = lens.draw(|x, y| frozen.pixel(x, y));
      let image = look::painted(lens.wide, lens.tall, bgra)?;
      if let Some((_, before)) = self.lens.replace((lens, image)) {
        let _ = window.drop_image(before);
      }
    }
    let image = self.lens.as_ref()?.1.clone();
    Some(boxed(image, (wide, tall), scale))
  }

  fn head(&mut self, t: &Theme, told: &Told, y: f32) -> AnyElement {
    let copied = told.said.clone();
    let title: SharedString = if let Some(text) = &copied {
      text.clone()
    } else if told.choices.shows(Format::Name) {
      told.choices.write(Format::Name, told.color).into()
    } else {
      told.choices.write(told.choices.copied, told.color).into()
    };
    let done = self.m.px(
      "done",
      f32::from(u8::from(copied.is_some())),
      SpringCfg::SNAPPY,
    );
    let swatch = div()
      .flex_none()
      .size(px(28.))
      .rounded(px(8.))
      .bg(told.color.paint())
      .border_1()
      .border_color(t.edge);
    let check = (done > 0.02).then(|| {
      layer(icon("check", 18.0, t.good))
        .scale(0.6 + 0.4 * done)
        .opacity(done.clamp(0.0, 1.0))
    });
    div()
      .absolute()
      .left_0()
      .right_0()
      .top(px(y))
      .h(px(HEAD))
      .px(px(PAD + 6.0))
      .flex()
      .items_center()
      .gap(px(10.))
      .child(swatch)
      .child(
        div()
          .flex_1()
          .min_w_0()
          .children(copied.map(|_| div().text_size(px(11.)).text_color(t.dim).child("Copied")))
          .child(
            div()
              .truncate()
              .text_size(px(14.))
              .font_weight(gpui::FontWeight::SEMIBOLD)
              .child(title),
          ),
      )
      .children(check)
      .into_any_element()
  }

  /// A row for each format that is shown, and for all of them in the list.
  /// Also tells where they end.
  fn rows(
    &mut self,
    t: &Theme,
    told: &Told,
    (mut y, open): (f32, f32),
    cx: &mut Context<Self>,
  ) -> (Vec<AnyElement>, f32) {
    let listed = told.phase == Phase::Formats;
    let picks = told.said.is_none();
    let mut rows = Vec::new();
    for format in Format::ALL {
      let shown = told.choices.lines().any(|f| f == format);
      let there = listed || (picks && shown);
      let key = Key::from(("row", format as u64));
      let p = self
        .m
        .px(key, f32::from(u8::from(there)), SpringCfg::DEFAULT)
        .clamp(0.0, 1.0);
      let tall = (ROW + (LISTED - ROW) * open) * p;
      if p > 0.01 {
        let row = self.row(t, told, format, (tall, open), cx);
        let row = div()
          .absolute()
          .left(px(PAD))
          .right(px(PAD))
          .top(px(y))
          .h(px(tall))
          .overflow_hidden()
          .child(layer(row).opacity(lithe::smooth(0.2, 1.0, p)));
        rows.push(row.into_any_element());
      }
      y += tall;
    }
    (rows, y)
  }

  fn row(
    &mut self,
    t: &Theme,
    told: &Told,
    format: Format,
    (tall, open): (f32, f32),
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let listed = told.phase == Phase::Formats;
    let value = told.choices.write(format, told.color);
    let copied = told.choices.copied == format;
    let name = format!("value-{}", format.label());
    let (hover, press) = if listed { hp(self, &name) } else { (0.0, 0.0) };
    let text = div()
      .id(SharedString::from(name.clone()))
      .flex_1()
      .min_w_0()
      .h_full()
      .px(px(6.))
      .flex()
      .items_center()
      .rounded(px(7.))
      .bg(t.row.opacity(hover))
      .child(
        div()
          .flex_none()
          .w(px(52.))
          .text_size(px(11.))
          .text_color(t.faint)
          .child(format.label()),
      )
      .child(
        div()
          .flex_1()
          .min_w_0()
          .truncate()
          .text_size(px(13.))
          .child(value),
      );
    let text = if listed {
      let picker = self.picker.clone();
      let el = interactive(&name, text, cx).on_click(cx.listener(move |_, _, _, cx| {
        picker.update(cx, |p, cx| p.copy(format, cx));
      }));
      layer(el).scale(press_scale(press, 0.02)).into_any_element()
    } else {
      text.into_any_element()
    };
    let row = div().w_full().h(px(tall)).flex().items_center().child(text);
    if open < 0.02 {
      // What a click copies.
      let mark = copied.then(|| div().pr(px(6.)).child(icon("copy", 14.0, t.faint)));
      return row.children(mark).into_any_element();
    }
    let shows = told.choices.shows(format);
    let pick = |glyph, ink, act: Act| Some((glyph, ink, act));
    let knobs = [
      (format.styles() > 1).then_some((
        "style",
        t.dim,
        (|p, f, cx| p.choose(|c| c.next_style(f), cx)) as Act,
      )),
      pick(
        "hidden",
        if shows {
          t.accent
        } else {
          t.faint.opacity(0.45)
        },
        |p, f, cx| p.choose(|c| c.show(f, !c.shows(f)), cx),
      ),
      pick(
        "check",
        if copied { t.accent } else { t.faint },
        |p, f, cx| {
          p.choose(|c| c.copied = f, cx);
        },
      ),
    ];
    let knobs = knobs.map(|knob| match knob {
      Some((glyph, ink, act)) => self.knob(t, (glyph, ink, copied), format, act, cx),
      None => div().w(px(COLUMN)).into_any_element(),
    });
    let knobs = div()
      .absolute()
      .right_0()
      .top_0()
      .h_full()
      .w(px(3.0 * COLUMN))
      .flex()
      .items_center()
      .children(knobs);
    let seen = lithe::smooth(0.4, 1.0, open);
    // The value has its room at every width on the way.
    let room = div().flex_none().w(px(3.0 * COLUMN * open));
    row
      .relative()
      .child(room)
      .child(layer(knobs).opacity(seen))
      .into_any_element()
  }

  fn knob(
    &mut self,
    t: &Theme,
    (glyph, ink, chosen): (&'static str, gpui::Hsla, bool),
    format: Format,
    act: Act,
    cx: &mut Context<Self>,
  ) -> AnyElement {
    let name = format!("{glyph}-{}", format.label());
    let (hover, press) = hp(self, &name);
    let ink = mix(ink, mix(ink, t.text, 0.4), hover);
    let ink = self
      .m
      .color(Key::new("ink:").join(&name), ink, SpringCfg::SNAPPY);
    // One of them all: a ring where it could be.
    let face = if glyph == "check" && !chosen {
      let ring = div().size(px(11.)).rounded_full().border_1();
      ring.border_color(ink).into_any_element()
    } else {
      icon(glyph, 17.0, ink).into_any_element()
    };
    let el = div()
      .id(SharedString::from(name.clone()))
      .w(px(COLUMN - 8.0))
      .h(px(28.))
      .mx(px(4.))
      .flex()
      .items_center()
      .justify_center()
      .rounded(px(7.))
      .bg(t.row.opacity(hover))
      .child(face);
    let picker = self.picker.clone();
    let el = interactive(&name, el, cx).on_click(cx.listener(move |_, _, _, cx| {
      picker.update(cx, |p, cx| act(p, format, cx));
    }));
    layer(el).scale(press_scale(press, 0.08)).into_any_element()
  }
}

/// How high the card will be while a color is picked, so that it knows its side
/// before it has unfolded.
fn tallest(told: &Told) -> f32 {
  let boxed = if told.level > 0.0 { BOX } else { 0.0 };
  PAD + boxed + HEAD + told.choices.lines().count() as f32 * ROW + HINT
}

/// The card's body, at its exact size.
fn body(t: &Theme, (wide, tall): (f32, f32)) -> impl IntoElement + use<> {
  let (fill, edge, shadow) = (t.raised, t.edge, look::shadow(t.shadow, 1.0));
  canvas(
    |_, _, _| (),
    move |there, (), window, _| {
      let all = Bounds::new(there.origin, size(px(wide), px(tall)));
      let corners = Corners::all(px(ROUND));
      window.paint_drop_shadows(all, corners, &[shadow]);
      window.paint_quad(quad(all, corners, fill, px(1.), edge, BorderStyle::Solid));
    },
  )
  .absolute()
  .inset_0()
}

/// The box, with round corners, on whole pixels of the screen.
fn boxed(image: Arc<RenderImage>, (wide, tall): (f32, f32), scale: f32) -> AnyElement {
  let drawn = canvas(
    |_, _, _| (),
    move |there, (), window, _| {
      let whole = |v: gpui::Pixels| px((f32::from(v) * scale).round() / scale);
      let long = |v: f32| px((v * scale).round() / scale);
      let origin = point(whole(there.origin.x), whole(there.origin.y));
      let all = Bounds::new(origin, size(long(wide), long(tall)));
      let corners = Corners::all(px(ROUND - PAD + 1.0));
      let _ = window.paint_image(all, all, corners, image, 0, false);
    },
  );
  drawn
    .absolute()
    .left(px(PAD))
    .top(px(PAD))
    .w(px(wide))
    .h(px(tall))
    .into_any_element()
}

/// What the columns of the list are.
fn heading(t: &Theme, y: f32, open: f32) -> AnyElement {
  let column = |text| {
    div()
      .flex_none()
      .w(px(COLUMN))
      .flex()
      .justify_center()
      .child(text)
  };
  let row = div()
    .w_full()
    .h(px(TITLES))
    .flex()
    .items_center()
    .text_size(px(11.))
    .text_color(t.faint)
    .child(div().flex_1().pl(px(6.)).child("Click a value to copy it"))
    .children(["Style", "Show", "Default"].map(column));
  div()
    .absolute()
    .left(px(PAD))
    .right(px(PAD))
    .top(px(y))
    .h(px(TITLES))
    .child(layer(row).opacity(lithe::smooth(0.4, 1.0, open)))
    .into_any_element()
}

/// Until the list was opened once.
fn hint_row(t: &Theme, y: f32, shown: f32) -> AnyElement {
  let row = div()
    .w_full()
    .h(px(HINT))
    .flex()
    .items_center()
    .justify_center()
    .text_size(px(11.))
    .text_color(t.dim)
    .child("Click copies \u{2022} right-click for formats");
  div()
    .absolute()
    .left_0()
    .right_0()
    .top(px(y))
    .child(layer(row).opacity(shown))
    .into_any_element()
}
