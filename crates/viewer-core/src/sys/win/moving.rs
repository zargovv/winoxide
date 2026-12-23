//! Photos that move. Windows' codecs give only the pieces of those, so they
//! are read by a library, which is written in Rust.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder as _, Frame, Frames, ImageDecoder as _, ImageResult, Limits};

/// A file that asks for more memory is not shown moving.
const MOST: u64 = 512 << 20;
/// Faster than this is what browsers take for a mistake.
const FASTEST: Duration = Duration::from_millis(20);
const USUAL: Duration = Duration::from_millis(100);

pub struct Moving {
  path: PathBuf,
  frames: Frames<'static>,
  /// The one after the one that is shown.
  next: Option<Frame>,
  /// When that is due. None if there is none: the file is gone, and the last
  /// one stays.
  pub due: Option<Instant>,
  pub size: (u32, u32),
}

impl Moving {
  /// The file, if it is one that moves, and its first picture.
  pub fn open(path: &Path) -> Option<(Self, Vec<u8>)> {
    let mut frames = frames(path).ok()??;
    let first = frames.next()?.ok()?;
    let next = frames.next()?.ok()?;
    let moving = Self {
      path: path.into(),
      frames,
      next: Some(next),
      due: Some(Instant::now() + pause(&first)),
      size: first.buffer().dimensions(),
    };
    Some((moving, pixels(first)))
  }

  /// The next picture, once it is due. None if there are no more to be had.
  pub fn turn(&mut self) -> Option<Vec<u8>> {
    let shown = self.next.take()?;
    let now = Instant::now();
    // Not behind for ever after a pause.
    let on_time = self.due.unwrap_or(now);
    let since = on_time.max(now.checked_sub(FASTEST).unwrap_or(now));
    self.next = self.frames.next().and_then(Result::ok).or_else(|| {
      // Around again.
      self.frames = frames(&self.path).ok()??;
      self.frames.next()?.ok()
    });
    self.due = self.next.is_some().then(|| since + pause(&shown));
    Some(pixels(shown))
  }
}

fn frames(path: &Path) -> ImageResult<Option<Frames<'static>>> {
  let end = path.extension().map(|e| e.to_string_lossy().to_lowercase());
  let mut limits = Limits::default();
  limits.max_alloc = Some(MOST);
  let open = || Ok::<_, std::io::Error>(BufReader::new(File::open(path)?));
  Ok(match end.as_deref() {
    Some("gif") => {
      let mut decoder = GifDecoder::new(open()?)?;
      decoder.set_limits(limits)?;
      Some(decoder.into_frames())
    }
    Some("webp") => {
      let mut decoder = WebPDecoder::new(open()?)?;
      decoder.set_limits(limits)?;
      decoder.has_animation().then(|| decoder.into_frames())
    }
    Some("png") => {
      let decoder = PngDecoder::with_limits(open()?, limits)?;
      if decoder.is_apng()? {
        Some(decoder.apng()?.into_frames())
      } else {
        None
      }
    }
    _ => None,
  })
}

fn pause(frame: &Frame) -> Duration {
  let pause = Duration::from(frame.delay());
  if pause < FASTEST { USUAL } else { pause }
}

/// Blue first and premultiplied, as the graphics card has it.
fn pixels(frame: Frame) -> Vec<u8> {
  let mut all = frame.into_buffer().into_raw();
  for p in all.as_chunks_mut::<4>().0 {
    let alpha = u16::from(p[3]);
    let with = |c: u8| ((u16::from(c) * alpha + 127) / 255) as u8;
    (p[0], p[1], p[2]) = (with(p[2]), with(p[1]), with(p[0]));
  }
  all
}

#[cfg(test)]
mod tests {
  use super::*;
  use image::codecs::gif::{GifEncoder, Repeat};
  use image::{Delay, RgbaImage};

  #[test]
  fn one_that_is_gone_rests_on_its_last_picture() {
    let file = std::env::temp_dir().join(format!("winoxide-moving-{}.gif", std::process::id()));
    {
      let mut to = GifEncoder::new(File::create(&file).expect("a file"));
      to.set_repeat(Repeat::Infinite).expect("said");
      for red in [0, 90, 180] {
        let picture = RgbaImage::from_pixel(4, 4, image::Rgba([red, 0, 0, 255]));
        let delay = Delay::from_numer_denom_ms(20, 1);
        let frame = Frame::from_parts(picture, 0, 0, delay);
        to.encode_frame(frame).expect("written");
      }
    }
    let (mut moving, _) = Moving::open(&file).expect("it moves");
    for _ in 0..7 {
      assert!(moving.turn().is_some(), "around and around");
      assert!(moving.due.is_some());
    }
    std::fs::remove_file(&file).expect("deleted while it is shown");
    let left = std::iter::from_fn(|| moving.turn()).count();
    assert!(left <= 3, "what was read already");
    assert_eq!(moving.due, None, "nothing to wake up for");
  }
}
