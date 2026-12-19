//! Sound from many clips made into one: each file's sound brought to the same
//! rate and two channels, then added with its gain and fades.

use std::collections::HashMap;

use crate::model::{Clip, Project, SECOND, Source, Us};

/// Samples a second of all that is mixed, and of what is written.
pub const RATE: u32 = 48_000;

/// A frame of two channels, as a time.
#[must_use]
pub fn frames_to_us(frames: i64) -> Us {
  frames * SECOND / i64::from(RATE)
}

#[must_use]
pub fn us_to_frames(at: Us) -> i64 {
  at * i64::from(RATE) / SECOND
}

/// The sound of a file, at [`RATE`], in two channels.
pub trait Stream: Send {
  /// Goes to a time of the file.
  fn seek(&mut self, at: Us);
  /// Fills `out` (left, right, left, …) from where it is, and gives how many
  /// frames it filled: fewer where the file ends.
  fn read(&mut self, out: &mut [f32]) -> usize;
}

/// Brings sound of any rate and channels to [`RATE`] and two channels.
#[derive(Clone, Debug)]
pub struct Resampler {
  /// Frames in for each frame out.
  step: f64,
  channels: usize,
  /// The last four frames in, as two channels, and how far between the
  /// second and the third the next frame out is.
  last: [[f32; 2]; 4],
  at: f64,
}

impl Resampler {
  #[must_use]
  pub fn new(rate: u32, channels: u16) -> Self {
    Self {
      step: f64::from(rate.max(1)) / f64::from(RATE),
      channels: usize::from(channels.max(1)),
      last: [[0.0; 2]; 4],
      at: 0.0,
    }
  }

  /// Starts afresh, as after a jump.
  pub fn reset(&mut self) {
    self.last = [[0.0; 2]; 4];
    self.at = 0.0;
  }

  fn stereo(&self, frame: &[f32]) -> [f32; 2] {
    match self.channels {
      1 => [frame[0], frame[0]],
      2 => [frame[0], frame[1]],
      // Front left, right and center, as most layouts begin.
      _ => {
        let center = frame[2] * std::f32::consts::FRAC_1_SQRT_2;
        [frame[0] + center, frame[1] + center]
      }
    }
  }

  /// Takes interleaved frames in, and adds what comes out to `out`.
  pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
    if (self.step - 1.0).abs() < 1e-9 && self.channels == 2 {
      out.extend_from_slice(input);
      return;
    }
    for frame in input.chunks_exact(self.channels) {
      let new = self.stereo(frame);
      self.last = [self.last[1], self.last[2], self.last[3], new];
      // Frames out lie between the second and the third of the last four.
      while self.at < 1.0 {
        let t = self.at as f32;
        for c in 0..2 {
          let [p0, p1, p2, p3] = [
            self.last[0][c],
            self.last[1][c],
            self.last[2][c],
            self.last[3][c],
          ];
          // Catmull-Rom: smooth, through the points.
          let v = p1
            + 0.5
              * t
              * (p2 - p0
                + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
          out.push(v);
        }
        self.at += self.step;
      }
      self.at -= 1.0;
    }
  }
}

/// What a clip plays from, and where it will be next.
struct Playing {
  stream: Box<dyn Stream>,
  next: Us,
}

/// Mixes a project's sound, one stretch after the other.
pub struct Mixer<F> {
  open: F,
  playing: HashMap<u32, Playing>,
  scratch: Vec<f32>,
}

/// So close, and a stream goes on instead of jumping.
const CLOSE: Us = SECOND / 100;

impl<F: FnMut(&Source, u8) -> Option<Box<dyn Stream>>> Mixer<F> {
  pub fn new(open: F) -> Self {
    Self {
      open,
      playing: HashMap::new(),
      scratch: Vec::new(),
    }
  }

  /// The sound from `at` on into `out`, two channels at [`RATE`]. `gain` is
  /// for all of it, in decibels.
  pub fn render(&mut self, project: &Project, at: Us, out: &mut [f32], gain: f32) {
    out.fill(0.0);
    let frames = out.len() / 2;
    let end = at + frames_to_us(frames as i64);
    let heard: Vec<Clip> = project.heard(at, end).into_iter().cloned().collect();
    self
      .playing
      .retain(|id, _| heard.iter().any(|c| c.id == *id));
    let first = us_to_frames(at);
    for clip in &heard {
      // The frames of `out` it covers.
      let from = (us_to_frames(clip.start) - first).clamp(0, frames as i64) as usize;
      let to = (us_to_frames(clip.end()) - first).clamp(0, frames as i64) as usize;
      if to <= from {
        continue;
      }
      let begins = at + frames_to_us(from as i64);
      let wanted = clip.source_time(begins);
      if !self.playing.contains_key(&clip.id) {
        let Some(stream) = project
          .source(clip.source)
          .and_then(|s| (self.open)(s, clip.stream))
        else {
          continue;
        };
        self.playing.insert(
          clip.id,
          Playing {
            stream,
            next: -SECOND,
          },
        );
      }
      let Some(p) = self.playing.get_mut(&clip.id) else {
        continue;
      };
      if (p.next - wanted).abs() > CLOSE {
        p.stream.seek(wanted);
      }
      self.scratch.clear();
      self.scratch.resize((to - from) * 2, 0.0);
      let got = p.stream.read(&mut self.scratch);
      p.next = wanted + frames_to_us(got as i64);
      let volume = 10f32.powf((clip.gain + gain) / 20.0);
      for (i, pair) in self.scratch.as_chunks::<2>().0.iter().take(got).enumerate() {
        let time = begins + frames_to_us(i as i64);
        let level = volume * clip.level(time);
        let o = (from + i) * 2;
        out[o] += pair[0] * level;
        out[o + 1] += pair[1] * level;
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::Facts;

  #[test]
  fn the_same_rate_goes_through_and_others_are_brought_to_it() {
    let mut same = Resampler::new(RATE, 2);
    let mut out = Vec::new();
    same.push(&[0.1, 0.2, 0.3, 0.4], &mut out);
    assert_eq!(out, [0.1, 0.2, 0.3, 0.4]);
    // Half the rate, one channel: twice as many frames, in both channels.
    let mut half = Resampler::new(RATE / 2, 1);
    let mut out = Vec::new();
    half.push(&vec![0.5; 1000], &mut out);
    assert_eq!(out.len(), 2000 * 2);
    assert!(out[400..].iter().all(|v| (v - 0.5).abs() < 1e-4), "steady");
    let mut cd = Resampler::new(44_100, 2);
    let mut out = Vec::new();
    cd.push(&vec![0.0; 44_100 * 2], &mut out);
    assert!((out.len() as i64 / 2 - i64::from(RATE)).abs() <= 1);
  }

  #[test]
  fn a_tone_keeps_its_pitch() {
    // 1 kHz at 44.1 kHz: still 1 kHz at 48 kHz, so it crosses zero 2000
    // times a second.
    let input: Vec<f32> = (0..44_100)
      .flat_map(|i| {
        let x = (std::f32::consts::TAU * 1000.0 * i as f32 / 44_100.0).sin();
        [x, x]
      })
      .collect();
    let mut r = Resampler::new(44_100, 2);
    let mut out = Vec::new();
    r.push(&input, &mut out);
    let left: Vec<f32> = out.iter().step_by(2).copied().collect();
    let crossings = left
      .windows(2)
      .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
      .count();
    assert!((crossings as i64 - 1000).abs() <= 2, "{crossings}");
  }

  /// A file that is the same value all the way, as long as it is.
  struct Level {
    value: f32,
    at: Us,
    length: Us,
  }

  impl Stream for Level {
    fn seek(&mut self, at: Us) {
      self.at = at;
    }
    fn read(&mut self, out: &mut [f32]) -> usize {
      let left = us_to_frames(self.length - self.at).max(0) as usize;
      let n = (out.len() / 2).min(left);
      out[..n * 2].fill(self.value);
      self.at += frames_to_us(n as i64);
      n
    }
  }

  fn song(seconds: i64) -> Facts {
    Facts {
      length: seconds * SECOND,
      video: None,
      audio: Some((RATE, 2)),
      sounds: 1,
    }
  }

  #[test]
  fn clips_are_added_where_they_are_with_their_gain() {
    let mut p = Project::new();
    let a = p.add_source("a.wav".into(), song(1));
    let b = p.add_source("b.wav".into(), song(1));
    p.place(a, 0, None);
    let made = p.place(b, SECOND / 2, None);
    p.change(&made, |c| c.gain = -6.020_6);
    let mut mixer = Mixer::new(|s: &Source, _| {
      let value = if s.path.to_string_lossy() == "a.wav" {
        0.2
      } else {
        0.4
      };
      Some(Box::new(Level {
        value,
        at: 0,
        length: SECOND,
      }) as Box<dyn Stream>)
    });
    let mut out = vec![0.0; RATE as usize * 2 * 2];
    mixer.render(&p, 0, &mut out, 0.0);
    let at = |s: f32| out[(s * RATE as f32) as usize * 2];
    assert!((at(0.25) - 0.2).abs() < 1e-4);
    assert!((at(0.75) - 0.4).abs() < 1e-3, "{}", at(0.75));
    assert!((at(1.25) - 0.2).abs() < 1e-3, "{}", at(1.25));
    assert!(at(1.75).abs() < 1e-6, "after both");
    // Rendered in pieces, it is the same.
    let mut pieces = vec![0.0; out.len()];
    let half = pieces.len() / 2;
    mixer.render(&p, 0, &mut pieces[..half], 0.0);
    mixer.render(&p, SECOND, &mut pieces[half..], 0.0);
    assert!(out.iter().zip(&pieces).all(|(a, b)| (a - b).abs() < 1e-5));
  }
}
