//! A project as a file: plain text, one line for each file, track and clip,
//! so that it can be read by eye and still be read when more is added later.
//!
//! ```text
//! winoxide-editor 1
//! next 12
//! source 1 8000000 video:1280x720@30 audio:48000x2 sounds:2 C:\clips\a b.mp4
//! track 2 video shown
//! clip 3 1 0 0 8000000 gain:0 in:0 out:0 link:5 stream:0
//! ```
//!
//! What follows `source` ends with the path, which may hold spaces. A line
//! that isn't known is passed over.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::model::{Clip, Facts, Lane, Project, Source, Track, Us};

/// What a project file is called after.
pub const EXTENSION: &str = "wxedit";
const FIRST: &str = "winoxide-editor";
const VERSION: u32 = 1;

/// The project, as text.
#[must_use]
pub fn write(p: &Project) -> String {
  let mut out = format!("{FIRST} {VERSION}\nnext {}\n", p.next_id());
  for s in &p.sources {
    let f = s.facts;
    let video = f
      .video
      .map_or("-".into(), |(w, h, fps)| format!("{w}x{h}@{fps}"));
    let audio = f.audio.map_or("-".into(), |(r, c)| format!("{r}x{c}"));
    let _ = writeln!(
      out,
      "source {} {} video:{video} audio:{audio} sounds:{} {}",
      s.id,
      f.length,
      f.sounds,
      s.path.display()
    );
  }
  for t in &p.tracks {
    let lane = if t.lane == Lane::Audio {
      "audio"
    } else {
      "video"
    };
    let muted = if t.muted { "muted" } else { "shown" };
    let _ = writeln!(out, "track {} {lane} {muted}", t.id);
    for c in &t.clips {
      let _ = writeln!(
        out,
        "clip {} {} {} {} {} gain:{} in:{} out:{} link:{} stream:{}",
        c.id,
        c.source,
        c.start,
        c.from,
        c.len,
        c.gain,
        c.fade_in,
        c.fade_out,
        c.link.unwrap_or(0),
        c.stream
      );
    }
  }
  out
}

/// A value after its name, such as `gain:` in `gain:-3`.
fn named<'a>(words: &[&'a str], name: &str) -> Option<&'a str> {
  words
    .iter()
    .find_map(|w| w.strip_prefix(name)?.strip_prefix(':'))
}

fn pair<T: std::str::FromStr>(text: &str, by: char) -> Option<(T, T)> {
  let (a, b) = text.split_once(by)?;
  Some((a.parse().ok()?, b.parse().ok()?))
}

fn source(rest: &str) -> Option<Source> {
  // The path is what is left after the six parts before it.
  let mut parts = rest.splitn(6, ' ');
  let id = parts.next()?.parse().ok()?;
  let length: Us = parts.next()?.parse().ok()?;
  let words: Vec<&str> = (0..3).filter_map(|_| parts.next()).collect();
  let path = PathBuf::from(parts.next()?);
  let video = named(&words, "video").and_then(|v| {
    let (size, fps) = v.split_once('@')?;
    let (w, h) = pair(size, 'x')?;
    Some((w, h, fps.parse().ok()?))
  });
  let audio = named(&words, "audio")
    .and_then(|a| pair::<u32>(a, 'x'))
    .map(|(r, c)| (r, c as u16));
  let sounds = named(&words, "sounds").and_then(|s| s.parse().ok());
  let facts = Facts {
    length,
    video,
    audio,
    sounds: sounds.unwrap_or(u8::from(audio.is_some())),
  };
  Some(Source { id, path, facts })
}

fn clip(rest: &str) -> Option<Clip> {
  let words: Vec<&str> = rest.split(' ').collect();
  let number = |i: usize| words.get(i)?.parse::<i64>().ok();
  let value = |name| named(&words, name).and_then(|v| v.parse::<i64>().ok());
  Some(Clip {
    id: u32::try_from(number(0)?).ok()?,
    source: u32::try_from(number(1)?).ok()?,
    start: number(2)?,
    from: number(3)?,
    len: number(4)?.max(1),
    gain: named(&words, "gain")
      .and_then(|g| g.parse().ok())
      .unwrap_or(0.0),
    fade_in: value("in").unwrap_or(0),
    fade_out: value("out").unwrap_or(0),
    link: value("link")
      .and_then(|l| u32::try_from(l).ok())
      .filter(|l| *l != 0),
    stream: value("stream")
      .and_then(|s| u8::try_from(s).ok())
      .unwrap_or(0),
  })
}

/// A project read back.
///
/// # Errors
/// In words, if it isn't a project of ours or is of a later version.
pub fn read(text: &str) -> Result<Project, String> {
  let mut lines = text.lines();
  let head = lines.next().unwrap_or_default();
  let version = head
    .strip_prefix(FIRST)
    .and_then(|v| v.trim().parse::<u32>().ok())
    .ok_or("This isn't a Winoxide Editor project")?;
  if version > VERSION {
    return Err("This project was saved by a newer Winoxide".into());
  }
  let (mut sources, mut tracks, mut next) = (Vec::new(), Vec::<Track>::new(), 0);
  for line in lines {
    let (kind, rest) = line
      .trim_end_matches('\r')
      .split_once(' ')
      .unwrap_or((line, ""));
    match kind {
      "next" => next = rest.trim().parse().unwrap_or(0),
      "source" => sources.extend(source(rest)),
      "track" => {
        let words: Vec<&str> = rest.split(' ').collect();
        let Some(id) = words.first().and_then(|w| w.parse().ok()) else {
          continue;
        };
        let lane = if words.get(1) == Some(&"audio") {
          Lane::Audio
        } else {
          Lane::Video
        };
        let mut t = Track::new(id, lane);
        t.muted = words.get(2) == Some(&"muted");
        tracks.push(t);
      }
      "clip" => {
        if let (Some(c), Some(t)) = (clip(rest), tracks.last_mut()) {
          t.clips.push(c);
        }
      }
      _ => {}
    }
  }
  // Numbers given later must not meet those already used.
  let most = tracks
    .iter()
    .flat_map(|t| {
      t.clips
        .iter()
        .map(|c| c.id.max(c.link.unwrap_or(0)))
        .chain([t.id])
    })
    .chain(sources.iter().map(|s| s.id))
    .max()
    .unwrap_or(0);
  let mut p = Project::from_parts(sources, tracks, next.max(most));
  for t in &mut p.tracks {
    t.sort();
  }
  if !p.tracks.iter().any(|t| t.lane == Lane::Video) {
    p.add_track(Lane::Video);
  }
  if !p.tracks.iter().any(|t| t.lane == Lane::Audio) {
    p.add_track(Lane::Audio);
  }
  Ok(p)
}

/// Files that aren't where the project says: looked for beside the project,
/// where a folder moved as a whole has them. Gives the names still missing.
/// Asks the disk.
pub fn find_moved(p: &mut Project, project_file: &Path) -> Vec<String> {
  let beside = project_file
    .parent()
    .map(Path::to_path_buf)
    .unwrap_or_default();
  let mut missing = Vec::new();
  for s in &mut p.sources {
    if s.path.exists() {
      continue;
    }
    let there = s.path.file_name().map(|n| beside.join(n));
    match there.filter(|t| t.exists()) {
      Some(t) => s.path = t,
      None => missing.push(s.path.display().to_string()),
    }
  }
  missing
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::model::SECOND;

  fn project() -> Project {
    let mut p = Project::new();
    let facts = Facts {
      length: 8 * SECOND,
      video: Some((1280, 720, 29.97)),
      audio: Some((48_000, 2)),
      sounds: 2,
    };
    let s = p.add_source(r"C:\clips\a b.mp4".into(), facts);
    p.place(s, SECOND, None);
    p.split(3 * SECOND, &[]);
    let ids: Vec<u32> = p.tracks[1].clips.iter().map(|c| c.id).collect();
    p.change(&ids[..1], |c| {
      c.gain = -3.5;
      c.fade_in = SECOND / 2;
    });
    p.tracks[2].muted = true;
    p
  }

  #[test]
  fn a_project_reads_back_as_it_was_written() {
    let p = project();
    let text = write(&p);
    assert!(text.starts_with("winoxide-editor 1\n"), "{text}");
    assert_eq!(read(&text), Ok(p));
  }

  #[test]
  fn what_isnt_known_is_passed_over() {
    let p = project();
    let text = write(&p).replace("\nnext", "\ncolor teal\nnext") + "marker 4000000 Intro\n";
    assert_eq!(read(&text.replace('\n', "\r\n")), Ok(p));
  }

  #[test]
  fn others_files_are_refused() {
    assert!(read("hello").is_err());
    assert_eq!(
      read("winoxide-editor 9\n"),
      Err("This project was saved by a newer Winoxide".to_string())
    );
    let empty = read("winoxide-editor 1\n").expect("an empty project");
    assert_eq!(empty.tracks.len(), 2, "a track of each kind");
  }
}
