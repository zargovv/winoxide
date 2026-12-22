//! The parts of the path on their way into its text, and out of it. Only this
//! is drawn meanwhile, from exactly where the parts are to exactly where the
//! field writes the text, and only once it is there does the other take its
//! place: at no time are there two of them. So it is painted, not laid out,
//! which would move it by whole pixels.

use gpui::{
  App, Bounds, ContentMask, Hsla, IntoElement, PathBuilder, Pixels, Point, SharedString,
  Styled as _, TextAlign, TextRun, TruncateFrom, Window, canvas, fill, font, point, px, size,
};
use lithe::mix;
use look::{FONT, Theme};

use crate::address::{ramp, span};
use crate::chrome::{ABOVE, BETWEEN, CRUMB};

/// Where the field's text begins, and where the parts do.
pub const TEXT: f32 = 10.0;
const PARTS: f32 = 4.0;
/// The field's line, from its top.
const LINE: f32 = 6.0;
const TALL: f32 = 18.0;
/// The chevron's box, and its corners in it, as in its picture.
const SIGN: f32 = 12.0;
const CHEVRON: [(f32, f32); 3] = [(4.8, 3.3), (7.5, 6.0), (4.8, 8.7)];
/// Nearer than this, nobody sees one take the other's place.
const NEAR: f32 = 0.2;

/// A part of the path: where it is as a part, and where in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
  name: String,
  part: f32,
  text: f32,
  /// How much of it is seen as a part, and how wide it is in the text.
  cut: f32,
  wide: f32,
  /// The chevron before it, and its backslash.
  slash: Option<(f32, f32)>,
  /// One of those behind the "…".
  hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
  segs: Vec<Seg>,
  /// What is only in the text: the backslash of a disk by itself.
  rest: String,
  /// All of the text, and how far the field has scrolled along it.
  whole: f32,
  scrolled: f32,
}

impl Fold {
  /// `widths` are the parts' own, `folded` how many are behind the "…", and
  /// `scrolled` how far the field is along its text. Nothing where the names
  /// aren't in the text.
  pub fn new(
    names: &[String],
    widths: &[f32],
    text: &str,
    folded: usize,
    scrolled: f32,
    wide: impl Fn(&str) -> f32,
  ) -> Option<Self> {
    let whole = wide(text);
    let at = |i: usize| TEXT - scrolled + wide(&text[..i]);
    let mut segs = Vec::new();
    let mut from = 0;
    let mut part = PARTS;
    if folded > 0 {
      part += ABOVE + SIGN;
    }
    for (i, (name, own)) in names.iter().zip(widths).enumerate() {
      let start = from + text.get(from..)?.find(name.as_str())?;
      from = start + name.len();
      let hidden = i < folded;
      segs.push(Seg {
        part: part + CRUMB / 2.0,
        text: at(start),
        cut: own - CRUMB,
        wide: wide(name),
        slash: (i > 0 && start > 0).then(|| (part - BETWEEN, at(start - 1))),
        name: name.clone(),
        hidden,
      });
      if !hidden {
        part += own + BETWEEN;
      }
    }
    // Those behind the "…" come in from beyond the field's edge, as written:
    // out of one spot they would all be on top of each other.
    let first = segs.iter().find(|s| !s.hidden);
    let away = first.map_or(0.0, |s| s.text - s.part + BETWEEN);
    for s in segs.iter_mut().filter(|s| s.hidden) {
      s.part = s.text - away;
      s.slash = s.slash.map(|(_, slash)| (slash - away, slash));
    }
    Some(Self {
      segs,
      rest: text.get(from..)?.to_string(),
      whole,
      scrolled,
    })
  }

  /// Whether it is where it goes, and what is drawn there can take over.
  pub fn is_there(&self, p: f32, typing: bool) -> bool {
    let far = self.segs.iter().map(|s| (s.text - s.part).abs());
    let far = far.fold(1.0 / NEAR, f32::max);
    (p - f32::from(u8::from(typing))).abs() * far < NEAR
  }

  /// `p` is 0 as parts and 1 as text. `chosen`: all of the text is, or was.
  pub fn draw(self, p: f32, chosen: bool, t: &Theme) -> impl IntoElement + use<> {
    let t = *t;
    canvas(
      |_, _, _| {},
      move |bounds, (), window, cx| {
        let inner = Bounds {
          origin: bounds.origin + point(px(TEXT), px(0.)),
          size: size(bounds.size.width - px(TEXT * 2.0), bounds.size.height),
        };
        window.with_content_mask(Some(ContentMask { bounds: inner }), |window| {
          self.paint(bounds.origin, p, chosen, &t, window, cx);
        });
      },
    )
    .absolute()
    .inset_0()
  }

  fn paint(
    &self,
    at: Point<Pixels>,
    p: f32,
    chosen: bool,
    t: &Theme,
    window: &mut Window,
    cx: &mut App,
  ) {
    let on_way = |from: f32, to: f32| from + (to - from) * p;
    // The choice runs along under the names as they come together.
    if chosen && let Some(last) = self.segs.last() {
      let ends = on_way(last.part + last.cut, TEXT - self.scrolled + self.whole);
      let from = TEXT - self.scrolled * p;
      let reach = (ends - from) * ramp(p, 0.0, 0.9);
      window.paint_quad(fill(
        Bounds {
          origin: at + point(px(from), px(LINE)),
          size: size(px(reach.max(0.0)), px(TALL)),
        },
        t.accent.opacity(0.35 * ramp(p, 0.0, 0.5)),
      ));
    }
    let dots = span("…", window);
    let mut write = |what: &str, x: f32, ink: Hsla, room: Option<f32>| {
      if ink.a < 0.004 {
        return;
      }
      let run = TextRun {
        len: what.len(),
        font: font(FONT),
        color: ink,
        ..TextRun::default()
      };
      let what = SharedString::from(what.to_string());
      let text = window.text_system();
      let what = match room {
        Some(room) if p < 1.0 => {
          let mut wrapper = text.line_wrapper(font(FONT), px(13.));
          let runs = std::slice::from_ref(&run);
          let from = TruncateFrom::End;
          wrapper.truncate_line(what, px(room), "…", runs, from).0
        }
        _ => what,
      };
      let run = TextRun {
        len: what.len(),
        ..run
      };
      let line = text.shape_line(what, px(13.), &[run], None);
      let at = at + point(px(x), px(LINE));
      let _ = line.paint(at, px(TALL), TextAlign::Left, None, window, cx);
    };
    let last = self.segs.len().saturating_sub(1);
    // Those from behind the "…" show as they leave it.
    let out = |hidden: bool| if hidden { ramp(p, 0.25, 0.7) } else { 1.0 };
    let mut signs = Vec::new();
    for (i, s) in self.segs.iter().enumerate() {
      let from = if i == last { t.text } else { t.dim };
      let ink = mix(from, t.text, p).opacity(out(s.hidden));
      // A name too long for a part gets the rest of its letters on the way.
      let room = (s.cut < s.wide).then(|| on_way(s.cut, s.wide));
      write(&s.name, on_way(s.part, s.text), ink, room);
      if let Some((chevron, slash)) = s.slash {
        // The first one shown stands behind the "…" itself.
        let ink = mix(t.faint, t.text, p).opacity(out(s.hidden));
        let written = ramp(p, 0.88, 1.0);
        write(
          r"\",
          on_way(chevron + 3.0, slash),
          ink.opacity(written),
          None,
        );
        signs.push((on_way(chevron, slash), ink.opacity(1.0 - written)));
      }
    }
    if let Some(end) = self.segs.last() {
      let x = on_way(end.part, end.text) + end.wide;
      write(&self.rest, x, t.text.opacity(ramp(p, 0.4, 1.0)), None);
    }
    if self.segs.iter().any(|s| s.hidden) {
      let x = PARTS + (ABOVE - dots) / 2.0;
      write("…", x, t.dim.opacity(1.0 - ramp(p, 0.0, 0.3)), None);
    }
    for (x, ink) in signs {
      sign(at + point(px(x), px(9.)), p, ink, window);
    }
  }
}

/// A chevron that straightens into a backslash: its upper arm falls over to
/// the side, and the tip flattens.
fn sign(at: Point<Pixels>, p: f32, ink: Hsla, window: &mut Window) {
  if ink.a < 0.004 {
    return;
  }
  let p = p.clamp(0.0, 1.0);
  let way = |from: (f32, f32), to: (f32, f32), p: f32| {
    (from.0 + (to.0 - from.0) * p, from.1 + (to.1 - from.1) * p)
  };
  let [top, tip, low] = CHEVRON;
  let (top, low) = (way(top, SLASH[0], p), way(low, SLASH[1], p));
  // Straight well before it is upright, or it looks like a bracket halfway.
  let tip = way(tip, way(top, low, 0.5), ramp(p, 0.0, 0.55));
  let on = |(x, y): (f32, f32)| at + point(px(x), px(y));
  let mut path = PathBuilder::stroke(px(0.95));
  path.move_to(on(top));
  path.line_to(on(tip));
  path.line_to(on(low));
  if let Ok(path) = path.build() {
    window.paint_path(path, ink);
  }
}

/// The font's backslash, from where it is written.
const SLASH: [(f32, f32); 2] = [(0.4, 1.2), (4.6, 11.6)];

#[cfg(test)]
mod tests {
  use super::*;
  use crate::chrome::CRUMB_MAX;

  /// Every letter 7 wide.
  fn fold(names: &[&str], text: &str, folded: usize, scrolled: f32) -> Option<Fold> {
    let names: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
    let wide = |s: &str| s.chars().count() as f32 * 7.0;
    let widths: Vec<f32> = names
      .iter()
      .map(|n| (wide(n) + CRUMB).min(CRUMB_MAX))
      .collect();
    Fold::new(&names, &widths, text, folded, scrolled, wide)
  }

  #[test]
  fn each_name_goes_to_where_it_is_written() {
    let f = fold(&["C:", "ab", "a"], r"C:\ab\a", 0, 0.0).expect("they are in it");
    let at: Vec<f32> = f.segs.iter().map(|s| s.text).collect();
    assert_eq!(at, [10.0, 31.0, 52.0]);
    let parts: Vec<f32> = f.segs.iter().map(|s| s.part).collect();
    assert_eq!(parts, [11.0, 51.0, 91.0]);
    assert_eq!(f.rest, "");
    assert!(f.is_there(0.0, false) && f.is_there(1.0, true));
    assert!(!f.is_there(0.9, true));
  }

  #[test]
  fn a_disk_has_its_backslash_in_the_text_only() {
    let f = fold(&["C:"], r"C:\", 0, 0.0).expect("it is in it");
    assert_eq!(f.rest, r"\");
  }

  #[test]
  fn those_without_room_come_in_as_they_are_written() {
    let f = fold(&["C:", "ab", "cd"], r"C:\ab\cd", 2, 0.0).expect("they are in it");
    let [far, near, shown] = &f.segs[..] else {
      unreachable!("there are three")
    };
    assert_eq!(shown.part, PARTS + ABOVE + BETWEEN + CRUMB / 2.0);
    assert_eq!(near.part - far.part, near.text - far.text);
    assert!(near.part + near.wide < shown.part - BETWEEN);
  }

  #[test]
  fn a_scrolled_text_is_met_where_it_is() {
    let f = fold(&["C:", "ab"], r"C:\ab", 0, 12.0).expect("they are in it");
    assert_eq!(f.segs[0].text, TEXT - 12.0);
  }

  #[test]
  fn another_text_has_none() {
    assert_eq!(fold(&["C:", "ab"], "Downloads", 0, 0.0), None);
  }
}
