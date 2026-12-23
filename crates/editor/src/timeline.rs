//! The timeline: a ruler, picture tracks above sound tracks, and the clips on
//! them. Clips are moved, trimmed and chosen by hand; the playhead is
//! dragged along the ruler.

use editor_core::{Clip, Edge, Lane, Project, SECOND, Us};
use gpui::{
  AnyElement, Bounds, Context, CursorStyle, Hsla, InteractiveElement as _, IntoElement,
  MouseButton, MouseDownEvent, ParentElement as _, PathBuilder, Pixels, Point, ScrollEvent,
  StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px, size,
};
use lithe::widgets::icon;
use lithe::{Key, SpringCfg, video};

use crate::app::Editor;
use crate::view::{NEAR, View, clock, seconds};

pub const RULER: f32 = 26.0;
pub const LANE_W: f32 = 48.0;
const VIDEO_H: f32 = 62.0;
const AUDIO_H: f32 = 48.0;
const GAP: f32 = 4.0;
/// So far the pointer goes before a press is a drag.
const DRAG: f32 = 3.0;
/// The view's way to where it is going: along, and in scale.
const GLIDE: &str = "view:along";
const ZOOM: &str = "view:zoom";

/// A track as drawn: which one, and where.
#[derive(Clone, Copy, Debug)]
pub struct Row {
  pub track: usize,
  pub lane: Lane,
  pub y: f32,
  pub h: f32,
}

/// What the hand holds.
#[derive(Clone, Debug)]
pub enum What {
  Scrub,
  Move { ids: Vec<u32>, by: Us, up: isize },
  Trim { id: u32, edge: Edge, by: Us },
}

#[derive(Clone, Debug)]
pub struct Grab {
  pub what: What,
  from: Point<Pixels>,
  moved: bool,
  /// The project as it would be if let go now.
  pub preview: Option<Project>,
}

/// The tracks from the top: pictures, highest first, then sound.
#[must_use]
pub fn rows(p: &Project) -> Vec<Row> {
  let video: Vec<usize> = (0..p.tracks.len())
    .filter(|i| p.tracks[*i].lane == Lane::Video)
    .collect();
  let audio = (0..p.tracks.len()).filter(|i| p.tracks[*i].lane == Lane::Audio);
  let mut y = RULER + GAP;
  let mut out = Vec::new();
  for track in video.into_iter().rev().chain(audio) {
    let lane = p.tracks[track].lane;
    let h = if lane == Lane::Video {
      VIDEO_H
    } else {
      AUDIO_H
    };
    out.push(Row { track, lane, y, h });
    y += h + GAP;
  }
  out
}

fn content_height(rows: &[Row]) -> f32 {
  rows.last().map_or(RULER, |r| r.y + r.h + GAP)
}

/// Moves clips, onto a new track if they go past the last of their kind.
pub fn move_clips(p: &mut Project, ids: &[u32], by: Us, up: isize) {
  let ids = p.with_links(ids);
  let lanes: Vec<(Lane, usize)> = p
    .tracks
    .iter()
    .enumerate()
    .filter(|(_, t)| t.clips.iter().any(|c| ids.contains(&c.id)))
    .map(|(i, t)| (t.lane, i))
    .collect();
  let last_video = p.tracks.iter().rposition(|t| t.lane == Lane::Video);
  let last_audio = p.tracks.iter().rposition(|t| t.lane == Lane::Audio);
  if up > 0
    && lanes
      .iter()
      .any(|(l, i)| *l == Lane::Video && Some(*i) == last_video)
  {
    p.add_track(Lane::Video);
  }
  if up < 0
    && lanes
      .iter()
      .any(|(l, i)| *l == Lane::Audio && Some(*i) == last_audio)
  {
    p.add_track(Lane::Audio);
  }
  p.shift(&ids, by, up);
}

/// Colors of a kind of clip.
fn tint(t: &look::Theme, lane: Lane, c: &Clip) -> Hsla {
  match lane {
    Lane::Video if c.title.is_some() => {
      gpui::hsla(0.11, 0.72, if t.is_dark() { 0.52 } else { 0.45 }, 1.0)
    }
    Lane::Video => t.accent,
    Lane::Audio => gpui::hsla(0.44, 0.55, if t.is_dark() { 0.42 } else { 0.38 }, 1.0),
  }
}

/// What is painted of the timeline, worked out before it is.
#[derive(Default)]
struct Paint {
  quads: Vec<(Bounds<Pixels>, Hsla, f32)>,
  waves: Vec<(Vec<Point<Pixels>>, Hsla)>,
}

impl Editor {
  fn shown_project(&self) -> &Project {
    self
      .grab
      .as_ref()
      .and_then(|g| g.preview.as_ref())
      .unwrap_or(&self.project)
  }

  /// Where each clip is drawn, in seconds: it travels to where it is.
  fn placed(&mut self, c: &Clip) -> (f64, f64) {
    let (a, b) = (seconds(c.start) as f32, seconds(c.end()) as f32);
    let held = self.grab.as_ref().is_some_and(|g| g.preview.is_some());
    let (ka, kb) = (Key::from(("a", c.id)), Key::from(("b", c.id)));
    if held {
      self.m.set(ka, a);
      self.m.set(kb, b);
    }
    let a = self.m.spring(ka, a, SpringCfg::DEFAULT);
    let b = self.m.spring(kb, b, SpringCfg::DEFAULT);
    (f64::from(a), f64::from(b))
  }

  pub fn timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
    let theme = self.theme;
    let shown = self.shown_project().clone();
    let rows = rows(&shown);
    let content = content_height(&rows);
    let tall = (f32::from(window.viewport_size().height) * 0.48).max(160.0);
    let height = content.clamp(140.0, tall);
    self.down = self.down.clamp(0.0, (content - height).max(0.0));
    self.scrolled = self.m.px("tracks:down", self.down, SpringCfg::DEFAULT);
    let width = (f32::from(window.viewport_size().width) - LANE_W).max(100.0);
    let view = self.view;
    let mut paint = Paint::default();
    let clips = self.tracks(&shown, &rows, (width, height), &mut paint);
    self.ruler(&view, width, &mut paint);
    let heads = self.heads(&shown, &rows, height, cx);
    let lanes = div()
      .id("lanes")
      .relative()
      .flex_1()
      .h_full()
      .overflow_hidden()
      .on_mouse_down(MouseButton::Left, cx.listener(Self::pressed))
      .on_mouse_down(MouseButton::Right, cx.listener(Self::asked))
      .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| this.wheel(e, cx)))
      .child(painted(paint))
      .children(marks(&view, width, theme.faint))
      .children(clips)
      .children(playhead(view.x(self.at), width, theme.text))
      .child(self.tracker());
    div()
      .flex_none()
      .h(px(height))
      .w_full()
      .flex()
      .border_t_1()
      .border_color(theme.line)
      .child(heads)
      .child(lanes)
      .into_any_element()
  }

  /// The tracks' bands and their clips, as far as they are in sight.
  fn tracks(
    &mut self,
    shown: &Project,
    rows: &[Row],
    (width, height): (f32, f32),
    paint: &mut Paint,
  ) -> Vec<AnyElement> {
    let theme = self.theme;
    let view = self.view;
    let mut clips = Vec::new();
    for row in rows {
      let top = row.y - self.scrolled;
      if top + row.h < RULER || top > height {
        continue;
      }
      let band = Bounds::new(point(px(0.0), px(top)), size(px(width), px(row.h)));
      paint.quads.push((band, theme.row.opacity(0.5), 6.0));
      let Some(track) = shown.tracks.get(row.track) else {
        continue;
      };
      // Muted or hidden, a track fades rather than switching.
      let quiet = self.m.spring(
        ("muted", track.id),
        f32::from(u8::from(track.muted)),
        SpringCfg::SNAPPY,
      );
      for c in &track.clips {
        let (a, b) = self.placed(c);
        let x0 = ((a - view.left) * f64::from(view.scale)) as f32;
        let x1 = ((b - view.left) * f64::from(view.scale)) as f32;
        if x1 < 0.0 || x0 > width {
          continue;
        }
        let rect = Bounds::new(
          point(px(x0), px(top)),
          size(px((x1 - x0).max(2.0)), px(row.h)),
        );
        let dim = 1.0 - 0.65 * quiet;
        let tone = tint(&theme, row.lane, c);
        paint.quads.push((rect, tone.opacity(0.34 * dim), 6.0));
        if row.lane == Lane::Audio {
          self.wave(c, rect, &view, width, tone.opacity(0.9 * dim), paint);
        }
        clips.push(self.clip(c, row.lane, rect, width, quiet));
      }
    }
    clips
  }

  /// Records where the lanes are, for the hand.
  fn tracker(&self) -> impl IntoElement {
    let entity = self.lanes_cell.clone();
    canvas(move |bounds, _, _| entity.set(bounds), |_, (), _, _| {})
      .absolute()
      .inset_0()
  }

  fn ruler(&self, view: &View, width: f32, paint: &mut Paint) {
    let t = self.theme;
    let (step, ticks) = view.marks();
    let small = step / f64::from(ticks);
    let first = (view.left / small).floor() as i64;
    let last = ((view.left + f64::from(width / view.scale)) / small).ceil() as i64;
    for i in first..=last {
      let x = ((i as f64 * small - view.left) * f64::from(view.scale)) as f32;
      let big = i % i64::from(ticks) == 0;
      let h = if big { 10.0 } else { 5.0 };
      let r = Bounds::new(point(px(x), px(RULER - h)), size(px(1.0), px(h)));
      paint
        .quads
        .push((r, if big { t.dim } else { t.faint }, 0.0));
    }
  }

  /// The sound of an audio clip, as its gain and fades make it.
  fn wave(
    &self,
    c: &Clip,
    rect: Bounds<Pixels>,
    view: &View,
    width: f32,
    color: Hsla,
    paint: &mut Paint,
  ) {
    let Some(wave) = self.voice(c.source, c.stream).and_then(|v| v.wave.clone()) else {
      return;
    };
    let (x0, x1) = (f32::from(rect.left()), f32::from(rect.right()));
    let (from, to) = (x0.max(0.0).floor() as i32, x1.min(width).ceil() as i32);
    if to <= from {
      return;
    }
    let mid = f32::from(rect.top()) + f32::from(rect.size.height) / 2.0;
    let half = f32::from(rect.size.height) / 2.0 - 4.0;
    let gain = 10f32.powf(c.gain / 20.0);
    let per = SECOND / 100;
    let (mut top, mut bottom) = (Vec::new(), Vec::new());
    for column in from..=to {
      let left = column as f32;
      let (begins, ends) = (view.at(left), view.at(left + 1.0));
      let level = c.level(begins) * gain;
      let first = (c.source_time(begins.max(c.start)) / per).max(0) as usize;
      let last = ((c.source_time(ends.min(c.end())) / per).max(0) as usize).max(first + 1);
      let (lo, hi) = wave
        .get(first.min(wave.len())..last.min(wave.len()))
        .unwrap_or_default()
        .iter()
        .fold((0i8, 0i8), |(l, h), (a, b)| (l.min(*a), h.max(*b)));
      // Square roots: quiet sound is still seen, loud sound fills the clip.
      let scale = |v: i8| {
        let v = (f32::from(v) / 127.0 * level).clamp(-1.0, 1.0);
        v.signum() * v.abs().sqrt() * half
      };
      top.push(point(px(left), px(mid - scale(hi).max(0.5))));
      bottom.push(point(px(left), px(mid - scale(lo).min(-0.5))));
    }
    bottom.reverse();
    top.extend(bottom);
    paint.waves.push((top, color));
  }

  /// A clip's face: its name, its pictures, and whether it is chosen.
  fn clip(
    &mut self,
    c: &Clip,
    lane: Lane,
    rect: Bounds<Pixels>,
    width: f32,
    quiet: f32,
  ) -> AnyElement {
    let t = self.theme;
    let chosen = self.selected.contains(&c.id);
    let glow = self.m.spring(
      ("chosen", c.id),
      f32::from(u8::from(chosen)),
      SpringCfg::SNAPPY,
    );
    let source = self.project.source(c.source);
    let name = match &c.title {
      Some(title) => title.text.replace('\n', " "),
      None => source
        .map(|s| crate::app::file_name(&s.path))
        .unwrap_or_default(),
    };
    let thumbs = if lane == Lane::Video {
      self.thumbs(c, rect, width)
    } else {
      Vec::new()
    };
    let gain = (lane == Lane::Audio && c.gain.abs() > 0.05).then(|| format!("{:+.1} dB", c.gain));
    let scale = f64::from(self.view.scale);
    let fade = |len: Us| (seconds(len) * scale) as f32;
    let (fade_in, fade_out) = (fade(c.fade_in), fade(c.fade_out));
    let el = div()
      .absolute()
      .left(rect.left())
      .top(rect.top())
      .w(rect.size.width)
      .h(rect.size.height)
      .rounded(px(6.0))
      .overflow_hidden()
      .opacity(1.0 - 0.55 * quiet)
      .children(thumbs)
      .child(
        div()
          .absolute()
          .top(px(3.0))
          .left(px(6.0))
          .right(px(6.0))
          .flex()
          .gap(px(6.0))
          .text_size(px(11.0))
          .text_color(gpui::white().opacity(0.92))
          .child(div().min_w_0().truncate().child(name))
          .children(gain.map(|g| div().flex_none().opacity(0.8).child(g))),
      )
      .child(
        div()
          .absolute()
          .inset_0()
          .rounded(px(6.0))
          .border_2()
          .border_color(t.text.opacity(glow * 0.9)),
      )
      .children((fade_in > 1.0).then(|| ramp(fade_in, true)))
      .children((fade_out > 1.0).then(|| ramp(fade_out, false)))
      .child(edge(true))
      .child(edge(false));
    el.into_any_element()
  }

  /// Small pictures along a video clip; those missing are asked for.
  fn thumbs(&mut self, c: &Clip, rect: Bounds<Pixels>, width: f32) -> Vec<AnyElement> {
    let Some((w, h, _)) = self.project.source(c.source).and_then(|s| s.facts.video) else {
      return Vec::new();
    };
    let tall = f32::from(rect.size.height);
    let wide = (tall * w as f32 / h.max(1) as f32).max(8.0);
    let view = self.view;
    // One picture for so long, rounded to steps that don't change with every
    // turn of the wheel.
    let each = f64::from(wide / view.scale);
    let grid = 2f64.powf(each.log2().ceil()).max(0.25);
    let left = f32::from(rect.left());
    let is_still = self.project.is_still(c);
    let mut wanted = Vec::new();
    let mut out = Vec::new();
    let known = self.known.get(&c.source);
    let mut x = 0.0;
    while left + x < width && x < f32::from(rect.size.width) {
      if left + x + wide > 0.0 {
        let at = c.source_time(view.at(left + x).max(c.start));
        // A photo is the same all along.
        let at = if is_still {
          0
        } else {
          crate::view::us((seconds(at) / grid).floor() * grid)
        };
        let frame = known.and_then(|k| {
          let before = k.thumbs.range(..=at).next_back();
          let after = k.thumbs.range(at..).next();
          before.or(after).map(|(_, f)| f.clone())
        });
        if known.is_none_or(|k| !k.thumbs.contains_key(&at)) {
          wanted.push(at);
        }
        out.push(
          div()
            .absolute()
            .left(px(x))
            .top_0()
            .w(px(wide))
            .h(px(tall))
            .child(video(frame))
            .into_any_element(),
        );
      }
      x += wide;
    }
    wanted.dedup();
    if !wanted.is_empty() {
      self.want_thumbs(c.source, wanted);
    }
    out
  }

  /// The tracks' heads: what they hold, and a switch to hear or see them.
  fn heads(
    &mut self,
    shown: &Project,
    rows: &[Row],
    height: f32,
    cx: &Context<Self>,
  ) -> AnyElement {
    let t = self.theme;
    let mut col = div()
      .relative()
      .flex_none()
      .w(px(LANE_W))
      .h(px(height))
      .overflow_hidden()
      .border_r_1()
      .border_color(t.line);
    for row in rows {
      let y = row.y - self.scrolled;
      let Some(track) = shown.tracks.get(row.track) else {
        continue;
      };
      let id = track.id;
      let quiet = self.m.spring(
        ("muted", id),
        f32::from(u8::from(track.muted)),
        SpringCfg::SNAPPY,
      );
      let (on, off) = match row.lane {
        Lane::Video => ("videos", "hidden"),
        Lane::Audio => ("speaker", "music"),
      };
      let key = format!("head:{id}");
      let (hover, press) = lithe::hp(self, &key);
      let ink = lithe::mix(t.dim, t.faint, quiet);
      // One glyph turns into the other.
      let glyph = |name, seen: f32| {
        lithe::layer(div().absolute().inset_0().child(icon(name, 18.0, ink)))
          .opacity(seen)
          .scale(0.7 + 0.3 * seen)
      };
      let face = div()
        .relative()
        .size(px(18.0))
        .child(glyph(on, 1.0 - quiet))
        .child(glyph(off, quiet));
      let el = div()
        .id(gpui::SharedString::from(key.clone()))
        .absolute()
        .top(px(y))
        .left(px(6.0))
        .w(px(LANE_W - 12.0))
        .h(px(row.h))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(t.row.opacity(hover))
        .child(lithe::layer(face).scale(lithe::press_scale(press, 0.12)));
      let el = lithe::interactive(&key, el, cx).on_click(cx.listener(move |this, _, _, cx| {
        this.change(
          |p| {
            if let Some(t) = p.tracks.iter_mut().find(|t| t.id == id) {
              t.muted = !t.muted;
            }
          },
          cx,
        );
      }));
      col = col.child(el);
    }
    col.into_any_element()
  }

  /// Where the hand is over the lanes.
  fn local(&self, at: Point<Pixels>) -> (f32, f32) {
    let b = self.lanes_cell.get();
    (f32::from(at.x - b.origin.x), f32::from(at.y - b.origin.y))
  }

  /// The clip under the hand, and whether it is at an edge.
  fn under(&self, x: f32, y: f32) -> Option<(u32, Option<Edge>)> {
    let y = y + self.scrolled;
    let row = rows(&self.project)
      .into_iter()
      .find(|r| (r.y..r.y + r.h).contains(&y))?;
    let at = self.view.at(x);
    let near = self.view.span(NEAR);
    let clips = &self.project.tracks.get(row.track)?.clips;
    let c = clips
      .iter()
      .find(|c| c.start - near / 2 <= at && at < c.end() + near / 2)?;
    let edge = if (at - c.start).abs() <= near && c.len > near * 3 {
      Some(Edge::Start)
    } else if (at - c.end()).abs() <= near && c.len > near * 3 {
      Some(Edge::End)
    } else {
      (c.start <= at && at < c.end()).then_some(None)?
    };
    Some((c.id, edge))
  }

  fn pressed(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
    window.focus(&self.focus, cx);
    let (x, y) = self.local(e.position);
    let what = if y < RULER {
      self.seek(self.view.at(x), cx);
      What::Scrub
    } else if let Some((id, edge)) = self.under(x, y) {
      if e.modifiers.control {
        if let Some(i) = self.selected.iter().position(|s| *s == id) {
          self.selected.remove(i);
        } else {
          self.selected.push(id);
        }
        return cx.notify();
      }
      if !self.selected.contains(&id) {
        self.selected = vec![id];
      }
      match edge {
        Some(edge) => What::Trim { id, edge, by: 0 },
        None => What::Move {
          ids: self.selected.clone(),
          by: 0,
          up: 0,
        },
      }
    } else {
      self.selected.clear();
      self.seek(self.view.at(x), cx);
      What::Scrub
    };
    self.grab = Some(Grab {
      what,
      from: e.position,
      moved: false,
      preview: None,
    });
    cx.notify();
  }

  fn asked(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
    let (x, y) = self.local(e.position);
    if let Some((id, _)) = self.under(x, y)
      && !self.selected.contains(&id)
    {
      self.selected = vec![id];
    }
    self.clip_menu(e.position, cx);
  }

  /// The hand moves while it holds something. Shift lets it go anywhere,
  /// without snapping.
  pub fn dragged(&mut self, at: Point<Pixels>, free: bool, cx: &mut Context<Self>) {
    let Some(grab) = self.grab.clone() else {
      return;
    };
    let dx = f32::from(at.x - grab.from.x);
    let dy = f32::from(at.y - grab.from.y);
    let moved = grab.moved || dx.abs() > DRAG || dy.abs() > DRAG;
    if !moved {
      return;
    }
    let near = if free || !self.snapping {
      0
    } else {
      self.view.span(NEAR)
    };
    let (what, preview) = match grab.what {
      What::Scrub => {
        let (x, _) = self.local(at);
        self.seek(self.view.at(x), cx);
        (What::Scrub, None)
      }
      What::Move { ids, .. } => {
        let by = self.snapped_move(&ids, self.view.span(dx), near);
        let up = -(dy / (f32::midpoint(VIDEO_H, AUDIO_H) + GAP)).round() as isize;
        let mut p = self.project.clone();
        move_clips(&mut p, &ids, by, up);
        (What::Move { ids, by, up }, Some(p))
      }
      What::Trim { id, edge, .. } => {
        let by = self.snapped_trim(id, edge, self.view.span(dx), near);
        let mut p = self.project.clone();
        p.trim(id, edge, by);
        (What::Trim { id, edge, by }, Some(p))
      }
    };
    self.grab = Some(Grab {
      what,
      from: grab.from,
      moved: true,
      preview,
    });
    cx.notify();
  }

  /// How far clips go so their nearest edge meets another's, or the
  /// playhead.
  fn snapped_move(&self, ids: &[u32], by: Us, near: Us) -> Us {
    if near == 0 {
      return by;
    }
    let ids = self.project.with_links(ids);
    let edges: Vec<Us> = ids
      .iter()
      .filter_map(|id| self.project.clip(*id))
      .flat_map(|(_, c)| [c.start, c.end()])
      .collect();
    let best = edges
      .iter()
      .filter_map(|e| {
        let to = self.project.snap(e + by, near, &ids, &[self.at])?;
        Some(to - e)
      })
      .min_by_key(|to| (to - by).abs());
    best.unwrap_or(by)
  }

  fn snapped_trim(&self, id: u32, edge: Edge, by: Us, near: Us) -> Us {
    let Some((_, c)) = self.project.clip(id) else {
      return by;
    };
    let at = match edge {
      Edge::Start => c.start,
      Edge::End => c.end(),
    };
    if near == 0 {
      return by;
    }
    let ids = self.project.with_links(&[id]);
    self
      .project
      .snap(at + by, near, &ids, &[self.at])
      .map_or(by, |to| to - at)
  }

  pub fn let_go(&mut self, cx: &mut Context<Self>) {
    let Some(grab) = self.grab.take() else { return };
    if grab.moved {
      match grab.what {
        What::Move { ids, by, up } => self.change(|p| move_clips(p, &ids, by, up), cx),
        What::Trim { id, edge, by } => self.change(
          |p| {
            p.trim(id, edge, by);
          },
          cx,
        ),
        What::Scrub => {}
      }
    }
    cx.notify();
  }

  /// The wheel zooms about the hand; Shift+wheel, or a sideways swipe, goes
  /// along.
  /// Alt zooms about the pointer, Shift or a sideways wheel moves along in
  /// time, and the wheel alone scrolls the tracks.
  fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
    let d = e.delta.pixel_delta(px(20.0));
    let (dx, dy) = (f32::from(d.x), f32::from(d.y));
    let (x, _) = self.local(e.position);
    if e.modifiers.alt {
      // Windows may give Alt's wheel as a sideways one.
      let turned = if dy == 0.0 { dx } else { dy };
      let x = x.max(0.0);
      self.move_view(Some(x), |v| v.zoom(1.002f32.powf(turned), x));
    } else if e.modifiers.shift || dx.abs() > dy.abs() {
      let along = if dx.abs() > dy.abs() { dx } else { dy };
      self.move_view(None, |v| v.slide(-along));
    } else {
      self.down -= dy;
    }
    cx.notify();
  }

  /// Changes where the view is going; what is shown follows on springs,
  /// from where it is and as fast as it moves.
  pub fn move_view(&mut self, anchor: Option<f32>, change: impl FnOnce(&mut View)) {
    change(&mut self.goal);
    if let Some(anchor) = anchor {
      self.anchor = anchor;
    }
    let (along, zoom) = self.view.lags(&self.goal, self.anchor);
    for (key, value) in [(GLIDE, along), (ZOOM, zoom)] {
      let speed = self.m.velocity(key).unwrap_or(0.0);
      self.m.set(key, value);
      self.m.release(key, speed);
    }
  }

  /// What is shown, a frame further on its way.
  pub fn glide(&mut self) {
    let along = self.m.px(GLIDE, 0.0, SpringCfg::DEFAULT);
    let zoom = self.m.spring(ZOOM, 0.0, SpringCfg::DEFAULT);
    self.view = self.goal.lagging(self.anchor, (along, zoom));
  }
}

/// The times along the ruler.
fn marks(view: &View, width: f32, ink: Hsla) -> Vec<AnyElement> {
  let (step, _) = view.marks();
  let first = (view.left / step).floor() as i64;
  let last = ((view.left + f64::from(width / view.scale)) / step).ceil() as i64;
  (first.max(0)..=last)
    .map(|i| {
      let at = i as f64 * step;
      let x = ((at - view.left) * f64::from(view.scale)) as f32;
      div()
        .absolute()
        .left(px(x + 4.0))
        .top(px(2.0))
        .text_size(px(11.0))
        .text_color(ink)
        .child(clock(crate::view::us(at), step < 1.0))
        .into_any_element()
    })
    .collect()
}

/// The quads and waves worked out for this frame.
fn painted(paint: Paint) -> impl IntoElement {
  canvas(
    |_, _, _| {},
    move |bounds, (), window, _| {
      let o = bounds.origin;
      for (r, color, radius) in &paint.quads {
        let r = Bounds::new(r.origin + o, r.size);
        window.paint_quad(fill(r, *color).corner_radii(px(*radius)));
      }
      for (points, color) in &paint.waves {
        let mut b = PathBuilder::fill();
        let moved: Vec<Point<Pixels>> = points.iter().map(|p| *p + o).collect();
        b.add_polygon(&moved, true);
        if let Ok(path) = b.build() {
          window.paint_path(path, *color);
        }
      }
    },
  )
  .absolute()
  .inset_0()
}

/// Where playing is: a line, with a handle on the ruler.
fn playhead(x: f32, width: f32, ink: Hsla) -> Option<impl IntoElement> {
  (0.0..=width).contains(&x).then(|| {
    div()
      .absolute()
      .left(px(x - 1.0))
      .top_0()
      .bottom_0()
      .w(px(2.0))
      .bg(ink)
      .child(
        div()
          .absolute()
          .top_0()
          .left(px(-5.0))
          .w(px(12.0))
          .h(px(10.0))
          .rounded(px(3.0))
          .bg(ink),
      )
  })
}

/// A fade, as a shade that thins out over its length.
fn ramp(wide: f32, start: bool) -> impl IntoElement {
  let (from, to) = (gpui::black().opacity(0.55), gpui::black().opacity(0.0));
  let (a, b) = if start { (from, to) } else { (to, from) };
  let el = div()
    .absolute()
    .top_0()
    .bottom_0()
    .w(px(wide))
    .bg(gpui::linear_gradient(
      90.0,
      gpui::linear_color_stop(a, 0.0),
      gpui::linear_color_stop(b, 1.0),
    ));
  if start { el.left_0() } else { el.right_0() }
}

/// A thin strip at a clip's edge that shows it can be pulled.
fn edge(start: bool) -> impl IntoElement {
  let el = div()
    .id(if start { "edge-start" } else { "edge-end" })
    .absolute()
    .top_0()
    .bottom_0()
    .w(px(NEAR * 0.75))
    .cursor(CursorStyle::ResizeLeftRight);
  if start { el.left_0() } else { el.right_0() }
}

#[cfg(test)]
mod tests {
  use super::*;
  use editor_core::Facts;

  fn project() -> (Project, Vec<u32>) {
    let mut p = Project::new();
    let s = p.add_source(
      "a.mp4".into(),
      Facts {
        length: 10 * SECOND,
        video: Some((1920, 1080, 30.0)),
        audio: Some((48_000, 2)),
        sounds: 1,
      },
    );
    let made = p.place(s, 0, None);
    (p, made)
  }

  #[test]
  fn pictures_are_drawn_above_sound() {
    let (mut p, _) = project();
    p.add_track(Lane::Video);
    let r = rows(&p);
    assert_eq!(r.len(), 3);
    assert_eq!(
      [r[0].lane, r[1].lane, r[2].lane],
      [Lane::Video, Lane::Video, Lane::Audio]
    );
    // The higher picture track first.
    assert_eq!(r[0].track, 1);
    assert!(r[1].y > r[0].y + r[0].h);
  }

  #[test]
  fn moving_past_the_top_makes_a_track() {
    let (mut p, made) = project();
    let video = made
      .iter()
      .copied()
      .find(|id| p.clip(*id).is_some_and(|(t, _)| t.lane == Lane::Video))
      .expect("a picture clip");
    p.unlink(&[video]);
    move_clips(&mut p, &[video], SECOND, 1);
    let tracks = p.tracks.iter().filter(|t| t.lane == Lane::Video).count();
    assert_eq!(tracks, 2);
    let (track, clip) = p.clip(video).expect("still there");
    assert_eq!(clip.start, SECOND);
    assert_eq!(p.tracks.iter().position(|t| t.id == track.id), Some(1));
  }
}
