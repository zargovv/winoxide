//! Turns counters since the start into rates over the last interval.

use std::collections::HashMap;
use std::time::Instant;

use crate::{Proc, ProcId, RawProc};

#[derive(Default)]
pub struct Rates {
  last: HashMap<ProcId, (i64, u64)>,
  at: Option<Instant>,
}

impl Rates {
  /// `raw` with its rates since the previous call; a process not seen
  /// before starts at zero. `processors` is how many logical ones there are.
  pub fn advance(&mut self, raw: Vec<RawProc>, processors: usize, now: Instant) -> Vec<Proc> {
    let secs = self
      .at
      .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64());
    let mut seen = HashMap::with_capacity(raw.len());
    let procs = raw
      .into_iter()
      .map(|raw| {
        seen.insert(raw.id, (raw.cpu_time, raw.io_bytes));
        let (mut cpu, mut io) = (0.0, 0.0);
        if let Some((time, bytes)) = self.last.get(&raw.id)
          && secs > 0.0
        {
          let spent = raw.cpu_time.saturating_sub(*time).max(0) as f64 / 1e7;
          cpu = (spent / secs / processors.max(1) as f64 * 100.0).min(100.0) as f32;
          io = (raw.io_bytes.saturating_sub(*bytes) as f64 / secs) as f32;
        }
        Proc { raw, cpu, io }
      })
      .collect();
    self.last = seen;
    self.at = Some(now);
    procs
  }
}

/// Busy share of each processor from two readings of its (idle, total) time.
#[derive(Default)]
pub struct CoreRates {
  last: Vec<(i64, i64)>,
}

impl CoreRates {
  pub fn advance(&mut self, now: Vec<(i64, i64)>) -> Vec<f32> {
    let busy = now
      .iter()
      .enumerate()
      .map(|(i, (idle, total))| {
        let Some((idle0, total0)) = self.last.get(i) else {
          return 0.0;
        };
        let span = total - total0;
        if span <= 0 {
          return 0.0;
        }
        ((1.0 - (idle - idle0) as f64 / span as f64) * 100.0).clamp(0.0, 100.0) as f32
      })
      .collect();
    self.last = now;
    busy
  }
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use super::*;

  fn raw(pid: u32, created: i64, cpu_time: i64, io_bytes: u64) -> RawProc {
    RawProc {
      id: ProcId { pid, created },
      cpu_time,
      io_bytes,
      ..RawProc::default()
    }
  }

  #[test]
  fn rates_are_per_second_and_per_machine() {
    let mut rates = Rates::default();
    let t = Instant::now();
    assert!(rates.advance(vec![raw(8, 1, 0, 0)], 4, t)[0].cpu.abs() < 1e-6);
    // Two seconds later: two seconds of one processor out of four.
    let procs = rates.advance(
      vec![raw(8, 1, 20_000_000, 1000)],
      4,
      t + Duration::from_secs(2),
    );
    assert!((procs[0].cpu - 25.0).abs() < 1e-3);
    assert!((procs[0].io - 500.0).abs() < 1e-3);
  }

  #[test]
  fn a_reused_id_starts_over() {
    let mut rates = Rates::default();
    let t = Instant::now();
    rates.advance(vec![raw(8, 1, 0, 0)], 1, t);
    let procs = rates.advance(
      vec![raw(8, 2, 90_000_000, 9)],
      1,
      t + Duration::from_secs(1),
    );
    assert!(procs[0].cpu.abs() < 1e-6);
  }

  #[test]
  fn cores_report_their_busy_share() {
    let mut cores = CoreRates::default();
    assert_eq!(cores.advance(vec![(0, 0)]), vec![0.0]);
    assert_eq!(cores.advance(vec![(25, 100)]), vec![75.0]);
    assert_eq!(cores.advance(vec![(25, 100)]), vec![0.0], "no time passed");
  }
}
