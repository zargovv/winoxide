//! Sound that comes from several devices, each in its own time, as one track:
//! two channels, [`RATE`] frames a second.

use std::collections::VecDeque;

pub use editor_core::mix::RATE;

/// A device that is so many frames away from where it should be is put right.
/// Less is only how exactly it tells the time.
const SLIP: i64 = RATE as i64 / 32;
/// So many frames it takes to be switched on or off, not to click.
const FADE: usize = RATE as usize / 100;

/// What was heard from one device and isn't written yet.
#[derive(Debug, Default)]
pub struct Track {
  waiting: VecDeque<[f32; 2]>,
  /// Where in the recording the first of them is, in frames.
  at: i64,
  on: bool,
  /// How loud it is now, on its way to on or off.
  gain: f32,
}

impl Track {
  #[must_use]
  pub fn new(on: bool) -> Self {
    Self {
      on,
      gain: f32::from(u8::from(on)),
      ..Self::default()
    }
  }

  pub fn turn(&mut self, on: bool) {
    self.on = on;
  }

  fn end(&self) -> i64 {
    self.at + self.waiting.len() as i64
  }

  /// Takes what was heard from frame `at` on, left and right in turn.
  pub fn hear(&mut self, at: i64, heard: &[f32]) {
    let away = at - self.end();
    let mut skip = 0;
    if self.waiting.is_empty() || away.abs() > SLIP {
      if away > 0 {
        // Nothing was played for a while.
        let silence = std::iter::repeat_n([0.0; 2], away as usize);
        self.waiting.extend(silence);
      } else {
        skip = away.unsigned_abs() as usize;
      }
    }
    let frames = heard.as_chunks::<2>().0;
    self.waiting.extend(frames.iter().skip(skip));
  }

  /// Adds the frames from `at` on to `out`. What isn't there is silence.
  fn add(&mut self, at: i64, out: &mut [f32]) {
    let past = (at - self.at).max(0);
    let gone = self.waiting.len().min(past as usize);
    self.waiting.drain(..gone);
    self.at += past;
    let goal = f32::from(u8::from(self.on));
    let step = 1.0 / FADE as f32;
    for frame in out.as_chunks_mut::<2>().0 {
      let [l, r] = self.waiting.pop_front().unwrap_or_default();
      self.gain += (goal - self.gain).clamp(-step, step);
      frame[0] += l * self.gain;
      frame[1] += r * self.gain;
      self.at += 1;
    }
  }
}

/// The frames from `at` on of all tracks together. What was before them is
/// forgotten.
pub fn mix(tracks: &mut [Track], at: i64, out: &mut [f32]) {
  out.fill(0.0);
  for track in tracks {
    track.add(at, out);
  }
  for v in out {
    *v = v.clamp(-1.0, 1.0);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn mono(out: &[f32]) -> Vec<f32> {
    out.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
  }

  fn next(track: &mut Track, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames * 2];
    let at = track.at;
    mix(std::slice::from_mut(track), at, &mut out);
    mono(&out)
  }

  #[test]
  fn silence_goes_where_nothing_was_played() {
    let mut t = Track::new(true);
    t.hear(2, &[0.5; 4]);
    assert_eq!(next(&mut t, 6), [0.0, 0.0, 0.5, 0.5, 0.0, 0.0]);
    // Later than it was written: only what is still to come.
    t.hear(4, &[0.25; 8]);
    assert_eq!(next(&mut t, 3), [0.25, 0.25, 0.0]);
  }

  #[test]
  fn a_device_that_tells_the_time_roughly_isnt_cut() {
    let mut t = Track::new(true);
    t.hear(0, &[0.5; 20]);
    t.hear(13, &[0.25; 20]);
    let heard = next(&mut t, 20);
    assert!(heard[..10].iter().all(|v| (*v - 0.5).abs() < 1e-6));
    assert!(heard[10..].iter().all(|v| (*v - 0.25).abs() < 1e-6));
  }

  #[test]
  fn a_device_that_ran_away_is_put_right() {
    let mut t = Track::new(true);
    t.hear(0, &[0.5; 20]);
    t.hear(SLIP + 100, &[0.25; 20]);
    let heard = next(&mut t, SLIP as usize + 110);
    assert!((heard[SLIP as usize + 100] - 0.25).abs() < 1e-6);
    assert!(heard[20].abs() < 1e-6);
  }

  #[test]
  fn switching_off_fades() {
    let mut t = Track::new(true);
    t.hear(0, &vec![1.0; FADE * 4]);
    t.turn(false);
    let heard = next(&mut t, FADE + 10);
    assert!(heard[0] > 0.9 && heard[FADE / 2] < 0.6 && heard[FADE / 2] > 0.4);
    assert!(heard[FADE + 5].abs() < 1e-3);
  }

  #[test]
  fn what_was_before_is_forgotten() {
    let mut t = [Track::new(true)];
    t[0].hear(0, &[0.1, 0.1, 0.2, 0.2, 0.3, 0.3]);
    let mut out = [0.0; 4];
    mix(&mut t, 2, &mut out);
    assert_eq!(mono(&out), [0.3, 0.0]);
    mix(&mut t, 9, &mut out);
    t[0].hear(11, &[0.4, 0.4]);
    mix(&mut t, 11, &mut out);
    assert_eq!(mono(&out), [0.4, 0.0]);
  }

  #[test]
  fn two_devices_are_heard_together_and_never_too_loud() {
    let mut both = [Track::new(true), Track::new(true)];
    both[0].hear(0, &[0.75; 4]);
    both[1].hear(1, &[0.75; 2]);
    let mut out = [0.0; 4];
    mix(&mut both, 0, &mut out);
    assert_eq!(mono(&out), [0.75, 1.0]);
  }
}
