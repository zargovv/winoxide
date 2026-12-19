//! How a project is written: its size, speed and bitrate, and how each
//! picture is laid into the frame.

use crate::model::{Lane, Project, SECOND, Us};
use crate::wire::{Export, Format};

/// Bits a second of the sound that goes with pictures.
pub const SOUND_BITS: u32 = 160_000;

/// The frame written, and how often.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
  pub size: (u32, u32),
  pub fps: f32,
}

fn even(n: f32) -> u32 {
  ((n.round() as u32).max(2) + 1) & !1
}

/// As the first picture on the lowest track, or full HD where there is none,
/// and as high as asked.
#[must_use]
pub fn frame(project: &Project, height: u32) -> Frame {
  let first = project
    .tracks
    .iter()
    .filter(|t| t.lane == Lane::Video)
    .flat_map(|t| &t.clips)
    .min_by_key(|c| c.start)
    .and_then(|c| project.source(c.source)?.facts.video);
  let (w, h, fps) = first.unwrap_or((1920, 1080, 30.0));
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

/// Bits a second for the picture: as asked, or to fit in a size, or as good
/// as usual for its size.
#[must_use]
pub fn bitrate(e: &Export, frame: Frame, length: Us) -> u32 {
  let seconds = (length as f64 / SECOND as f64).max(0.1);
  if e.most > 0 {
    // A little is the container's.
    let all = e.most as f64 * 8.0 * 0.96 / seconds;
    return (all - f64::from(SOUND_BITS)).max(100_000.0) as u32;
  }
  if e.bitrate > 0 {
    return e.bitrate;
  }
  let pixels = f64::from(frame.size.0) * f64::from(frame.size.1) * f64::from(frame.fps);
  let per_pixel = if e.format == Format::Hevc { 0.06 } else { 0.1 };
  (pixels * per_pixel).clamp(500_000.0, 80_000_000.0) as u32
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

/// Lays a picture in the middle of a frame, both NV12, with `level` of its
/// light: less is closer to black.
pub fn lay(frame: &mut [u8], size: (u32, u32), picture: &[u8], at_size: (u32, u32), level: f32) {
  let (fw, fh) = (size.0 as usize, size.1 as usize);
  let (pw, ph) = (at_size.0 as usize, at_size.1 as usize);
  if picture.len() < pw * ph * 3 / 2 || frame.len() < fw * fh * 3 / 2 {
    return;
  }
  let (x, y) = (((fw - pw.min(fw)) / 2) & !1, ((fh - ph.min(fh)) / 2) & !1);
  let light = |v: u8| (16.0 + (f32::from(v) - 16.0) * level) as u8;
  let color = |v: u8| (128.0 + (f32::from(v) - 128.0) * level) as u8;
  let whole = level >= 0.999;
  for row in 0..ph.min(fh) {
    let from = &picture[row * pw..row * pw + pw.min(fw)];
    let to = &mut frame[(y + row) * fw + x..(y + row) * fw + x + from.len()];
    if whole {
      to.copy_from_slice(from);
    } else {
      to.iter_mut().zip(from).for_each(|(t, f)| *t = light(*f));
    }
  }
  let (frame_uv, picture_uv) = (fw * fh, pw * ph);
  for row in 0..(ph / 2).min(fh / 2) {
    let start = picture_uv + row * pw;
    let from = &picture[start..start + pw.min(fw)];
    let at = frame_uv + (y / 2 + row) * fw + x;
    let to = &mut frame[at..at + from.len()];
    if whole {
      to.copy_from_slice(from);
    } else {
      to.iter_mut().zip(from).for_each(|(t, f)| *t = color(*f));
    }
  }
}

/// Takes a picture toward black, as a fade does: `level` is how much of its
/// light is left.
pub fn dim(picture: &mut [u8], size: (u32, u32), level: f32) {
  if level >= 0.999 {
    return;
  }
  let luma = (size.0 as usize * size.1 as usize).min(picture.len());
  let (light, color) = picture.split_at_mut(luma);
  for v in light {
    *v = (16.0 + (f32::from(*v) - 16.0) * level) as u8;
  }
  for v in color {
    *v = (128.0 + (f32::from(*v) - 128.0) * level) as u8;
  }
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
  fn a_size_limit_sets_the_bitrate() {
    let p = project((1920, 1080), 30.0);
    let e = Export {
      most: 10 << 20,
      ..Export::default()
    };
    let rate = bitrate(&e, frame(&p, 0), 60 * SECOND);
    // 10 MiB in a minute, less the sound.
    let all = f64::from(rate + SOUND_BITS) * 60.0 / 8.0;
    assert!(all < f64::from(10 << 20) && all > 9.0e6, "{rate}");
    let usual = bitrate(&Export::default(), frame(&p, 0), 60 * SECOND);
    assert!((5_000_000..8_000_000).contains(&usual), "{usual}");
  }

  #[test]
  fn frames_cover_the_whole_length() {
    assert_eq!(frames(10 * SECOND, 30.0), 300);
    assert_eq!(frames(10 * SECOND + 1, 30.0), 301);
    assert_eq!(frame_time(30, 30.0), SECOND);
  }

  #[test]
  fn pictures_are_laid_in_the_middle_keeping_their_shape() {
    assert_eq!(fit((1280, 720), (1920, 1080)), (1920, 1080));
    assert_eq!(fit((1080, 1920), (1920, 1080)), (608, 1080));
    let mut f = black((8, 4));
    let pic = vec![200u8; 4 * 2 * 3 / 2];
    lay(&mut f, (8, 4), &pic, (4, 2), 1.0);
    // Rows 1 and 2, columns 2 to 5.
    assert_eq!(&f[8..16], &[16, 16, 200, 200, 200, 200, 16, 16]);
    assert_eq!(f[0], 16);
    let mut dim = black((8, 4));
    lay(&mut dim, (8, 4), &pic, (4, 2), 0.5);
    assert_eq!(dim[10], 108);
    let mut faded = vec![216, 216, 216, 216, 28, 228];
    super::dim(&mut faded, (2, 2), 0.5);
    assert_eq!(faded, [116, 116, 116, 116, 78, 178]);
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
