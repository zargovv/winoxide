//! A line typed to be run: a program with what it is told, or a document, a
//! folder, an address.

/// What to open, and what to tell it. A program's path may hold spaces
/// without being in quotes: the longest beginning that is there is taken.
/// `is_there` says whether a path is.
#[must_use]
pub fn split(line: &str, is_there: impl Fn(&str) -> bool) -> Option<(String, String)> {
  let line = line.trim();
  if line.is_empty() {
    return None;
  }
  if let Some(rest) = line.strip_prefix('"') {
    let (what, told) = rest.split_once('"').unwrap_or((rest, ""));
    return (!what.trim().is_empty()).then(|| (what.into(), told.trim().into()));
  }
  let ends = line.char_indices().filter(|(_, c)| *c == ' ');
  let ends: Vec<usize> = ends.map(|(i, _)| i).chain([line.len()]).collect();
  let whole = ends
    .iter()
    .rev()
    .copied()
    .find(|end| line[..*end].contains(['\\', '/']) && is_there(&line[..*end]));
  let end = whole.unwrap_or(ends[0]);
  Some((line[..end].into(), line[end..].trim().into()))
}

#[cfg(test)]
mod tests {
  use super::split;

  #[test]
  fn the_program_is_told_from_what_it_is_told() {
    let there = [r"C:\Program Files\App\app.exe", r"C:\My notes"];
    let run = |line: &str| {
      let (what, told) = split(line, |p| there.contains(&p))?;
      Some(format!("{what}|{told}"))
    };
    assert_eq!(run("notepad").as_deref(), Some("notepad|"));
    assert_eq!(run("  ping  -t host ").as_deref(), Some("ping|-t host"));
    assert_eq!(
      run(r"C:\Program Files\App\app.exe --flag C:\My notes").as_deref(),
      Some(r"C:\Program Files\App\app.exe|--flag C:\My notes")
    );
    assert_eq!(run(r"C:\My notes").as_deref(), Some(r"C:\My notes|"));
    assert_eq!(
      run(r#""C:\a b\c.exe" "x y""#).as_deref(),
      Some(r#"C:\a b\c.exe|"x y""#)
    );
    assert_eq!(
      run("https://example.com/a").as_deref(),
      Some("https://example.com/a|")
    );
    assert_eq!((run(""), run("  "), run(r#""""#)), (None, None, None));
  }
}
