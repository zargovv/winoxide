//! How loud something sounds, as broadcasters and streaming services measure
//! it (ITU-R BS.1770, in LUFS), and the gain that brings it to a goal.

/// Where streaming services bring sound to.
pub const GOAL: f32 = -14.0;
/// No peak goes above this after a gain.
pub const CEILING: f32 = -1.0;
/// How long each measured piece is, in seconds: four make a block.
pub const STEP: f32 = 0.1;

/// A two-pole filter, as the standard describes its weighting.
#[derive(Clone, Copy, Debug)]
struct Biquad {
  b: [f64; 3],
  a: [f64; 2],
  z: [f64; 2],
}

impl Biquad {
  fn run(&mut self, x: f64) -> f64 {
    let y = self.b[0] * x + self.z[0];
    self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
    self.z[1] = self.b[2] * x - self.a[1] * y;
    y
  }
}

/// The two filters of the "K" weighting, for any rate.
fn weighting(rate: f64) -> [Biquad; 2] {
  use std::f64::consts::PI;
  // A shelf that lifts the highs, as the head does.
  let (f0, g, q) = (
    1_681.974_450_955_533,
    3.999_843_853_973_347,
    0.707_175_236_955_419_6,
  );
  let k = (PI * f0 / rate).tan();
  let vh = 10f64.powf(g / 20.0);
  let vb = vh.powf(0.499_666_774_154_541_6);
  let a0 = 1.0 + k / q + k * k;
  let shelf = Biquad {
    b: [
      (vh + vb * k / q + k * k) / a0,
      2.0 * (k * k - vh) / a0,
      (vh - vb * k / q + k * k) / a0,
    ],
    a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    z: [0.0; 2],
  };
  // And one that takes away the lowest.
  let (f0, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
  let k = (PI * f0 / rate).tan();
  let a0 = 1.0 + k / q + k * k;
  let high = Biquad {
    b: [1.0, -2.0, 1.0],
    a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    z: [0.0; 2],
  };
  [shelf, high]
}

/// Measures sound as it comes, in pieces of [`STEP`]: how much energy each
/// has, and the highest peak.
#[derive(Clone, Debug)]
pub struct Meter {
  filters: Vec<[Biquad; 2]>,
  per_step: usize,
  done: usize,
  sum: f64,
  /// The weighted energy of each piece.
  pub steps: Vec<f32>,
  pub peak: f32,
}

impl Meter {
  #[must_use]
  pub fn new(rate: u32, channels: u16) -> Self {
    let rate = rate.max(1);
    Self {
      filters: vec![weighting(f64::from(rate)); usize::from(channels.max(1))],
      per_step: ((rate as f32 * STEP) as usize).max(1),
      done: 0,
      sum: 0.0,
      steps: Vec::new(),
      peak: 0.0,
    }
  }

  /// Interleaved samples, from -1 to 1.
  pub fn feed(&mut self, samples: &[f32]) {
    let channels = self.filters.len();
    for frame in samples.chunks_exact(channels) {
      for (sample, f) in frame.iter().zip(&mut self.filters) {
        self.peak = self.peak.max(sample.abs());
        let [boost, cut] = f;
        let weighted = cut.run(boost.run(f64::from(*sample)));
        self.sum += weighted * weighted;
      }
      self.done += 1;
      if self.done == self.per_step {
        self.steps.push((self.sum / self.per_step as f64) as f32);
        self.done = 0;
        self.sum = 0.0;
      }
    }
  }
}

fn lufs(energy: f64) -> f64 {
  -0.691 + 10.0 * energy.max(1e-12).log10()
}

/// How loud the pieces are as a whole, gated as the standard says: silence
/// and what is much quieter than the rest don't count. None for silence.
#[must_use]
pub fn integrated(steps: &[f32]) -> Option<f32> {
  // Blocks of 400 ms, a new one every 100 ms.
  let blocks: Vec<f64> = steps
    .windows(4)
    .map(|w| w.iter().map(|e| f64::from(*e)).sum::<f64>() / 4.0)
    .collect();
  let blocks = if blocks.is_empty() && !steps.is_empty() {
    vec![steps.iter().map(|e| f64::from(*e)).sum::<f64>() / steps.len() as f64]
  } else {
    blocks
  };
  let loud: Vec<f64> = blocks.into_iter().filter(|e| lufs(*e) > -70.0).collect();
  if loud.is_empty() {
    return None;
  }
  let mean = loud.iter().sum::<f64>() / loud.len() as f64;
  let gate = lufs(mean) - 10.0;
  let kept: Vec<f64> = loud.into_iter().filter(|e| lufs(*e) > gate).collect();
  let mean = kept.iter().sum::<f64>() / kept.len().max(1) as f64;
  Some(lufs(mean) as f32)
}

/// The gain in decibels that brings sound so loud to `goal`, short of its
/// peak going over [`CEILING`].
#[must_use]
pub fn gain_to(goal: f32, loudness: f32, peak: f32) -> f32 {
  let wanted = goal - loudness;
  let room = CEILING - 20.0 * peak.max(1e-6).log10();
  wanted.min(room)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn tone(rate: u32, hz: f32, level: f32, seconds: f32) -> Vec<f32> {
    let n = (rate as f32 * seconds) as usize;
    (0..n)
      .flat_map(|i| {
        let x = level * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
        [x, x]
      })
      .collect()
  }

  #[test]
  fn a_full_tone_at_1_khz_measures_as_the_standard_says() {
    // A sine at 0 dBFS in both channels, 1 kHz: -0.0 dB of weighting, and
    // the two channels add 3 dB, so about +0 LUFS.
    for rate in [44_100, 48_000] {
      let mut m = Meter::new(rate, 2);
      m.feed(&tone(rate, 1000.0, 1.0, 3.0));
      let got = integrated(&m.steps).expect("not silence");
      assert!((got - 0.0).abs() < 0.3, "{rate}: {got}");
      assert!((m.peak - 1.0).abs() < 1e-3);
    }
  }

  #[test]
  fn quieter_is_quieter_by_as_much_and_silence_is_none() {
    let mut m = Meter::new(48_000, 2);
    m.feed(&tone(48_000, 1000.0, 0.1, 3.0));
    let got = integrated(&m.steps).expect("not silence");
    assert!((got + 20.0).abs() < 0.3, "{got}");
    let mut quiet = Meter::new(48_000, 2);
    quiet.feed(&vec![0.0; 48_000 * 2]);
    assert_eq!(integrated(&quiet.steps), None);
  }

  #[test]
  fn the_gain_stops_short_of_the_ceiling() {
    assert!((gain_to(-14.0, -20.0, 0.1) - 6.0).abs() < 1e-4);
    // A peak at -3 dBFS leaves 2 dB.
    let peak = 10f32.powf(-3.0 / 20.0);
    assert!((gain_to(-14.0, -20.0, peak) - 2.0).abs() < 1e-3);
    assert!(
      (gain_to(-14.0, -6.0, 0.9) + 8.0).abs() < 1e-4,
      "louder comes down"
    );
  }
}
