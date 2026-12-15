//! Figures as text.

#[must_use]
pub fn percent(v: f32) -> String {
  if v < 0.05 {
    "0%".to_string()
  } else if v < 10.0 {
    format!("{v:.1}%")
  } else {
    format!("{v:.0}%")
  }
}

/// Memory, in the 1024-based units Windows uses.
#[must_use]
pub fn bytes(v: u64) -> String {
  let mb = v as f64 / 1_048_576.0;
  if mb >= 1024.0 {
    format!("{:.1} GB", mb / 1024.0)
  } else if mb >= 100.0 {
    format!("{mb:.0} MB")
  } else {
    format!("{mb:.1} MB")
  }
}

/// A rate of bytes.
#[must_use]
pub fn rate(v: f32) -> String {
  let v = f64::from(v);
  if v < 1000.0 {
    "0 KB/s".to_string()
  } else if v < 1e6 {
    format!("{:.0} KB/s", v / 1e3)
  } else if v < 1e9 {
    format!("{:.1} MB/s", v / 1e6)
  } else {
    format!("{:.1} GB/s", v / 1e9)
  }
}

/// A network rate, in bits as connections are sold.
#[must_use]
pub fn bits(v: f32) -> String {
  let v = f64::from(v) * 8.0;
  if v < 1000.0 {
    "0 Kbps".to_string()
  } else if v < 1e6 {
    format!("{:.0} Kbps", v / 1e3)
  } else if v < 1e9 {
    format!("{:.1} Mbps", v / 1e6)
  } else {
    format!("{:.1} Gbps", v / 1e9)
  }
}

#[must_use]
pub fn uptime(secs: u64) -> String {
  let (d, h, m, s) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
  if d > 0 {
    format!("{d}d {h:02}:{m:02}:{s:02}")
  } else {
    format!("{h}:{m:02}:{s:02}")
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn figures_read_well() {
    assert_eq!(percent(0.01), "0%");
    assert_eq!(percent(3.12), "3.1%");
    assert_eq!(percent(47.6), "48%");
    assert_eq!(bytes(5 * 1_048_576), "5.0 MB");
    assert_eq!(bytes(2048 * 1_048_576), "2.0 GB");
    assert_eq!(rate(0.0), "0 KB/s");
    assert_eq!(rate(2_500_000.0), "2.5 MB/s");
    assert_eq!(bits(125_000.0), "1.0 Mbps");
    assert_eq!(uptime(90_061), "1d 01:01:01");
  }
}
