//! Reads the text in a picture. Windows does that, on this computer: nothing
//! is sent anywhere. It reads one language at a time and doesn't say how sure
//! it is, so each of the user's is tried, and what came out says which it was.

use std::fmt;

use image::RgbaImage;

#[cfg(target_os = "windows")]
mod win;

/// A line of text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
  /// Where it is in the picture: left, top, width and height.
  pub at: [f32; 4],
  pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
  /// Windows can't read any of the user's languages.
  NoLanguage,
  Failed(String),
}

impl fmt::Display for Trouble {
  fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
    match self {
      Self::NoLanguage => f.write_str("Windows can't read text in your languages"),
      Self::Failed(why) => f.write_str(why),
    }
  }
}

impl std::error::Error for Trouble {}

/// The lines in a picture, from the top. Takes a while.
///
/// # Errors
/// When Windows can't read any of the user's languages, or doesn't do it.
#[cfg(target_os = "windows")]
pub fn read(picture: &RgbaImage) -> Result<Vec<Line>, Trouble> {
  win::read(picture).map(meant)
}

/// # Errors
/// Always here: only Windows can do it.
#[cfg(not(target_os = "windows"))]
pub fn read(_: &RgbaImage) -> Result<Vec<Line>, Trouble> {
  let _ = meant(Vec::new());
  Err(Trouble::NoLanguage)
}

/// The text of some lines as it is copied.
#[must_use]
pub fn joined(lines: &[Line]) -> String {
  let all = lines.iter().map(|l| l.text.as_str());
  all.collect::<Vec<_>>().join("\r\n")
}

/// How many words there are.
#[must_use]
pub fn count(lines: &[Line]) -> usize {
  lines.iter().map(|l| words(&l.text).count()).sum()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
  text
    .split_whitespace()
    .filter(|w| w.contains(char::is_alphanumeric))
}

/// Letters of other scripts that a Latin one is taken for, and the other way
/// round: they say nothing about the language.
const ALIKE: &str = "авеікмнорстухјѕԁԛԝьαβεικνορτυχ";
/// So many of the words are in another script, or have letters English
/// doesn't, if that is what the picture is in.
const OTHER: f32 = 0.3;
const MORE: f32 = 0.05;

/// Of what came out for each language, the user's first one first: what it is
/// most likely in. One that writes with other letters reads Latin ones as
/// well, but not the other way round.
fn meant(read: Vec<Vec<Line>>) -> Vec<Line> {
  let share = |lines: &[Line], is: fn(char) -> bool| {
    let all: Vec<&str> = lines.iter().flat_map(|l| words(&l.text)).collect();
    let some = all.iter().filter(|w| w.contains(is)).count();
    some as f32 / all.len().max(1) as f32
  };
  let other = |c: char| {
    let low = c.to_lowercase().next().unwrap_or(c);
    c.is_alphabetic() && c >= '\u{370}' && !ALIKE.contains(low)
  };
  let more = |c: char| c.is_alphabetic() && ('\u{c0}'..'\u{370}').contains(&c);
  let best = |is: fn(char) -> bool, least: f32| {
    let shares = read.iter().map(|lines| share(lines, is));
    let all = shares.enumerate().filter(|(_, s)| *s >= least);
    // Of several that are as good, the first.
    all.reduce(|a, b| if b.1 > a.1 { b } else { a })
  };
  let at = best(other, OTHER).or_else(|| best(more, MORE));
  let at = at.map_or(0, |(at, _)| at);
  read.into_iter().nth(at).unwrap_or_default()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn said(all: &[&str]) -> Vec<Line> {
    let line = |text: &&str| Line {
      at: [0.0; 4],
      text: (*text).into(),
    };
    all.iter().map(line).collect()
  }

  #[test]
  fn the_language_is_the_one_that_makes_sense() {
    let english = said(&["Save the file as", "a picture"]);
    let taken = said(&["Ѕаvе thе filе аѕ", "а рiсturе"]);
    assert_eq!(meant(vec![english.clone(), taken]), english);
    let russian = said(&["Сохранить файл как", "Winoxide Explorer"]);
    let garbled = said(&["CoxpaHHTb cþaün KaK", "Winoxide Explorer"]);
    assert_eq!(meant(vec![garbled.clone(), russian.clone()]), russian);
    assert_eq!(meant(vec![russian.clone(), garbled]), russian);
    let german = said(&["Datei für später öffnen"]);
    assert_eq!(
      meant(vec![said(&["Datei fur spater offnen"]), german.clone()]),
      german
    );
    assert_eq!(meant(Vec::new()), said(&[]));
  }

  #[test]
  fn lines_are_copied_as_lines() {
    let lines = said(&["One  two -", "3"]);
    assert_eq!(joined(&lines), "One  two -\r\n3");
    assert_eq!(count(&lines), 3);
  }
}
