//! Where the picture is in the room there is for it, and how large.

/// Not closer than so many of the screen's pixels for one of the picture's.
const CLOSEST: f32 = 16.0;
/// What one step of a key or button does.
pub const STEP: f32 = 1.35;

pub type Pair = (f32, f32);

/// What the user looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zoom {
  /// Screen pixels for one of the picture's. None while it just fits.
  scale: Option<f32>,
  /// All of it takes the room there is, also if it is smaller: a video.
  fills: bool,
  /// How far the picture's middle is from the room's.
  off: Pair,
}

/// Where a picture goes: its left top corner and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
  pub at: Pair,
  pub size: Pair,
}

/// At what scale all of it is seen, and never larger than it is.
pub fn fit(full: Pair, room: Pair) -> f32 {
  filling(full, room).min(1.0)
}

/// At what scale all of it is seen, and as large as it can be.
pub fn filling(full: Pair, room: Pair) -> f32 {
  let scale = (room.0 / full.0.max(1.0)).min(room.1 / full.1.max(1.0));
  scale.max(0.0)
}

impl Zoom {
  /// All of it is seen: a photo, or a video.
  pub fn whole(video: bool) -> Self {
    Self {
      fills: video,
      ..Self::default()
    }
  }

  fn least(&self, full: Pair, room: Pair) -> f32 {
    if self.fills {
      filling(full, room)
    } else {
      fit(full, room)
    }
  }

  pub fn is_fit(&self) -> bool {
    self.scale.is_none()
  }

  /// `full` and `room` are in the screen's pixels, as all here.
  pub fn scale(&self, full: Pair, room: Pair) -> f32 {
    self.scale.unwrap_or_else(|| self.least(full, room))
  }

  pub fn off(&self) -> Pair {
    self.off
  }

  /// Closer by a factor, or farther; `about` stays where it is, measured from
  /// the room's middle.
  pub fn by(self, factor: f32, about: Pair, full: Pair, room: Pair) -> Self {
    self.to(self.scale(full, room) * factor, about, full, room)
  }

  pub fn to(self, scale: f32, about: Pair, full: Pair, room: Pair) -> Self {
    let least = self.least(full, room);
    // Back at the whole picture, it stays whole when the window changes.
    if scale <= least * 1.001 {
      return Self::whole(self.fills);
    }
    let before = self.scale(full, room).max(f32::EPSILON);
    let scale = scale.min(CLOSEST.max(least));
    let by = scale / before;
    let off = (
      about.0 - (about.0 - self.off.0) * by,
      about.1 - (about.1 - self.off.1) * by,
    );
    Self {
      scale: Some(scale),
      off,
      ..self
    }
    .within(full, room)
  }

  /// Between all of it, and each of its pixels on one of the screen's, or
  /// twice as close where that is no closer.
  pub fn toggled(self, full: Pair, room: Pair) -> Self {
    if !self.is_fit() {
      return Self::whole(self.fills);
    }
    let least = self.least(full, room);
    let close = if least < 0.95 { 1.0 } else { least * 2.0 };
    self.to(close, (0.0, 0.0), full, room)
  }

  pub fn moved(self, by: Pair, full: Pair, room: Pair) -> Self {
    let off = (self.off.0 + by.0, self.off.1 + by.1);
    Self { off, ..self }.within(full, room)
  }

  /// Where the wheel takes it, if there is more of it than is seen. Where that
  /// is only so across, an ordinary wheel goes across too.
  pub fn wheeled(self, by: Pair, full: Pair, room: Pair) -> Option<Self> {
    let scale = self.scale(full, room);
    let hides = |full: f32, room: f32| full * scale > room + 1.0;
    let by = match (hides(full.0, room.0), hides(full.1, room.1)) {
      _ if self.is_fit() => return None,
      (false, false) => return None,
      (true, false) if by.0.abs() < by.1.abs() => (by.1, 0.0),
      _ => by,
    };
    Some(self.moved(by, full, room))
  }

  /// No farther than to its edges, and in the middle where all of it is seen.
  pub fn within(self, full: Pair, room: Pair) -> Self {
    let scale = self.scale(full, room);
    let most = |full: f32, room: f32| ((full * scale - room) / 2.0).max(0.0);
    let (across, down) = (most(full.0, room.0), most(full.1, room.1));
    Self {
      off: (
        self.off.0.clamp(-across, across),
        self.off.1.clamp(-down, down),
      ),
      ..self
    }
  }
}

/// The picture's place in the room.
pub fn place(scale: f32, off: Pair, full: Pair, room: Pair) -> Rect {
  let size = (full.0 * scale, full.1 * scale);
  Rect {
    at: (
      (room.0 - size.0) / 2.0 + off.0,
      (room.1 - size.1) / 2.0 + off.1,
    ),
    size,
  }
}

impl Rect {
  /// On whole pixels, where each of the picture's is seen as it is.
  pub fn snapped(self) -> Self {
    Self {
      at: (self.at.0.round(), self.at.1.round()),
      size: (self.size.0.round(), self.size.1.round()),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const FULL: Pair = (4000.0, 3000.0);
  const ROOM: Pair = (800.0, 800.0);

  #[test]
  fn it_is_seen_whole_at_first() {
    let zoom = Zoom::default();
    assert!((zoom.scale(FULL, ROOM) - 0.2).abs() < 1e-6);
    let rect = place(zoom.scale(FULL, ROOM), zoom.off(), FULL, ROOM).snapped();
    assert_eq!((rect.at, rect.size), ((0.0, 100.0), (800.0, 600.0)));
    let small = (100.0, 50.0);
    assert!((filling(small, ROOM) - 8.0).abs() < 1e-6);
    assert!((zoom.scale(small, ROOM) - 1.0).abs() < 1e-6, "not larger");
  }

  #[test]
  fn what_is_under_the_pointer_stays_there() {
    let about = (50.0, -30.0);
    let on_picture = |z: Zoom| {
      let scale = z.scale(FULL, ROOM);
      ((about.0 - z.off().0) / scale, (about.1 - z.off().1) / scale)
    };
    let close = Zoom::default().by(4.0, (0.0, 0.0), FULL, ROOM);
    let closer = close.by(1.5, about, FULL, ROOM);
    let (a, b) = (on_picture(close), on_picture(closer));
    assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1);
  }

  #[test]
  fn the_wheel_moves_what_is_larger_than_the_room() {
    let close = Zoom::default().by(2.0, (0.0, 0.0), FULL, ROOM);
    let down = close.wheeled((0.0, -50.0), FULL, ROOM);
    assert_eq!(down.map(|z| z.off()), Some((0.0, -50.0)));
    assert!(Zoom::default().wheeled((0.0, -50.0), FULL, ROOM).is_none());
    // Wide, and still less high than the room.
    let wide = (8000.0, 400.0);
    let close = Zoom::default().by(2.0, (0.0, 0.0), wide, ROOM);
    let across = close.wheeled((0.0, -50.0), wide, ROOM);
    assert_eq!(across.map(|z| z.off()), Some((-50.0, 0.0)));
    // A small one that is looked at closely is still seen whole.
    let small = (100.0, 50.0);
    let close = Zoom::default().by(2.0, (0.0, 0.0), small, ROOM);
    assert!(!close.is_fit() && close.wheeled((0.0, 9.0), small, ROOM).is_none());
  }

  #[test]
  fn it_goes_back_to_whole_and_not_past_its_edges() {
    let close = Zoom::default().by(2.0, (0.0, 0.0), FULL, ROOM);
    assert!(!close.is_fit());
    let far = close.moved((9999.0, -9999.0), FULL, ROOM);
    assert_eq!(far.off(), (400.0, -200.0));
    assert_eq!(far.by(0.1, (0.0, 0.0), FULL, ROOM), Zoom::default());
    let small = (100.0, 50.0);
    let video = Zoom::whole(true);
    assert!(
      (video.scale(small, ROOM) - 8.0).abs() < 1e-6,
      "as large as can be"
    );
    let twice = video.toggled(small, ROOM);
    assert!((twice.scale(small, ROOM) - 16.0).abs() < 1e-6);
    assert_eq!(twice.toggled(small, ROOM), video);
    let own = Zoom::default().toggled(FULL, ROOM);
    assert!((own.scale(FULL, ROOM) - 1.0).abs() < 1e-6);
    let most = close.by(1e6, (0.0, 0.0), FULL, ROOM);
    assert!((most.scale(FULL, ROOM) - CLOSEST).abs() < 1e-6);
  }
}
