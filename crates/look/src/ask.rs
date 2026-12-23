//! A question over a window, for what can't be taken back. It is the window's
//! own: nothing else of it can be used until there is an answer, and a press
//! beside it is a no. It can have a second way to go on, such as closing
//! without saving.

use gpui::{
  AnyElement, Context, InteractiveElement as _, IntoElement as _, MouseButton, ParentElement as _,
  SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use lithe::widgets::icon;
use lithe::{Host, Key, SpringCfg, hp, interactive, layer, mix, press_scale};

use crate::{Theme, Tone};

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
  /// Another way to go on, and what it is called.
  pub other: Option<(&'static str, A)>,
  /// [`Tone::Danger`] if the yes is what can't be taken back.
  pub tone: Tone,
}

/// The buttons, from the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
  No,
  Other,
  Yes,
}

/// The question of a window, open or on its way out.
#[derive(Debug)]
pub struct Asked<A> {
  now: Option<Question<A>>,
  open: bool,
  /// The button Enter presses.
  chosen: Pick,
}

impl<A> Default for Asked<A> {
  fn default() -> Self {
    Self {
      now: None,
      open: false,
      chosen: Pick::Yes,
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
      chosen: Pick::Yes,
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
    self.press(Pick::Yes)
  }

  /// The other way, once.
  pub fn other(&mut self) -> Option<A> {
    self.press(Pick::Other)
  }

  fn press(&mut self, pick: Pick) -> Option<A> {
    let open = std::mem::take(&mut self.open);
    let now = self.now.as_ref().filter(|_| open)?;
    match pick {
      Pick::No => None,
      Pick::Other => now.other.as_ref().map(|(_, act)| act.clone()),
      Pick::Yes => Some(now.act.clone()),
    }
  }

  /// The button `by` further to the right.
  fn step(&mut self, by: isize) {
    let other = self.now.as_ref().is_some_and(|n| n.other.is_some());
    let all: &[Pick] = if other {
      &[Pick::No, Pick::Other, Pick::Yes]
    } else {
      &[Pick::No, Pick::Yes]
    };
    let at = all.iter().position(|p| *p == self.chosen).unwrap_or(0);
    let to = (at as isize + by).rem_euclid(all.len() as isize);
    self.chosen = all[to as usize];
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
      "enter" | "space" => {
        return self.press(self.chosen).map_or(Reply::Taken, Reply::Yes);
      }
      "tab" | "right" => self.step(1),
      "left" => self.step(-1),
      _ => {}
    }
    Reply::Taken
  }
}

/// A window that asks.
pub trait AskHost: Host + Sized {
  type Answer: Clone + 'static;

  fn asked(&mut self) -> &mut Asked<Self::Answer>;

  /// The user said yes, or chose the other way.
  fn agreed(&mut self, answer: Self::Answer, window: &mut Window, cx: &mut Context<Self>);
}

/// One of the buttons. `chosen` is the one Enter presses.
fn choice<V: AskHost>(
  host: &mut V,
  t: &Theme,
  (pick, label, tone, chosen): (Pick, &'static str, Tone, bool),
  cx: &Context<V>,
) -> AnyElement {
  let key = match pick {
    Pick::No => "ask:no",
    Pick::Other => "ask:other",
    Pick::Yes => "ask:yes",
  };
  let (hover, press) = hp(host, key);
  let ring = host.motion().spring(
    Key::new(key).join(".ring"),
    f32::from(u8::from(chosen)),
    SpringCfg::SNAPPY,
  );
  let (body, ink) = match tone {
    Tone::Danger => (mix(t.danger, t.text, hover * 0.12), t.on_danger),
    Tone::Primary => (mix(t.accent, t.text, hover * 0.12), t.on_accent()),
    Tone::Quiet => (mix(t.field, t.row, hover), t.text),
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
      if let Some(act) = this.asked().press(pick) {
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

/// What is said, and the buttons under it.
fn card<A>(t: &Theme, now: Question<A>, buttons: Vec<AnyElement>) -> gpui::Stateful<gpui::Div> {
  let mark = if now.tone == Tone::Danger {
    t.danger
  } else {
    t.accent
  };
  let mut words = div().flex().flex_col().gap(px(4.)).text_color(t.dim);
  for line in now.words {
    words = words.child(div().line_height(px(18.)).child(line));
  }
  div()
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
            .bg(mark.opacity(0.16))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(now.glyph, 20.0, mark)),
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
    .child(div().flex().gap(px(6.)).children(buttons))
}

/// The question, over everything of the window below `top`: above that the
/// window can still be moved and closed. Draw it last.
pub fn question<V: AskHost>(
  host: &mut V,
  t: &Theme,
  top: f32,
  cx: &Context<V>,
) -> Option<AnyElement> {
  let (open, chosen) = (host.asked().open, host.asked().chosen);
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
  let other = now.other.as_ref().map(|(label, _)| *label);
  let buttons = [
    Some((Pick::No, "Cancel", Tone::Quiet)),
    other.map(|label| (Pick::Other, label, Tone::Quiet)),
    Some((Pick::Yes, now.yes, now.tone)),
  ];
  let buttons: Vec<AnyElement> = buttons
    .into_iter()
    .flatten()
    .map(|(pick, label, tone)| choice(host, t, (pick, label, tone, pick == chosen), cx))
    .collect();
  let card = card(t, now, buttons);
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
      other: None,
      tone: Tone::Danger,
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

  #[test]
  fn there_can_be_another_way_to_go_on() {
    let mut a = asked();
    let two = |a: &mut Asked<u8>| {
      let question = a.now.take().expect("asked");
      a.ask(Question {
        other: Some(("Keep both", 9)),
        ..question
      });
    };
    two(&mut a);
    assert_eq!(a.key("left", false), Reply::Taken);
    assert_eq!(a.key("enter", false), Reply::Yes(9));
    assert_eq!(a.other(), None, "once");
    let mut a = asked();
    two(&mut a);
    assert_eq!(a.key("right", false), Reply::Taken, "round to Cancel");
    assert_eq!(a.key("enter", false), Reply::Taken);
    assert!(!a.is_open());
    let mut a = asked();
    assert_eq!(a.other(), None, "there is none");
  }
}
