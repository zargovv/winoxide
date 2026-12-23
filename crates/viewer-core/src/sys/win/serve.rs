//! The loop of the process: what it is told, what is due, and what may be
//! wanted next. It sleeps whenever nothing moves.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvError, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use photos::{Photo, Reader, fitted, largest};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Power::{
  ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::core::Error;

use super::film::{Film, Films, NO_CODEC, Went};
use super::keep::{self, Goal, Shot};
use super::moving::Moving;
use super::stage::{Shared, Stage};
use crate::helper::{Voice, Word, latest};
use crate::is_video;
use crate::player::WHOLE;
use crate::wire::{Facts, Kind, Said, Sound, Tell};

/// How many photos are read before they are asked for.
const AHEAD: usize = 4;
/// Without a screen to go by.
const PACE: Duration = Duration::from_millis(8);

/// What is shown.
enum Now {
  Nothing,
  Photo {
    full: (u32, u32),
    quarters: u8,
    /// Kept for as long as the window may look at them.
    kept: Vec<(u8, Shared)>,
  },
  Moving {
    moving: Moving,
    slots: [Shared; 2],
    at: usize,
  },
  Film(Box<Film>),
}

/// A photo that was read before it was asked for.
struct Ahead {
  path: PathBuf,
  room: (u32, u32),
  changed: Option<SystemTime>,
  photo: Photo,
}

struct Show<'a> {
  n: u32,
  path: PathBuf,
  now: Now,
  room: (u32, u32),
  stage: Stage,
  reader: Reader,
  /// Windows' media part, from the first video on.
  films: Option<Films>,
  soon: Vec<PathBuf>,
  ahead: Vec<Ahead>,
  voice: Voice,
  words: &'a Sender<Word>,
  /// The screen is kept on.
  awake: bool,
}

pub fn show(words: &Sender<Word>, heard: &Receiver<Word>, mut voice: Voice) {
  // SAFETY: the first COM call of the process, on its main thread.
  let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
  let ready = Stage::new().and_then(|stage| Ok((stage, Reader::new()?)));
  let (stage, reader) = match ready {
    Ok(ready) => ready,
    Err(e) => {
      while let Ok(word) = heard.recv() {
        if let Word::Told(Tell::Show { n, .. }) = word {
          voice.say(&Said::Failed(n, explain(&e)));
        }
      }
      return;
    }
  };
  let mut show = Show {
    n: 0,
    path: PathBuf::new(),
    now: Now::Nothing,
    room: (1, 1),
    stage,
    reader,
    films: None,
    soon: Vec::new(),
    ahead: Vec::new(),
    voice,
    words,
    awake: false,
  };
  while let Ok(word) = show.wait(heard) {
    let all = word.into_iter().chain(heard.try_iter()).collect();
    for word in latest(all) {
      match word {
        Word::Told(tell) => show.told(tell),
        Word::Happened(n, event) => show.happened(n, event),
        Word::Kept(said) => show.voice.say(&said),
        // What plays ends with it.
        Word::Over => return,
      }
    }
    show.due();
  }
}

impl Show<'_> {
  /// Waits for a word, or until something is due. Fails when it is over.
  fn wait(&mut self, heard: &Receiver<Word>) -> Result<Option<Word>, RecvError> {
    let for_ever = match &self.now {
      Now::Film(film) if film.is_lively() => {
        self.pace();
        return Ok(None);
      }
      Now::Moving { moving, .. } => {
        if let Some(due) = moving.due {
          let left = due.saturating_duration_since(Instant::now());
          return match heard.recv_timeout(left) {
            Ok(word) => Ok(Some(word)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
          };
        }
        true
      }
      Now::Photo { .. } => self.soon.is_empty(),
      Now::Nothing | Now::Film(_) => true,
    };
    if for_ever {
      return heard.recv().map(Some);
    }
    // Whatever was said meanwhile goes first.
    if let Ok(word) = heard.try_recv() {
      return Ok(Some(word));
    }
    self.look_ahead();
    Ok(None)
  }

  /// Until the screen shows its next picture.
  fn pace(&self) {
    let began = Instant::now();
    if let Some(output) = &self.stage.output {
      // SAFETY: only waits.
      let _ = unsafe { output.WaitForVBlank() };
    }
    // One that is off doesn't wait.
    if began.elapsed() < Duration::from_millis(1) {
      std::thread::sleep(PACE);
    }
  }

  fn told(&mut self, tell: Tell) {
    match tell {
      Tell::Show {
        n,
        path,
        room,
        sound,
        repeat,
      } => self.open(n, &path, room, sound, repeat),
      Tell::Room(wide, high) => self.set_room((wide, high)),
      Tell::Whole => {
        let shown = self.again(None);
        self.check(shown);
      }
      Tell::Turn(to) => {
        if let Now::Photo { quarters, .. } = &mut self.now {
          *quarters = to;
          let shown = self.again(Some(self.room));
          self.check(shown);
        }
      }
      Tell::Play(on) => self.film(|f| f.play(on)),
      Tell::Seek(to, exact) => self.film(|f| f.seek(to, exact)),
      Tell::Sound(sound) => self.film(|f| f.sound(sound)),
      Tell::Repeat(on) => self.film(|f| f.repeat(on)),
      Tell::Soon(all) => {
        self.ahead.retain(|a| all.contains(&a.path));
        self.soon = all;
        self.soon.truncate(AHEAD);
      }
      Tell::Copy(n) => self.keep(n, Goal::Clipboard),
      Tell::Save(n) => self.keep(n, Goal::File),
      Tell::Voices(on) => {
        if let (Now::Film(film), Some(films)) = (&mut self.now, &self.films) {
          film.voices(on, films);
        }
      }
    }
  }

  /// Copies or saves the picture that is shown. Only what has to be done here
  /// is: the rest takes a while.
  fn keep(&mut self, n: u32, goal: Goal) {
    let shot = match &self.now {
      _ if n != self.n => Err("Another file is shown already".into()),
      Now::Nothing => Err("There is no picture".into()),
      Now::Photo { quarters, .. } => Ok(Shot::Photo(*quarters)),
      Now::Moving { slots, at, .. } => {
        let slot = &slots[*at];
        let mut read = Err(Error::empty());
        let held = slot.draw(|texture| {
          read = self.stage.read(texture, slot.size);
          Ok(())
        });
        let pixels = held.and(read);
        let moving = pixels.map(|bgra| Shot::Pixels(bgra, slot.size, None));
        moving.map_err(|e| explain(&e))
      }
      Now::Film(film) => {
        let grabbed = film.grab(&self.stage);
        let shot = grabbed.map(|(bgra, size, at)| Shot::Pixels(bgra, size, Some(at)));
        shot.map_err(|e| explain(&e))
      }
    };
    keep::start(n, shot, goal, self.path.clone(), self.words);
  }

  fn film(&mut self, with: impl FnOnce(&mut Film)) {
    if let Now::Film(film) = &mut self.now {
      with(film);
    }
  }

  fn check(&mut self, done: windows::core::Result<()>) {
    if let Err(e) = done {
      self.voice.say(&Said::Failed(self.n, explain(&e)));
    }
  }

  fn open(&mut self, n: u32, path: &Path, room: (u32, u32), sound: Sound, repeat: bool) {
    self.n = n;
    self.path = path.into();
    self.room = room;
    self.soon.clear();
    // The last one ends first, with its sound.
    self.now = Now::Nothing;
    let shown = if is_video(path) {
      self.open_film(path, sound, repeat)
    } else {
      self.open_photo(path)
    };
    self.check(shown);
  }

  fn open_film(&mut self, path: &Path, sound: Sound, repeat: bool) -> windows::core::Result<()> {
    let films = match self.films.take() {
      Some(films) => films,
      None => Films::new(&self.stage)?,
    };
    let films = self.films.insert(films);
    let film = Film::open((self.n, path), films, self.room, sound, repeat, self.words)?;
    self.now = Now::Film(Box::new(film));
    Ok(())
  }

  fn open_photo(&mut self, path: &Path) -> windows::core::Result<()> {
    if let Some((moving, first)) = Moving::open(path) {
      let size = moving.size;
      self.say_photo(Kind::Moving, size);
      let mut slots = [self.stage.texture(size)?, self.stage.texture(size)?];
      for (slot, shared) in (0..).zip(&mut slots) {
        self.hand_over(slot, shared);
      }
      self.stage.fill(&slots[0], &first)?;
      self.voice.say(&Said::Frame(self.n, 0));
      self.now = Now::Moving {
        moving,
        slots,
        at: 0,
      };
      return Ok(());
    }
    let ready = self.ahead.iter().position(|a| {
      a.path == path && a.room == self.room && a.changed.is_some() && a.changed == changed(path)
    });
    let photo = match ready {
      Some(i) => self.ahead.swap_remove(i).photo,
      None => self.reader.read(path, Some(self.room), 0)?,
    };
    self.say_photo(Kind::Photo, photo.full);
    self.now = Now::Photo {
      full: photo.full,
      quarters: 0,
      kept: Vec::new(),
    };
    self.put(0, &photo)
  }

  fn say_photo(&mut self, kind: Kind, size: (u32, u32)) {
    let facts = Facts {
      kind,
      size,
      length: 0.0,
      sound: false,
    };
    self.voice.say(&Said::Is(self.n, facts));
  }

  fn hand_over(&mut self, slot: u8, shared: &mut Shared) {
    if let Some(handle) = shared.give() {
      self.voice.say(&Said::Texture {
        n: self.n,
        slot,
        handle,
        size: shared.size,
      });
    }
  }

  /// Shows a photo that was read, in a texture of its own: the window may
  /// still show the last one.
  fn put(&mut self, slot: u8, photo: &Photo) -> windows::core::Result<()> {
    let mut shared = self.stage.texture(photo.size)?;
    self.stage.fill(&shared, &photo.bgra)?;
    self.hand_over(slot, &mut shared);
    self.voice.say(&Said::Frame(self.n, slot));
    if let Now::Photo { kept, .. } = &mut self.now {
      kept.retain(|(s, _)| *s != slot);
      kept.push((slot, shared));
    }
    Ok(())
  }

  /// Reads the photo again, for a room or as large as it is.
  fn again(&mut self, room: Option<(u32, u32)>) -> windows::core::Result<()> {
    let Now::Photo { full, quarters, .. } = &mut self.now else {
      return Ok(());
    };
    let photo = self.reader.read(&self.path, room, *quarters)?;
    let turned = std::mem::replace(full, photo.full) != photo.full;
    if turned {
      self.say_photo(Kind::Photo, photo.full);
    }
    self.put(if room.is_some() { 0 } else { WHOLE }, &photo)
  }

  fn set_room(&mut self, room: (u32, u32)) {
    let before = std::mem::replace(&mut self.room, room);
    match &mut self.now {
      Now::Photo { full, .. } => {
        let size = |room| fitted(*full, room).min(largest(*full));
        if size(before) != size(room) {
          let shown = self.again(Some(room));
          self.check(shown);
        }
      }
      Now::Film(film) => film.room(room),
      Now::Nothing | Now::Moving { .. } => {}
    }
  }

  fn happened(&mut self, n: u32, event: u32) {
    let Now::Film(film) = &mut self.now else {
      return;
    };
    if n != self.n {
      return;
    }
    if let Went::Failed(why) = film.happened(event, &mut self.voice) {
      self.now = Now::Nothing;
      self.voice.say(&Said::Failed(n, why));
    }
  }

  /// Does what is due now.
  fn due(&mut self) {
    let mut watched = false;
    let done = match &mut self.now {
      Now::Film(film) => {
        watched = film.is_watched();
        if film.is_lively() {
          film.tick(&self.stage, &mut self.voice)
        } else {
          Ok(())
        }
      }
      Now::Moving { moving, slots, at } if moving.due.is_some_and(|due| due <= Instant::now()) => {
        let next = moving.turn();
        next.map_or(Ok(()), |bgra| {
          *at = (*at + 1) % slots.len();
          self.stage.fill(&slots[*at], &bgra).map(|drawn| {
            if drawn {
              self.voice.say(&Said::Frame(self.n, *at as u8));
            }
          })
        })
      }
      _ => Ok(()),
    };
    if let Now::Film(film) = &self.now
      && film.is_blind()
    {
      self.now = Now::Nothing;
      watched = false;
      self.voice.say(&Said::Failed(self.n, NO_CODEC.into()));
    }
    if done.is_err() {
      self.now = Now::Nothing;
      watched = false;
    }
    self.check(done);
    self.keep_awake(watched);
  }

  /// Has the screen stay on while a video plays, as every player does.
  fn keep_awake(&mut self, on: bool) {
    if std::mem::replace(&mut self.awake, on) == on {
      return;
    }
    let state = if on {
      ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
    } else {
      ES_CONTINUOUS
    };
    // SAFETY: about this thread only, and over with it.
    unsafe { SetThreadExecutionState(state) };
  }

  /// Reads one of the photos that are probably wanted next.
  fn look_ahead(&mut self) {
    let path = self.soon.remove(0);
    let there = |a: &Ahead| a.path == path && a.room == self.room;
    if is_video(&path) || self.ahead.iter().any(there) {
      return;
    }
    let changed = changed(&path);
    if let Ok(photo) = self.reader.read(&path, Some(self.room), 0) {
      self.ahead.retain(|a| a.path != path);
      self.ahead.push(Ahead {
        path,
        room: self.room,
        changed,
        photo,
      });
    }
  }
}

fn changed(path: &Path) -> Option<SystemTime> {
  std::fs::metadata(path).ok()?.modified().ok()
}

pub fn explain(e: &Error) -> String {
  /// "No imaging component", for a file no codec knows, or of which one is
  /// missing.
  const NO_CODEC: [i32; 2] = [0x8898_2F50_u32.cast_signed(), 0x8898_2F07_u32.cast_signed()];
  const NOT_FOUND: [i32; 2] = [0x8007_0002_u32.cast_signed(), 0x8007_0003_u32.cast_signed()];
  const REFUSED: i32 = 0x8007_0005_u32.cast_signed();
  let code = e.code().0;
  if NO_CODEC.contains(&code) {
    "Windows has no codec for this picture".into()
  } else if NOT_FOUND.contains(&code) {
    "This file isn't there anymore".into()
  } else if code == REFUSED {
    "You don't have permission to open this file".into()
  } else {
    format!("This file can't be shown: {}", e.message())
  }
}
