//! Pictures and titles taken by hand where they are seen: the one that is
//! chosen has a line around it. It is moved by its middle, made larger or
//! smaller by its corners, and cut by its sides.

use editor_core::place::{Lines, fitting};
use editor_core::{Clip, Lane, Place, Rect, Side, plan};
use gpui::{
  AnyElement, Bounds, Context, CursorStyle, IntoElement, MouseDownEvent, ParentElement as _,
  Pixels, Point, Styled as _, Window, canvas, div, fill, outline, point, px, size,
};
use lithe::SpringCfg;

use crate::app::Editor;

/// So close to a handle it is taken.
const REACH: f32 = 11.0;
/// So close the frame's edges and middle catch what is moved.
const CATCH: f32 = 7.0;
/// So far the hand goes before a press is a drag.
const DRAG: f32 = 3.0;

/// What of a picture is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
  Body,
  /// Whether it is the one at the right, and at the bottom.
  Corner(bool, bool),
  Side(Side),
}

#[derive(Clone, Debug)]
pub struct Hold {
  clip: u32,
  part: Part,
  from: Point<Pixels>,
  /// Where it was, and where it is now.
  was: Place,
  now: Place,
  moved: bool,
  lines: Lines,
}

/// Where the handles of a picture are, and what each does. Those past the
/// frame's edges are drawn at them, so that they can be taken.
fn handles(r: Rect, frame: (f32, f32), cuts: bool) -> Vec<(Part, (f32, f32))> {
  let away = 5.0_f32;
  let inside = |v: f32, long: f32| v.clamp(away.min(long / 2.0), (long - away).max(long / 2.0));
  let at = |x: f32, y: f32| (inside(x, frame.0), inside(y, frame.1));
  let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
  let mut all = vec![
    (Part::Corner(false, false), at(r.x, r.y)),
    (Part::Corner(true, false), at(r.right(), r.y)),
    (Part::Corner(false, true), at(r.x, r.bottom())),
    (Part::Corner(true, true), at(r.right(), r.bottom())),
  ];
  // Not where they would be on top of the corners.
  let room = 4.0 * REACH;
  if cuts && r.h > room {
    all.push((Part::Side(Side::Left), at(r.x, cy)));
    all.push((Part::Side(Side::Right), at(r.right(), cy)));
  }
  if cuts && r.w > room {
    all.push((Part::Side(Side::Top), at(cx, r.y)));
    all.push((Part::Side(Side::Bottom), at(cx, r.bottom())));
  }
  all
}

fn cursor(part: Part) -> CursorStyle {
  match part {
    Part::Body => CursorStyle::Arrow,
    Part::Corner(right, bottom) if right == bottom => CursorStyle::ResizeUpLeftDownRight,
    Part::Corner(..) => CursorStyle::ResizeUpRightDownLeft,
    Part::Side(Side::Left | Side::Right) => CursorStyle::ResizeLeftRight,
    Part::Side(Side::Top | Side::Bottom) => CursorStyle::ResizeUpDown,
  }
}

impl Editor {
  /// Where the frame is on the stage, in the window's points.
  fn frame_at(&self) -> Bounds<Pixels> {
    let stage = self.stage_cell.get();
    let room = (f32::from(stage.size.width), f32::from(stage.size.height));
    let (w, h) = fitting(plan::frame(&self.project, 0).size, room);
    Bounds::new(
      stage.origin + point(px((room.0 - w) / 2.0), px((room.1 - h) / 2.0)),
      size(px(w), px(h)),
    )
  }

  /// How large all of a clip's picture is at a scale of 1, in such a frame.
  /// None before a title was drawn.
  pub fn whole(&self, c: &Clip, frame: (f32, f32)) -> Option<(f32, f32)> {
    if c.title.is_some() {
      let (w, h) = self.titles.get(&c.id)?;
      return Some((w * frame.0, h * frame.1));
    }
    let (w, h, _) = self.project.source(c.source)?.facts.video?;
    Some(fitting((w, h), frame))
  }

  /// The one clip with a picture that is chosen, if it is seen now.
  fn held_clip(&self) -> Option<&Clip> {
    let pictures = self.pictures(&self.selected);
    let [id] = pictures.as_slice() else {
      return None;
    };
    self.project.seen_at(self.at).find(|c| c.id == *id)
  }

  /// The clips with pictures among these.
  pub fn pictures(&self, ids: &[u32]) -> Vec<u32> {
    let is_picture = |id: &u32| {
      let found = self.project.clip(*id);
      found.is_some_and(|(t, _)| t.lane == Lane::Video)
    };
    ids.iter().copied().filter(is_picture).collect()
  }

  /// Where a clip's picture is now, in the frame's points, as it is held.
  fn place_of(&self, c: &Clip) -> Place {
    let held = self.hold.as_ref().filter(|h| h.clip == c.id);
    held.map_or(c.place, |h| h.now).sane()
  }

  /// What is under the hand: a handle of the chosen one, or the highest
  /// picture there.
  fn on_stage(&self, at: Point<Pixels>) -> Option<(u32, Part)> {
    let f = self.frame_at();
    let frame = (f32::from(f.size.width), f32::from(f.size.height));
    let at = (f32::from(at.x - f.origin.x), f32::from(at.y - f.origin.y));
    if let Some(c) = self.held_clip()
      && let Some(whole) = self.whole(c, frame)
    {
      let r = self.place_of(c).rect(whole, frame);
      let far = |p: (f32, f32)| (p.0 - at.0).abs().max((p.1 - at.1).abs());
      let near = handles(r, frame, c.title.is_none())
        .into_iter()
        .filter(|(_, p)| far(*p) <= REACH)
        .min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
      if let Some((part, _)) = near {
        return Some((c.id, part));
      }
    }
    let in_frame = Rect {
      x: 0.0,
      y: 0.0,
      w: frame.0,
      h: frame.1,
    };
    let mut seen = self.project.seen_at(self.at);
    let found = seen.find(|c| {
      let whole = self.whole(c, frame);
      whole.is_some_and(|w| self.place_of(c).rect(w, frame).holds(at)) && in_frame.holds(at)
    });
    found.map(|c| (c.id, Part::Body))
  }

  pub fn stage_pressed(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    let Some((clip, part)) = self.on_stage(e.position) else {
      self.selected.clear();
      return cx.notify();
    };
    let Some(was) = self.project.clip(clip).map(|(_, c)| c.clone()) else {
      return;
    };
    if e.click_count == 2 && was.title.is_some() {
      self.name_now = true;
      return cx.notify();
    }
    // What fills the frame is chosen first and moved next: a press on a video
    // to choose it mustn't push it aside.
    let f = self.frame_at();
    let frame = (f32::from(f.size.width), f32::from(f.size.height));
    let fills = self
      .whole(&was, frame)
      .is_some_and(|w| was.place.sane().rect(w, frame).covers(frame));
    let chosen = self.selected.contains(&clip);
    if !chosen {
      self.selected = vec![clip];
    }
    if chosen || !fills {
      self.hold = Some(Hold {
        clip,
        part,
        from: e.position,
        was: was.place.sane(),
        now: was.place.sane(),
        moved: false,
        lines: (None, None),
      });
    }
    cx.notify();
  }

  /// The hand moves with a picture. Shift lets it go anywhere.
  pub fn hold_moved(&mut self, at: Point<Pixels>, free: bool, cx: &mut Context<Self>) {
    let f = self.frame_at();
    let frame = (f32::from(f.size.width), f32::from(f.size.height));
    let Some(hold) = self.hold.clone() else {
      return;
    };
    let by = (f32::from(at.x - hold.from.x), f32::from(at.y - hold.from.y));
    if !hold.moved && by.0.abs().max(by.1.abs()) <= DRAG {
      return;
    }
    let found = self.project.clip(hold.clip);
    let Some(whole) = found.and_then(|(_, c)| self.whole(c, frame)) else {
      return;
    };
    let near = if free || !self.snapping { 0.0 } else { CATCH };
    let (now, lines) = match hold.part {
      Part::Body => hold.was.moved(by, whole, frame, near),
      Part::Corner(right, bottom) => hold.was.resized((right, bottom), by, whole, frame, near),
      Part::Side(side) => (hold.was.cut(side, by, whole, frame), (None, None)),
    };
    self.hold = Some(Hold {
      now,
      lines,
      moved: true,
      ..hold
    });
    let mut p = self.project.clone();
    p.change_only(&[hold.clip], |c| c.place = now);
    self.tell(editor_core::wire::Tell::Project(p));
    cx.notify();
  }

  pub fn hold_let_go(&mut self, cx: &mut Context<Self>) {
    let Some(hold) = self.hold.take() else { return };
    if hold.moved {
      self.change(|p| p.change_only(&[hold.clip], |c| c.place = hold.now), cx);
    }
    cx.notify();
  }

  /// Puts the chosen pictures somewhere in the frame.
  pub fn put(&mut self, how: fn(Place, (f32, f32), (f32, f32)) -> Place, cx: &mut Context<Self>) {
    let (w, h) = plan::frame(&self.project, 0).size;
    let frame = (w as f32, h as f32);
    let mut places = Vec::new();
    for id in self.pictures(&self.targets()) {
      let Some((_, c)) = self.project.clip(id) else {
        continue;
      };
      if let Some(whole) = self.whole(c, frame) {
        places.push((id, how(c.place.sane(), whole, frame)));
      }
    }
    self.change(
      |p| {
        for (id, place) in places {
          p.change_only(&[id], |c| c.place = place);
        }
      },
      cx,
    );
  }

  /// The line around the chosen picture and its handles, over the stage.
  pub fn hold_marks(&mut self, window: &Window) -> Option<AnyElement> {
    let held = self.held_clip()?.clone();
    let place = self.frame_at();
    let frame = (f32::from(place.size.width), f32::from(place.size.height));
    let whole = self.whole(&held, frame)?;
    let shown = self.place_of(&held).rect(whole, frame);
    let seen = self
      .m
      .spring_from(("held", held.id), 0.0, 1.0, SpringCfg::SNAPPY)
      .clamp(0.0, 1.0);
    let origin = place.origin - self.stage_cell.get().origin;
    let handles = handles(shown, frame, held.title.is_none());
    if self.stage_cell.get().contains(&window.mouse_position()) {
      self.hint = Some(if held.title.is_some() {
        "Drag to move, a corner to resize • Double-click to change the words"
      } else {
        "Drag to move, a corner to resize, a side to cut it off"
      });
    }
    let accent = self.theme.accent;
    let lines = self.hold.as_ref().map_or((None, None), |h| h.lines);
    let marks: Vec<(Part, (f32, f32))> = handles.clone();
    let drawn = canvas(
      |_, _, _| {},
      move |stage, (), window, _| {
        let corner = stage.origin + origin;
        let to = |x: f32, y: f32, w: f32, h: f32| {
          Bounds::new(corner + point(px(x), px(y)), size(px(w), px(h)))
        };
        let dark = gpui::black().opacity(0.45 * seen);
        let line = |b, color| outline(b, color, gpui::BorderStyle::Solid);
        window.paint_quad(line(
          to(shown.x - 1.0, shown.y - 1.0, shown.w + 2.0, shown.h + 2.0),
          dark,
        ));
        window.paint_quad(line(
          to(shown.x, shown.y, shown.w, shown.h),
          accent.opacity(seen),
        ));
        if let Some(x) = lines.0 {
          let x = x.min(frame.0 - 1.0);
          window.paint_quad(fill(to(x, 0.0, 1.0, frame.1), accent));
        }
        if let Some(y) = lines.1 {
          let y = y.min(frame.1 - 1.0);
          window.paint_quad(fill(to(0.0, y, frame.0, 1.0), accent));
        }
        for (part, (x, y)) in marks {
          let (w, h): (f32, f32) = match part {
            Part::Side(Side::Left | Side::Right) => (5.0, 18.0),
            Part::Side(_) => (18.0, 5.0),
            _ => (10.0, 10.0),
          };
          let round = |b, by: f32, color| fill(b, color).corner_radii(px(by));
          let least = w.min(h) / 2.0;
          let (left, top) = (x - w / 2.0, y - h / 2.0);
          let under = to(left - 1.0, top - 1.0, w + 2.0, h + 2.0);
          window.paint_quad(round(under, least + 1.0, dark));
          window.paint_quad(round(
            to(left, top, w, h),
            least,
            gpui::white().opacity(seen),
          ));
        }
      },
    )
    .absolute()
    .inset_0();
    // What the pointer looks like over each.
    let hands = handles.into_iter().map(|(part, (x, y))| {
      div()
        .absolute()
        .left(origin.x + px(x - REACH))
        .top(origin.y + px(y - REACH))
        .size(px(2.0 * REACH))
        .cursor(cursor(part))
    });
    Some(
      div()
        .absolute()
        .inset_0()
        .child(drawn)
        .children(hands)
        .into_any_element(),
    )
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn handles_can_always_be_taken() {
    let frame = (800.0, 450.0);
    // Twice as large as the frame: all are at its edges.
    let r = Rect {
      x: -400.0,
      y: -225.0,
      w: 1600.0,
      h: 900.0,
    };
    let all = handles(r, frame, true);
    assert_eq!(all.len(), 8);
    let inside = |(x, y): (f32, f32)| (0.0..=800.0).contains(&x) && (0.0..=450.0).contains(&y);
    assert!(all.iter().all(|(_, p)| inside(*p)), "{all:?}");
    // A small one keeps only its corners; a title is never cut.
    let small = Rect {
      x: 10.0,
      y: 10.0,
      w: 30.0,
      h: 20.0,
    };
    assert_eq!(handles(small, frame, true).len(), 4);
    assert_eq!(handles(r, frame, false).len(), 4);
  }
}
