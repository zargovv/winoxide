//! Buttons.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString,
  StatefulInteractiveElement as _, Styled as _, div, px,
};
use lithe::widgets::icon;
use lithe::{Host, SpringCfg, hp, interactive, layer, mix, press_scale};

use crate::Theme;

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
  Quiet,
  Danger,
  /// What the view is for: the one way forward.
  Primary,
}

/// What a button shows.
#[derive(Clone, Copy, Debug)]
pub struct Face {
  pub glyph: Option<&'static str>,
  pub label: &'static str,
  pub tone: Tone,
  pub enabled: bool,
}

/// A button that sinks under the press.
pub fn button<V: Host>(
  host: &mut V,
  t: &Theme,
  key: &str,
  face: Face,
  cx: &Context<V>,
  act: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> AnyElement {
  let Face {
    glyph,
    label,
    tone,
    enabled,
  } = face;
  let (hover, press) = if enabled { hp(host, key) } else { (0.0, 0.0) };
  let danger = host.motion().spring(
    lithe::Key::new("danger:").join(key),
    f32::from(u8::from(tone == Tone::Danger)),
    SpringCfg::SNAPPY,
  );
  let primary = host.motion().spring(
    lithe::Key::new("primary:").join(key),
    f32::from(u8::from(tone == Tone::Primary && enabled)),
    SpringCfg::SNAPPY,
  );
  let rest = mix(t.field, t.field.opacity(0.16), hover);
  let body = mix(rest, mix(t.danger, t.text, hover * 0.12), danger);
  let body = mix(body, mix(t.accent, t.text, hover * 0.12), primary);
  let ink = if enabled {
    mix(t.text, t.on_danger, danger.max(primary))
  } else {
    t.faint
  };
  let button = div()
    .id(SharedString::from(key.to_string()))
    .flex_none()
    .h(px(30.))
    .px(px(12.))
    .flex()
    .items_center()
    .gap(px(7.))
    .rounded(px(7.))
    .bg(body)
    .text_color(ink)
    .children(glyph.map(|g| icon(g, 16.0, ink)))
    .child(label);
  let button = if enabled {
    interactive(key, button, cx).on_click(cx.listener(move |this, _, _, cx| act(this, cx)))
  } else {
    button
  };
  layer(button)
    .scale(press_scale(press, 0.035))
    .into_any_element()
}
