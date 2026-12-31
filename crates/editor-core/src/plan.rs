//! How a project is written: its size, speed and bitrate, and how each
//! picture is laid into the frame.

use crate::model::{Lane, Project, SECOND, Us};
use crate::wire::{Export, Format, Quality};

/// Bits a second a track of sound can have beside pictures, the best first:
/// what Windows' AAC encoder knows.
const SOUND_BITS: [u32; 4] = [192_000, 160_000, 128_000, 96_000];
/// Bits a second of a picture at most: more than this, H.264 has no level
/// for, and drives and players begin to have trouble.
const MOST_BITS: f64 = 200_000_000.0;
/// The heights a picture is made smaller to when there are too few bits.
const SMALLER: [u32; 7] = [1440, 1080, 720, 540, 480, 360, 240];

/// The frame written, and how often.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
  pub size: (u32, u32),
  pub fps: f32,
}

fn even(n: f32) -> u32 {
  ((n.round() as u32).max(2) + 1) & !1
}

/// A frame of another shape, as large as this one the short way.
fn shaped((w, h): (u32, u32), shape: Option<(u32, u32)>) -> (u32, u32) {
  let Some((across, down)) = shape.filter(|(a, d)| *a > 0 && *d > 0) else {
    return (w, h);
  };
  let short = w.min(h) as f32;
  let long = |by: u32, of: u32| (short * by as f32 / of as f32).round() as u32;
  if across >= down {
    (long(across, down), w.min(h))
  } else {
    (w.min(h), long(down, across))
  }
}

/// As the first video, or full HD where there is none, in the shape the
/// project is given, and as high as asked. Photos don't count: they are
/// larger than any screen.
#[must_use]
pub fn frame(project: &Project, height: u32) -> Frame {
  let first = project
    .tracks
    .iter()
    .filter(|t| t.lane == Lane::Video)
    .flat_map(|t| &t.clips)
    .filter(|c| !project.is_still(c))
    .min_by_key(|c| c.start)
    .and_then(|c| project.source(c.source)?.facts.video);
  let (w, h, fps) = first.unwrap_or((1920, 1080, 30.0));
  let (w, h) = shaped((w, h), project.shape);
  let fps = if fps.is_finite() {
    fps.clamp(1.0, 120.0)
  } else {
    30.0
  };
  let (w, h) = (w.max(2) as f32, h.max(2) as f32);
  let size = if height == 0 || height as f32 >= h {
    (even(w), even(h))
  } else {
    (even(w * height as f32 / h), even(height as f32))
  };
  Frame { size, fps }
}

/// Whether the format can hold more than one track of sound.
#[must_use]
pub fn holds_tracks(format: Format) -> bool {
  matches!(format, Format::Mp4 | Format::Hevc | Format::M4a)
}

/// The sound as it is written: one mix of all, or, if asked and there is
/// more than one, each track of sound that is heard on its own.
#[must_use]
pub fn sound_parts(project: &Project, e: &Export) -> Vec<Project> {
  let heard = project
    .tracks
    .iter()
    .filter(|t| t.lane == Lane::Audio && !t.muted && !t.clips.is_empty());
  let ids: Vec<u32> = heard.map(|t| t.id).collect();
  if !e.apart || !holds_tracks(e.format) || ids.len() < 2 {
    return vec![project.clone()];
  }
  ids.into_iter().map(|id| project.only_sound(id)).collect()
}

/// What the bits of a file go to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
  pub frame: Frame,
  /// Bits a second of the picture, and of each track of sound.
  pub picture: u32,
  pub sound: u32,
}

/// Bits a second a picture of this size gets. Measured with a moving clip of
/// 1080p at 60, H.264: 33 dB from what it was made of, then 36, then 39.
fn usual(format: Format, frame: Frame, quality: Quality) -> f64 {
  let pixels = f64::from(frame.size.0) * f64::from(frame.size.1) * f64::from(frame.fps);
  let per_pixel = match quality {
    Quality::Standard => 0.1,
    Quality::High => 0.25,
    Quality::Best => 0.5,
  };
  // HEVC is as good with fewer, but less so the more there are.
  let of = match (format, quality) {
    (Format::Hevc, Quality::Standard) => 0.6,
    (Format::Hevc, _) => 0.8,
    _ => 1.0,
  };
  (pixels * per_pixel * of).clamp(500_000.0, MOST_BITS)
}

/// How large a file of this will be, about.
#[must_use]
pub fn bytes(project: &Project, e: &Export) -> Option<u64> {
  let b = budget(project, e, 1.0)?;
  let tracks = sound_parts(project, e).len() as f64;
  let bits = f64::from(b.picture) + f64::from(b.sound) * tracks;
  Some((bits / 8.0 * project.length() as f64 / SECOND as f64) as u64)
}

/// How the project is written: as good as asked, or to fit in a size. To fit, sound gives way first, then the picture gets smaller rather
/// than turning into blocks. `part` is how much of the size may be used: a
/// little is always the container's, and encoders aren't exact. None if it
/// can't fit.
#[must_use]
pub fn budget(project: &Project, e: &Export, part: f64) -> Option<Budget> {
  let frame = frame(project, e.height);
  let usual_budget = Budget {
    frame,
    picture: usual(e.format, frame, e.quality) as u32,
    sound: SOUND_BITS[0],
  };
  if e.most == 0 || !e.format.has_video() {
    return Some(usual_budget);
  }
  let seconds = (project.length() as f64 / SECOND as f64).max(0.1);
  let tracks = sound_parts(project, e).len() as f64;
  let all = e.most as f64 * 8.0 * part / seconds;
  let least = SOUND_BITS[SOUND_BITS.len() - 1];
  let sound = SOUND_BITS
    .into_iter()
    .find(|s| f64::from(*s) * tracks <= all * 0.2)
    .unwrap_or(least);
  let picture = all - f64::from(sound) * tracks;
  let enough = |f: Frame| {
    let pixels = f64::from(f.size.0) * f64::from(f.size.1) * f64::from(f.fps);
    let per_pixel = if e.format == Format::Hevc {
      0.012
    } else {
      0.02
    };
    picture >= pixels * per_pixel
  };
  let smaller = SMALLER.into_iter().filter(|h| *h < frame.size.1);
  let sizes = smaller.map(|h| self::frame(project, h));
  let frame = std::iter::once(frame).chain(sizes).find(|f| enough(*f))?;
  Some(Budget {
    frame,
    // More than the best is for nothing.
    picture: picture.min(usual(e.format, frame, Quality::Best)) as u32,
    sound,
  })
}

/// How many frames, and when each is.
#[must_use]
pub fn frames(length: Us, fps: f32) -> u64 {
  (length as f64 * f64::from(fps) / SECOND as f64).ceil() as u64
}

#[must_use]
pub fn frame_time(n: u64, fps: f32) -> Us {
  (n as f64 * SECOND as f64 / f64::from(fps)) as Us
}

/// As large as it can be in the frame, keeping its shape.
#[must_use]
pub fn fit(picture: (u32, u32), frame: (u32, u32)) -> (u32, u32) {
  let scale =
    (frame.0 as f32 / picture.0.max(1) as f32).min(frame.1 as f32 / picture.1.max(1) as f32);
  let w = even(picture.0 as f32 * scale).min(frame.0);
  let h = even(picture.1 as f32 * scale).min(frame.1);
  (w, h)
}

/// A black frame of brightness, then color at half size.
#[must_use]
pub fn black(size: (u32, u32)) -> Vec<u8> {
  let (w, h) = (size.0 as usize, size.1 as usize);
  let mut out = vec![16u8; w * h];
  out.resize(w * h * 3 / 2, 128);
  out
}

/// A picture's color, laid side by side, as two planes of their own.
#[must_use]
pub fn planes(nv12: &[u8], size: (u32, u32)) -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
  let luma = size.0 as usize * size.1 as usize;
  let chroma = size.0.div_ceil(2) as usize * size.1.div_ceil(2) as usize;
  if nv12.len() < luma + chroma * 2 {
    return None;
  }
  let (y, uv) = nv12.split_at(luma);
  let u = uv.iter().step_by(2).take(chroma).copied().collect();
  let v = uv.iter().skip(1).step_by(2).take(chroma).copied().collect();
  Some((y.to_vec(), u, v))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::Facts;

  fn project(size: (u32, u32), fps: f32) -> Project {
    let mut p = Project::new();
    let s = p.add_source(
      "a.mp4".into(),
      Facts {
        length: 10 * SECOND,
        video: Some((size.0, size.1, fps)),
        audio: None,
        sounds: 0,
      },
    );
    p.place(s, 0, None);
    p
  }

  #[test]
  fn the_frame_is_the_first_pictures_and_as_high_as_asked() {
    let p = project((1920, 1080), 29.97);
    assert_eq!(frame(&p, 0).size, (1920, 1080));
    assert_eq!(frame(&p, 720).size, (1280, 720));
    assert_eq!(frame(&p, 2160).size, (1920, 1080), "never larger");
    let odd = project((853, 481), 25.0);
    assert_eq!(frame(&odd, 0).size, (854, 482), "even");
    assert_eq!(frame(&Project::new(), 0).size, (1920, 1080));
  }

  #[test]
  fn a_shape_of_its_own_and_photos_that_dont_count() {
    let mut p = project((1920, 1080), 60.0);
    p.shape = Some((9, 16));
    assert_eq!(frame(&p, 0).size, (1080, 1920));
    p.shape = Some((1, 1));
    assert_eq!(frame(&p, 0).size, (1080, 1080));
    p.shape = Some((4, 3));
    assert_eq!(frame(&p, 720).size, (960, 720));
    let mut tall = project((1080, 1920), 30.0);
    tall.shape = Some((16, 9));
    assert_eq!(frame(&tall, 0).size, (1920, 1080));
    let mut p = Project::new();
    let photo = p.add_source("a.jpg".into(), Facts::photo((6000, 8000)));
    p.place(photo, 0, None);
    assert_eq!((frame(&p, 0).size, frame(&p, 0).fps), ((1920, 1080), 30.0));
    let video = p.add_source(
      "a.mp4".into(),
      Facts {
        length: SECOND,
        video: Some((1280, 720, 50.0)),
        ..Facts::default()
      },
    );
    p.place(video, 9 * SECOND, None);
    assert_eq!((frame(&p, 0).size, frame(&p, 0).fps), ((1280, 720), 50.0));
  }

  /// A video so long, with so many tracks of sound.
  fn long(seconds: i64, sounds: u8) -> Project {
    let mut p = Project::new();
    let facts = Facts {
      length: seconds * SECOND,
      video: Some((1920, 1080, 30.0)),
      audio: Some((48_000, 2)),
      sounds,
    };
    let s = p.add_source("a.mp4".into(), facts);
    p.place(s, 0, None);
    p
  }

  #[test]
  fn a_size_limit_is_shared_by_picture_and_sound() {
    let mut e = Export {
      format: Format::Mp4,
      most: 10 << 20,
      ..Export::default()
    };
    let bytes = |b: Budget, seconds: f64, tracks: f64| {
      (f64::from(b.picture) + f64::from(b.sound) * tracks) * seconds / 8.0
    };
    let most = f64::from(10 << 20);
    let b = budget(&long(45, 1), &e, 0.96).expect("fits");
    assert!((most * 0.9..most).contains(&bytes(b, 45.0, 1.0)), "{b:?}");
    assert_eq!(b.frame.size.1, 1080, "just enough for all of it");
    // Longer: a smaller picture rather than one of blocks, and less for the
    // sound.
    let b = budget(&long(300, 1), &e, 0.96).expect("fits");
    assert!((most * 0.9..most).contains(&bytes(b, 300.0, 1.0)), "{b:?}");
    assert!(b.frame.size.1 < 720 && b.sound < 192_000, "{b:?}");
    // Each track of sound counts.
    e.apart = true;
    let b = budget(&long(120, 3), &e, 0.96).expect("fits");
    assert!((most * 0.9..most).contains(&bytes(b, 120.0, 3.0)), "{b:?}");
    assert_eq!(budget(&long(7200, 1), &e, 0.96), None, "two hours can't");
  }

  #[test]
  fn better_quality_is_more_bits() {
    let of = |quality, format| Export {
      format,
      quality,
      ..Export::default()
    };
    let p = long(60, 1);
    let bits = |quality, format| {
      let b = budget(&p, &of(quality, format), 0.96).expect("any size");
      b.picture
    };
    let all = Quality::ALL.map(|q| bits(q, Format::Mp4));
    assert!((5_000_000..8_000_000).contains(&all[0]), "{all:?}");
    assert!(
      all[1] >= all[0] * 2 && all[2] >= all[1] * 19 / 10,
      "{all:?}"
    );
    assert!(bits(Quality::High, Format::Hevc) < all[1]);
    let huge = project((7680, 4320), 60.0);
    let b = budget(&huge, &of(Quality::Best, Format::Mp4), 0.96).expect("any size");
    assert_eq!(b.picture, 200_000_000, "never more than codecs take");
    // A minute of full HD at 30, in high quality.
    let mb = bytes(&p, &Export::default()).expect("any size") >> 20;
    assert!((100..125).contains(&mb), "{mb}");
    // A limit counts more than the quality.
    let mut e = of(Quality::Best, Format::Mp4);
    e.most = 10 << 20;
    assert!(bytes(&p, &e).expect("fits") <= e.most);
  }

  #[test]
  fn frames_cover_the_whole_length() {
    assert_eq!(frames(10 * SECOND, 30.0), 300);
    assert_eq!(frames(10 * SECOND + 1, 30.0), 301);
    assert_eq!(frame_time(30, 30.0), SECOND);
  }

  #[test]
  fn pictures_keep_their_shape() {
    assert_eq!(fit((1280, 720), (1920, 1080)), (1920, 1080));
    assert_eq!(fit((1080, 1920), (1920, 1080)), (608, 1080));
    let (y, u, v) = planes(&[1, 2, 3, 4, 5, 6], (2, 2)).expect("whole");
    assert_eq!((y, u, v), (vec![1, 2, 3, 4], vec![5], vec![6]));
  }

  #[test]
  fn tracks_of_sound_are_written_apart_only_when_asked() {
    let mut p = Project::new();
    let facts = Facts {
      length: 4 * SECOND,
      video: Some((1280, 720, 30.0)),
      audio: Some((48_000, 2)),
      sounds: 2,
    };
    let s = p.add_source("game.mp4".into(), facts);
    p.place(s, 0, None);
    let mut e = Export {
      format: Format::Mp4,
      ..Export::default()
    };
    assert_eq!(sound_parts(&p, &e).len(), 1, "mixed");
    e.apart = true;
    let parts = sound_parts(&p, &e);
    assert_eq!(parts.len(), 2);
    let heard = |p: &Project| {
      p.heard(0, SECOND)
        .iter()
        .map(|c| c.stream)
        .collect::<Vec<_>>()
    };
    assert_eq!((heard(&parts[0]), heard(&parts[1])), (vec![0], vec![1]));
    e.format = Format::Mp3;
    assert_eq!(sound_parts(&p, &e).len(), 1, "an MP3 has one");
  }
}
