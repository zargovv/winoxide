//! A question over a window, for what can't be taken back. It is the window's
//! own: nothing else of it can be used until there is an answer, and a press
//! beside it is a no.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton, ParentElement as _,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use lithe::widgets::icon;
use lithe::{Host, Key, SpringCfg, hp, interactive, layer, mix, press_scale};

use crate::Theme;

const WIDE: f32 = 380.0;

/// What is asked, and what a yes does.
#[derive(Clone, Debug)]
pub struct Question<A> {
  pub glyph: &'static str,
  pub title: SharedString,
  /// What it means, and what it is about: a line each.
  pub words: Vec<SharedString>,
  /// What the yes is called: what it does, not "Yes".
  pub yes: &'static str,
  pub act: A,
}

/// The question of a window, open or on its way out.
#[derive(Debug)]
pub struct Asked<A> {
  now: Option<Question<A>>,
  open: bool,
  /// The key for yes would be a no: that button was chosen with the keys.
  no: bool,
}

impl<A> Default for Asked<A> {
  fn default() -> Self {
    Self {
      now: None,
      open: false,
      no: false,
    }
  }
}

/// What a key did to a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply<A> {
  /// There is none.
  Ignored,
  Taken,
  Yes(A),
}

impl<A: Clone> Asked<A> {
  pub fn ask(&mut self, question: Question<A>) {
    *self = Self {
      now: Some(question),
      open: true,
      no: false,
    };
  }

  #[must_use]
  pub fn is_open(&self) -> bool {
    self.open
  }

  /// A no. Whether there was a question.
  pub fn shut(&mut self) -> bool {
    std::mem::take(&mut self.open)
  }

  /// A yes, once.
  pub fn yes(&mut self) -> Option<A> {
    let open = std::mem::take(&mut self.open);
    let now = self.now.as_ref().filter(|_| open)?;
    Some(now.act.clone())
  }

  /// All keys are the question's while there is one. One that is held down
  /// may be left from before, and is no answer.
  pub fn key(&mut self, key: &str, held: bool) -> Reply<A> {
    if !self.open {
      return Reply::Ignored;
    }
    match key {
      "escape" => {
        self.shut();
      }
      "enter" | "space" if held => {}
      "enter" | "space" if self.no => {
        self.shut();
      }
      "enter" | "space" => return self.yes().map_or(Reply::Taken, Reply::Yes),
      "tab" | "left" | "right" => self.no = !self.no,
      _ => {}
    }
    Reply::Taken
  }
}

/// A window that asks.
pub trait AskHost: Host + Sized {
  type Answer: Clone + 'static;

  fn asked(&mut self) -> &mut Asked<Self::Answer>;

  /// The user said yes.
  fn agreed(&mut self, answer: Self::Answer, window: &mut Window, cx: &mut Context<Self>);
}

/// One of the two buttons. `chosen` is the one Enter presses.
fn choice<V: AskHost>(
  host: &mut V,
  t: &Theme,
  (yes, label, chosen): (bool, &'static str, bool),
  cx: &Context<V>,
) -> AnyElement {
  let key = if yes { "ask:yes" } else { "ask:no" };
  let (hover, press) = hp(host, key);
  let ring = host.motion().spring(
    Key::new(key).join(".ring"),
    f32::from(u8::from(chosen)),
    SpringCfg::SNAPPY,
  );
  let (body, ink) = if yes {
    (mix(t.danger, t.text, hover * 0.12), t.on_danger)
  } else {
    (mix(t.field, t.row, hover), t.text)
  };
  let button = div()
    .id(key)
    .flex_1()
    .h(px(32.))
    .flex()
    .items_center()
    .justify_center()
    .rounded(px(7.))
    .bg(body)
    .text_color(ink)
    .child(label)
    .on_click(cx.listener(move |this, _, window, cx| {
      if !yes {
        this.asked().shut();
      } else if let Some(act) = this.asked().yes() {
        this.agreed(act, window, cx);
      }
      cx.notify();
    }));
  let button = interactive(key, button, cx);
  // Around the button, with a gap: it says where Enter goes.
  let around = div()
    .flex_1()
    .flex()
    .p(px(2.))
    .rounded(px(10.))
    .border_1()
    .border_color(t.text.opacity(ring.clamp(0.0, 1.0) * 0.7))
    .child(button);
  layer(around)
    .scale(press_scale(press, 0.035))
    .into_any_element()
}

/// The question, over everything of the window below `top`: above that the
/// window can still be moved and closed. Draw it last.
pub fn question<V: AskHost>(
  host: &mut V,
  t: &Theme,
  top: f32,
  cx: &Context<V>,
) -> Option<AnyElement> {
  let (open, no) = (host.asked().open, host.asked().no);
  let now = host.asked().now.clone()?;
  let spring = if open {
    SpringCfg::DEFAULT
  } else {
    SpringCfg::SNAPPY
  };
  let to = f32::from(u8::from(open));
  let there = host.motion().spring_from("ask", 0.0, to, spring);
  if there < 0.005 && !open {
    host.motion().forget("ask");
    host.asked().now = None;
    return None;
  }
  let seen = there.clamp(0.0, 1.0);
  let buttons = [(false, "Cancel", no), (true, now.yes, !no)];
  let buttons = buttons.map(|b| choice(host, t, b, cx));
  let mut words = div().flex().flex_col().gap(px(4.)).text_color(t.dim);
  for line in now.words {
    words = words.child(div().line_height(px(18.)).child(line));
  }
  let card = div()
    .id("ask")
    .w(px(WIDE))
    .p(px(20.))
    .flex()
    .flex_col()
    .gap(px(18.))
    .rounded(px(14.))
    .bg(t.raised)
    .border_1()
    .border_color(t.edge)
    .shadow(vec![crate::shadow(t.shadow, 1.0)])
    .text_color(t.text)
    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    .child(
      div()
        .flex()
        .gap(px(14.))
        .child(
          div()
            .flex_none()
            .size(px(36.))
            .rounded(px(10.))
            .bg(t.danger.opacity(0.16))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(now.glyph, 20.0, t.danger)),
        )
        .child(
          div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
              div()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(now.title),
            )
            .child(words),
        ),
    )
    .child(div().flex().gap(px(6.)).children(buttons));
  let card = layer(card)
    .scale(0.94 + 0.06 * there)
    .offset(0.0, (1.0 - there) * 10.0)
    .opacity(seen);
  let dark = gpui::black().opacity(if t.is_dark() { 0.42 } else { 0.22 } * seen);
  let all = div()
    .id("ask-all")
    .absolute()
    .left_0()
    .right_0()
    .bottom_0()
    .top(px(top))
    .flex()
    .items_center()
    .justify_center()
    .bg(dark)
    .child(card);
  // On its way out it is in nobody's way.
  let all = if open {
    all.occlude().on_mouse_down(
      MouseButton::Left,
      cx.listener(|this, _, _, cx| {
        this.asked().shut();
        cx.notify();
      }),
    )
  } else {
    all
  };
  Some(all.into_any_element())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn asked() -> Asked<u8> {
    let mut asked = Asked::default();
    asked.ask(Question {
      glyph: "trash",
      title: "Sure?".into(),
      words: Vec::new(),
      yes: "Delete",
      act: 7,
    });
    asked
  }

  #[test]
  fn enter_is_a_yes_once_and_escape_a_no() {
    let mut a = asked();
    assert_eq!(a.key("enter", false), Reply::Yes(7));
    assert_eq!(a.key("enter", false), Reply::Ignored);
    assert_eq!(a.yes(), None);
    let mut a = asked();
    assert_eq!(a.key("escape", false), Reply::Taken);
    assert!(!a.is_open() && a.yes().is_none());
  }

  #[test]
  fn a_key_still_held_from_before_is_no_answer() {
    let mut a = asked();
    assert_eq!(a.key("enter", true), Reply::Taken);
    assert!(a.is_open());
  }

  #[test]
  fn the_other_button_is_reached_by_keys_and_no_key_gets_past() {
    let mut a = asked();
    assert_eq!(a.key("delete", false), Reply::Taken);
    assert_eq!(a.key("tab", false), Reply::Taken);
    assert_eq!(a.key("enter", false), Reply::Taken, "that was Cancel");
    assert!(!a.is_open());
  }
}
