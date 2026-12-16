//! A context menu, at the pointer it was asked for with.

use gpui::{
  AnyElement, Bounds, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
  Pixels, Point, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point,
  prelude::FluentBuilder as _, px, size,
};
use lithe::widgets::icon;
use lithe::{Expansion, Host, SpringCfg, hp, interactive, layer};

use crate::Theme;

const WIDTH: f32 = 220.0;
const ITEM: f32 = 34.0;
const GAP: f32 = 9.0;
const PAD: f32 = 5.0;

#[derive(Clone, Debug)]
pub struct MenuItem {
  pub glyph: &'static str,
  pub label: &'static str,
  pub danger: bool,
  /// Starts a new group.
  pub apart: bool,
}

impl MenuItem {
  #[must_use]
  pub fn new(glyph: &'static str, label: &'static str) -> Self {
    Self {
      glyph,
      label,
      danger: false,
      apart: false,
    }
  }

  #[must_use]
  pub fn apart(self) -> Self {
    Self {
      apart: true,
      ..self
    }
  }
}

/// Where the menu is and whether it is open.
pub struct Menu {
  pub open: bool,
  pub at: Point<Pixels>,
  /// Records the menu's bounds, for presses outside it.
  pub track: AnyElement,
}

/// Grows out of the pointer and folds back into it. `act` gets the index of
/// the item that was pressed.
pub fn menu<V: Host>(
  host: &mut V,
  t: &Theme,
  Menu { open, at, track }: Menu,
  items: &[MenuItem],
  window: &Window,
  cx: &Context<V>,
  act: fn(&mut V, usize, &mut Window, &mut Context<V>),
) -> Option<AnyElement> {
  let p = host
    .motion()
    .spring_from("menu", 0.0, f32::from(u8::from(open)), SpringCfg::MORPH);
  if p <= 0.001 && !open {
    return None;
  }
  let gaps = items.iter().filter(|i| i.apart).count() as f32 * GAP;
  let open_size = size(px(WIDTH), px(PAD * 2.0 + ITEM * items.len() as f32 + gaps));
  let screen = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
  let placed = lithe::at_pointer(at, open_size, screen, 8.0);
  let ex = Expansion::at(p);
  let full = placed.bounds;
  let now = lithe::lerp_bounds(placed.seed(12.0), full, ex.geometry);
  let (zoom, about_point) = lithe::expansion::zoom(full, now);
  let mut column = div().p(px(PAD)).flex().flex_col();
  for (i, item) in items.iter().enumerate() {
    let key = format!("menu:{}", item.glyph);
    let (hover, _) = hp(host, &key);
    let ink = if item.danger { t.danger } else { t.text };
    column = column
      .when(item.apart, |d| {
        d.child(
          div()
            .h(px(GAP))
            .py(px(4.))
            .child(div().h(px(1.)).bg(t.line)),
        )
      })
      .child(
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
        .on_click(cx.listener(move |this, _, window, cx| {
          act(this, i, window, cx);
          cx.notify();
        }))
        .child(icon(
          item.glyph,
          16.0,
          if item.danger { ink } else { t.dim },
        ))
        .child(item.label),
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
    .child(track)
    .child(content);
  // Folding away, it already gives the pointer back.
  if open {
    surface = surface.occlude();
  }
  Some(gpui::deferred(surface).with_priority(10).into_any_element())
}
