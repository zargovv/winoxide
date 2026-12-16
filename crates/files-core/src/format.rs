//! Figures as text.

/// A file's size, in the 1024-based units Windows uses.
#[must_use]
pub fn size(v: u64) -> String {
  const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
  if v == 0 {
    return "0 KB".into();
  }
  let mut v = v as f64 / 1024.0;
  let mut unit = UNITS[0];
  for next in &UNITS[1..] {
    if v < 1024.0 {
      break;
    }
    v /= 1024.0;
    unit = next;
  }
  if unit == "KB" {
    // Like Explorer: no file that holds something takes 0 KB.
    format!("{:.0} KB", v.ceil())
  } else if v < 100.0 {
    format!("{v:.1} {unit}")
  } else {
    format!("{v:.0} {unit}")
  }
}

/// "1 item", "3 items".
#[must_use]
pub fn count(n: usize, one: &str) -> String {
  if n == 1 {
    format!("1 {one}")
  } else {
    format!("{n} {one}s")
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn sizes_read_like_explorers() {
    assert_eq!(size(0), "0 KB");
    assert_eq!(size(1), "1 KB");
    assert_eq!(size(1025), "2 KB");
    assert_eq!(size(5 << 20), "5.0 MB");
    assert_eq!(size(250 << 30), "250 GB");
    assert_eq!(size(5 << 40), "5.0 TB");
  }

  #[test]
  fn one_is_not_many() {
    assert_eq!(count(1, "item"), "1 item");
    assert_eq!(count(0, "item"), "0 items");
  }
}
