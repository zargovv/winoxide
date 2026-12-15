//! GPU engine counters. Windows names each `pid_1234_luid_0x…_0x…_phys_0_eng_3_engtype_3D`.

use std::collections::HashMap;

/// The parts of a counter's name that matter here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Engine<'a> {
  pub pid: u32,
  pub adapter: &'a str,
  /// Which engine of that adapter.
  pub engine: &'a str,
}

/// `None` for a name of another shape.
#[must_use]
pub fn engine(name: &str) -> Option<Engine<'_>> {
  let rest = name.strip_prefix("pid_")?;
  let (pid, rest) = rest.split_once("_luid_")?;
  let (adapter, rest) = rest.split_once("_phys_")?;
  Some(Engine {
    pid: pid.parse().ok()?,
    adapter,
    engine: rest,
  })
}

/// The adapter in a memory counter's name, `luid_0x…_0x…_phys_0`.
#[must_use]
pub fn adapter(name: &str) -> Option<&str> {
  Some(name.strip_prefix("luid_")?.split_once("_phys_")?.0)
}

/// How an adapter's identifier is spelled in those names.
#[must_use]
pub fn adapter_key(high: i32, low: u32) -> String {
  format!("0x{:08x}_0x{low:08x}", high.cast_unsigned())
}

/// The busiest engine, by process and by adapter. Engines work side by side,
/// so adding different ones up would pass 100 % for no reason.
#[must_use]
pub fn busiest(samples: &[(String, f64)]) -> (HashMap<u32, f32>, HashMap<String, f32>) {
  let mut by_pid: HashMap<u32, f32> = HashMap::new();
  let mut engines: HashMap<(&str, &str), f64> = HashMap::new();
  for (name, value) in samples {
    let Some(e) = engine(name) else { continue };
    let top = by_pid.entry(e.pid).or_default();
    *top = top.max(*value as f32).min(100.0);
    *engines.entry((e.adapter, e.engine)).or_default() += value;
  }
  let mut by_adapter: HashMap<String, f32> = HashMap::new();
  for ((adapter, _), value) in engines {
    let top = by_adapter.entry(adapter.to_lowercase()).or_default();
    *top = top.max(value as f32).min(100.0);
  }
  (by_pid, by_adapter)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn names_come_apart() {
    let e = engine("pid_42_luid_0x00000000_0x0000AB_phys_0_eng_3_engtype_3D").expect("an engine");
    assert_eq!(
      (e.pid, e.adapter, e.engine),
      (42, "0x00000000_0x0000AB", "0_eng_3_engtype_3D")
    );
    assert_eq!(engine("_Total"), None);
    assert_eq!(adapter("luid_0x0_0x1_phys_0"), Some("0x0_0x1"));
    assert_eq!(adapter_key(0, 0xAB), "0x00000000_0x000000ab");
  }

  #[test]
  fn the_busiest_engine_wins_and_processes_share_engines() {
    let s = |pid: u32, eng: u32, v: f64| (format!("pid_{pid}_luid_A_phys_0_eng_{eng}"), v);
    let (pids, adapters) = busiest(&[s(1, 0, 30.0), s(1, 1, 10.0), s(2, 0, 20.0)]);
    assert!((pids[&1] - 30.0).abs() < 1e-3);
    assert!((adapters["a"] - 50.0).abs() < 1e-3);
  }
}
