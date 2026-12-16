//! What the brackets can take: screens, windows (front to back) and the
//! parts of a window the system exposes (child windows, UI Automation
//! elements). `chain` lists what lies under a point, smallest first.

use crate::geom::{Pt, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
  /// A part of a window (a pane, a button, a field).
  Element,
  /// A whole top-level window.
  Window,
  /// A whole monitor.
  Screen,
  /// Every monitor at once.
  Desktop,
}

/// A top-level window at the moment of the capture.
#[derive(Clone, Debug)]
pub struct Win {
  /// The platform handle (an `HWND` on Windows), to merge elements found later.
  pub id: u64,
  pub rect: Rect,
  pub title: String,
  /// Parts of the window, clipped to it, in no particular order.
  pub elements: Vec<Rect>,
}

/// Everything takeable at the moment of the capture.
#[derive(Clone, Debug, Default)]
pub struct Scene {
  pub screens: Vec<Rect>,
  /// Front to back.
  pub windows: Vec<Win>,
}

/// One thing the brackets can hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
  pub rect: Rect,
  pub kind: Kind,
  /// A window's title; empty for others.
  pub label: String,
}

/// Rectangles closer than this (on every edge) are the same target.
const SAME: f32 = 3.0;
/// Less of a window than this on a screen is overhang, not presence.
const SLIVER: f32 = 24.0;
/// Elements smaller than this on a side are not worth taking.
const MIN_SIDE: f32 = 8.0;

impl Scene {
  /// The frontmost window under `p`, if any.
  #[must_use]
  pub fn window_at(&self, p: Pt) -> Option<&Win> {
    self.windows.iter().find(|w| w.rect.contains(p))
  }

  /// Add elements found after the capture (UI Automation runs in the
  /// background) to window `id`.
  pub fn add_elements(&mut self, id: u64, rects: impl IntoIterator<Item = Rect>) {
    if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
      let clip = w.rect;
      w.elements.extend(
        rects
          .into_iter()
          .filter_map(|r| r.intersect(&clip))
          .filter(|r| r.w >= MIN_SIDE && r.h >= MIN_SIDE),
      );
    }
  }

  /// What lies under `p`, smallest first: the window's parts that contain
  /// it, the window, its screen, then the whole desktop. Near-identical
  /// rectangles appear once (the larger kind wins, e.g. a maximised window's
  /// client pane is the window).
  #[must_use]
  pub fn chain(&self, p: Pt) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    let screen = self.screens.iter().find(|s| s.contains(p)).copied();
    if let Some(w) = self.window_at(p) {
      // Windows can extend past their screen (maximised windows on Windows do,
      // by the frame): what can be seen is the part on screens. A window
      // that really spans screens is taken across them.
      let visible = self.visible(&w.rect).unwrap_or(w.rect);
      let mut parts: Vec<Rect> = w
        .elements
        .iter()
        .filter(|r| r.contains(p))
        .filter_map(|r| r.intersect(&visible))
        .collect();
      parts.sort_by(|a, b| a.area().total_cmp(&b.area()));
      for r in parts {
        push(&mut out, r, Kind::Element, "");
      }
      push(&mut out, visible, Kind::Window, &w.title);
    }
    if let Some(s) = screen {
      push(&mut out, s, Kind::Screen, "");
    }
    if self.screens.len() > 1 {
      let all = self
        .screens
        .iter()
        .copied()
        .reduce(|a, b| a.union(&b))
        .unwrap_or_default();
      push(&mut out, all, Kind::Desktop, "");
    }
    out
  }

  /// The part of `r` on the screens it really lies on (a sliver past a
  /// screen's edge, like a maximised window's frame, doesn't count).
  #[must_use]
  pub fn visible(&self, r: &Rect) -> Option<Rect> {
    self
      .screens
      .iter()
      .filter_map(|s| s.intersect(r))
      .filter(|i| i.w > SLIVER && i.h > SLIVER)
      .reduce(|a, b| a.union(&b))
      .and_then(|u| u.intersect(r))
  }

  /// Every edge worth snapping to: screens, windows and their parts.
  pub fn edges(&self) -> impl Iterator<Item = Rect> + '_ {
    self
      .screens
      .iter()
      .copied()
      .chain(self.windows.iter().map(|w| w.rect))
  }
}

fn push(out: &mut Vec<Target>, rect: Rect, kind: Kind, label: &str) {
  if rect.w < MIN_SIDE || rect.h < MIN_SIDE {
    return;
  }
  if let Some(last) = out.last_mut()
    && last.rect.near(&rect, SAME)
  {
    // Same place: keep the larger kind (and its label), the exact rect.
    last.kind = kind;
    last.rect = rect;
    label.clone_into(&mut last.label);
    return;
  }
  // Something larger that doesn't contain the smaller ones is not a parent:
  // skip it (overlapping siblings).
  if let Some(last) = out.last()
    && !rect.contains_rect(&last.rect)
  {
    return;
  }
  out.push(Target {
    rect,
    kind,
    label: label.to_string(),
  });
}

#[cfg(test)]
mod tests {
  use super::*;

  fn scene() -> Scene {
    Scene {
      screens: vec![
        Rect::new(0.0, 0.0, 1920.0, 1080.0),
        Rect::new(1920.0, 0.0, 1280.0, 1024.0),
      ],
      windows: vec![
        Win {
          id: 1,
          rect: Rect::new(100.0, 100.0, 800.0, 600.0),
          title: "Front".into(),
          elements: vec![
            Rect::new(100.0, 140.0, 800.0, 560.0),
            Rect::new(120.0, 160.0, 100.0, 30.0),
            Rect::new(100.0, 100.0, 800.0, 600.0),
          ],
        },
        Win {
          id: 2,
          rect: Rect::new(-8.0, -8.0, 1936.0, 1096.0),
          title: "Back (maximised)".into(),
          elements: vec![],
        },
      ],
    }
  }

  #[test]
  fn the_chain_goes_from_the_button_to_the_desktop() {
    let c = scene().chain(Pt::new(150.0, 170.0));
    let kinds: Vec<Kind> = c.iter().map(|t| t.kind).collect();
    assert_eq!(
      kinds,
      vec![
        Kind::Element,
        Kind::Element,
        Kind::Window,
        Kind::Screen,
        Kind::Desktop
      ]
    );
    assert_eq!(c[0].rect, Rect::new(120.0, 160.0, 100.0, 30.0));
    assert_eq!(c[2].label, "Front");
  }

  #[test]
  fn a_maximised_window_is_clipped_to_its_screen_and_merges_with_it() {
    let c = scene().chain(Pt::new(1000.0, 900.0));
    assert_eq!(c[0].kind, Kind::Screen);
    assert_eq!(c[0].rect, Rect::new(0.0, 0.0, 1920.0, 1080.0));
    assert_eq!(c.len(), 2);
  }

  #[test]
  fn late_elements_are_clipped_and_tiny_ones_dropped() {
    let mut s = scene();
    s.add_elements(
      1,
      [
        Rect::new(850.0, 650.0, 100.0, 100.0),
        Rect::new(300.0, 300.0, 4.0, 40.0),
      ],
    );
    let w = &s.windows[0];
    assert_eq!(w.elements.len(), 4);
    assert_eq!(w.elements[3], Rect::new(850.0, 650.0, 50.0, 50.0));
  }

  #[test]
  fn a_window_spanning_screens_is_taken_across_them() {
    let mut s = scene();
    s.windows.insert(
      0,
      Win {
        id: 3,
        rect: Rect::new(1500.0, 200.0, 900.0, 400.0),
        title: "Wide".into(),
        elements: vec![],
      },
    );
    let chain = s.chain(Pt::new(1600.0, 300.0));
    assert_eq!(chain[0].kind, Kind::Window);
    assert_eq!(chain[0].rect, Rect::new(1500.0, 200.0, 900.0, 400.0));
    // A maximised window's frame overhang still doesn't count.
    let back = s.chain(Pt::new(10.0, 1050.0));
    assert_eq!(back[0].rect, Rect::new(0.0, 0.0, 1920.0, 1080.0));
  }
}
