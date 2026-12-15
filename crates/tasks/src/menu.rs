//! The menu of a process, at the pointer it was asked for with.

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size,
};
use lithe::widgets::icon;
use lithe::{Expansion, SpringCfg, hp, interactive, layer};

use crate::app::{Chosen, Tasks, on_press};

const WIDTH: f32 = 220.0;
const ITEM: f32 = 34.0;
const PAD: f32 = 5.0;

type Act = fn(&mut Tasks, Chosen, &mut Context<Tasks>);

fn items(armed: bool) -> [(&'static str, &'static str, Act); 3] {
  let end = if armed { "End anyway?" } else { "End task" };
  [
    ("end", end, |this, c, cx| {
      this.end(c, cx);
      // Asked to confirm: the menu stays for the answer.
      if !this.is_armed(c) {
        this.menu = None;
      }
    }),
    ("folder", "Open file location", |this, c, cx| {
      this.reveal(c, cx);
      this.menu = None;
    }),
    ("copy", "Copy details", |this, c, cx| {
      this.copy(c, cx);
      this.menu = None;
    }),
  ]
}

impl Tasks {
  /// Grows out of the pointer and folds back into it.
  pub fn context_menu(&mut self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
    let t = self.theme;
    let open = self.menu.is_some();
    let p = self
      .m
      .spring_from("menu", 0.0, f32::from(u8::from(open)), SpringCfg::MORPH);
    // While it folds away it is still about what was chosen.
    let about = self.menu.or(self.chosen);
    if p <= 0.001 && !open {
      return None;
    }
    let armed = about.is_some_and(|c| self.is_armed(c));
    let items = items(armed);
    let open_size = size(px(WIDTH), px(PAD * 2.0 + ITEM * items.len() as f32));
    let screen = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
    let placed = lithe::at_pointer(self.menu_at, open_size, screen, 8.0);
    let ex = Expansion::at(p);
    let full = placed.bounds;
    let now = lithe::lerp_bounds(placed.seed(12.0), full, ex.geometry);
    let (zoom, about_point) = lithe::expansion::zoom(full, now);
    let mut column = div().p(px(PAD)).flex().flex_col();
    for (glyph, label, act) in items {
      let key = format!("menu:{glyph}");
      let (hover, _) = hp(self, &key);
      let ink = if glyph == "end" && armed {
        t.danger
      } else {
        t.text
      };
      column = column.child(
        interactive(
          &key,
          div()
            .id(SharedString::from(key.clone()))
            .h(px(ITEM))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .bg(t.hover.opacity(t.hover.a * 1.6 * hover))
            .text_color(ink),
          cx,
        )
        .on_click(on_press(cx, move |this, cx| {
          if let Some(c) = this.menu {
            act(this, c, cx);
            cx.notify();
          }
        }))
        .child(icon(glyph, 16.0, if armed { ink } else { t.dim }))
        .child(label),
      );
    }
    let content = layer(
      div()
        .absolute()
        .left(full.origin.x - now.origin.x)
        .top(full.origin.y - now.origin.y)
        .w(full.size.width)
        .h(full.size.height)
        .child(column),
    )
    .scale(zoom)
    .origin(about_point)
    .opacity(ex.content_in)
    .blur((1.0 - ex.content_in) * 6.0);
    let mut surface = div()
      .id("menu")
      .absolute()
      .left(now.origin.x)
      .top(now.origin.y)
      .w(now.size.width)
      .h(now.size.height)
      .rounded(px(ex.radius(6., 10.)))
      .bg(ex.body(t.raised.opacity(0.0), t.raised))
      .shadow(vec![gpui::BoxShadow {
        color: t.shadow.opacity(ex.lift.clamp(0.0, 1.0)),
        offset: point(px(0.), px(8. * ex.lift)),
        blur_radius: px(24. * ex.lift),
        spread_radius: px(0.),
        inset: false,
      }])
      .overflow_hidden()
      .child(self.anchors.track("menu"))
      .child(content);
    // Folding away, it already gives the pointer back.
    if open {
      surface = surface.occlude();
    }
    Some(gpui::deferred(surface).with_priority(10).into_any_element())
  }
}
