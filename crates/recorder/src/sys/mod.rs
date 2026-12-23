//! Recording with what Windows has for it: `Windows.Graphics.Capture` for the
//! screen, the sound's own loopback, and the encoder of the graphics card.

mod card;
pub mod ear;
pub mod film;
pub mod screen;

use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use editor_core::Us;
use editor_core::mix::{frames_to_us, us_to_frames};
use editor_core::sys::win::{explain, reader};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Media::MediaFoundation::IMFDXGIDeviceManager;
use windows::Win32::Media::timeBeginPeriod;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::HiDpi::{
  DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::{Error, Interface as _, Result};

use crate::clock::Clock;
use crate::plan;
use crate::sound::{self, Track};
use crate::wire::{Ask, Said, Wish};
use ear::{Ear, From};
use film::Film;
use screen::Screen;

/// Sound arrives a little after it was heard: it is written that much later.
const LATE: Us = 300_000;
/// How often it is said how long it is.
const TELL: Duration = Duration::from_millis(200);

/// The computer's clock, which the screen and the sound go by too.
#[must_use]
pub fn now() -> Us {
  static PER_SECOND: OnceLock<i64> = OnceLock::new();
  let per_second = *PER_SECOND.get_or_init(|| {
    let mut n = 0;
    // SAFETY: writes the number; doesn't fail since Windows XP.
    let _ = unsafe { QueryPerformanceFrequency(&raw mut n) };
    n.max(1)
  });
  let mut n = 0;
  // SAFETY: as above.
  let _ = unsafe { QueryPerformanceCounter(&raw mut n) };
  (i128::from(n) * 1_000_000 / i128::from(per_second)) as Us
}

/// The graphics card, as what draws and as what encodes.
pub struct Card {
  pub device: ID3D11Device,
  pub manager: &'static IMFDXGIDeviceManager,
}

impl Card {
  /// # Errors
  /// If there is none that works with video.
  pub fn new() -> Result<Self> {
    let manager = reader::card().ok_or_else(Error::empty)?;
    let mut device: Option<ID3D11Device> = None;
    // SAFETY: the handle is closed again; what is asked for is of the kind
    // that its place is.
    unsafe {
      let handle: HANDLE = manager.OpenDeviceHandle()?;
      let got = manager.GetVideoService(handle, &ID3D11Device::IID, (&raw mut device).cast());
      let _ = manager.CloseDeviceHandle(handle);
      got?;
    }
    let device = device.ok_or_else(Error::empty)?;
    Ok(Self { device, manager })
  }
}

/// Done once per process, before anything else here.
pub fn prepare() {
  // SAFETY: settings of this process: places on the screen are in its own
  // pixels, and waiting is exact while it records.
  unsafe {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let _ = timeBeginPeriod(1);
  }
  reader::start();
}

/// Records as wished until it is told to stop. Gives how long the recording
/// is, and how many bytes.
///
/// # Errors
/// In words for the user, if there is no recording.
pub fn record(
  wish: &Wish,
  asked: &Receiver<Ask>,
  say: &mut dyn FnMut(Said),
) -> std::result::Result<(i64, u64), String> {
  prepare();
  let screen = || {
    let card = Card::new()?;
    let screen = if wish.made_up {
      Screen::made_up(&card, wish.screen)?
    } else {
      Screen::open(&card, wish.screen, wish.pointer)?
    };
    Ok((card, screen))
  };
  let (card, screen) = screen().map_err(|e: Error| explain(&e))?;
  record_from(&card, &screen, wish, asked, say)
}

/// [`record`], of a screen that is open already.
///
/// # Errors
/// As there.
pub fn record_from(
  card: &Card,
  screen: &Screen,
  wish: &Wish,
  asked: &Receiver<Ask>,
  say: &mut dyn FnMut(Said),
) -> std::result::Result<(i64, u64), String> {
  let long = Take::new(wish, card, screen)
    .and_then(|take| take.run(asked, say))
    .map_err(|e| explain(&e))?;
  let bytes = std::fs::metadata(&wish.to).map_or(0, |m| m.len());
  Ok((long, bytes))
}

/// One recording while it is made.
struct Take<'a> {
  wish: &'a Wish,
  card: &'a Card,
  screen: &'a Screen,
  /// None only while it is begun again.
  film: Option<Film>,
  clock: Clock,
  /// The computer, and the microphone.
  ears: [Option<Ear>; 2],
  tracks: [Track; 2],
  /// So many frames of sound are written.
  heard: i64,
  /// The next picture.
  next: i64,
}

/// Goes on, or is over.
#[derive(PartialEq, Eq)]
enum Then {
  On,
  Stop,
}

impl<'a> Take<'a> {
  fn new(wish: &'a Wish, card: &'a Card, screen: &'a Screen) -> Result<Self> {
    let film = Film::new(wish, card, screen, true)?;
    Ok(Self {
      wish,
      card,
      screen,
      film: Some(film),
      clock: Clock::new(now()),
      ears: [const { None }; 2],
      tracks: [Track::new(wish.sound), Track::new(wish.microphone)],
      heard: 0,
      next: 0,
    })
  }

  /// When a picture is shown.
  fn time(&self, picture: i64) -> Us {
    picture * 1_000_000 / i64::from(self.wish.fps.max(1))
  }

  fn run(mut self, asked: &Receiver<Ask>, say: &mut dyn FnMut(Said)) -> Result<Us> {
    self.listen(0, self.wish.sound, say);
    self.listen(1, self.wish.microphone, say);
    self.clock = Clock::new(now());
    say(Said::Began);
    let mut told = Instant::now();
    while self.answer(asked, say) == Then::On {
      let at = self.clock.long(now());
      if self.clock.is_paused() || at < self.time(self.next) {
        let wait = if self.clock.is_paused() {
          15_000
        } else {
          (self.time(self.next) - at).min(15_000)
        };
        std::thread::sleep(Duration::from_micros(wait.unsigned_abs()));
        continue;
      }
      // Pictures it was too slow for are left out.
      let due = at * i64::from(self.wish.fps.max(1)) / 1_000_000;
      self.next = self.next.max(due);
      self.write(at)?;
      self.next += 1;
      if told.elapsed() >= TELL {
        told = Instant::now();
        say(Said::At(at));
      }
    }
    let end = self.clock.long(now());
    // What was heard last is still on its way.
    std::thread::sleep(Duration::from_micros(LATE.unsigned_abs()));
    self.sound(end)?;
    let film = self.film.take().ok_or_else(Error::empty)?;
    let Some(begun) = film.from else {
      // Nothing was ever shown.
      return Err(Error::empty());
    };
    film.end()?;
    Ok(end - begun)
  }

  /// A picture, and the sound up to a little before it. A graphics card's
  /// encoder that turns out not to take them is left for Windows' own: that
  /// shows with the first ones.
  fn write(&mut self, at: Us) -> Result<()> {
    let (from, to) = (self.time(self.next), self.time(self.next + 1));
    let film = self.film.as_mut().ok_or_else(Error::empty)?;
    let written = film
      .picture(self.card, self.screen, from, to - from)
      .and_then(|()| self.sound(at - LATE));
    let Err(why) = written else { return Ok(()) };
    if !self.film.as_ref().is_some_and(Film::is_new) {
      return Err(why);
    }
    eprintln!("recorder: not with the card's encoder: {why}");
    // It has the file open.
    self.film = None;
    self.film = Some(Film::new(self.wish, self.card, self.screen, false)?);
    Ok(())
  }

  /// Writes the sound up to a time.
  fn sound(&mut self, to: Us) -> Result<()> {
    for (ear, track) in self.ears.iter().zip(&mut self.tracks) {
      let Some(ear) = ear else { continue };
      while let Ok(heard) = ear.heard.try_recv() {
        // In a pause, or from before it.
        if let Some(at) = self.clock.at(heard.at) {
          track.hear(us_to_frames(at), &heard.sound);
        }
      }
    }
    let film = self.film.as_mut().ok_or_else(Error::empty)?;
    let Some(begun) = film.from else {
      return Ok(());
    };
    self.heard = self.heard.max(us_to_frames(begun));
    let to = us_to_frames(to);
    if to <= self.heard {
      return Ok(());
    }
    let mut out = vec![0.0; (to - self.heard) as usize * 2];
    sound::mix(&mut self.tracks, self.heard, &mut out);
    let from = frames_to_us(self.heard);
    film
      .sound(&out, from, frames_to_us(to) - from)
      .inspect(|()| self.heard = to)
  }

  /// Opens a device the first time it is wanted. From then on it is heard,
  /// even while it is switched off: so it is there at once.
  fn listen(&mut self, which: usize, on: bool, say: &mut dyn FnMut(Said)) {
    if on && self.ears[which].is_none() {
      let from = match (self.wish.made_up, which) {
        (true, _) => From::Tone([440.0, 660.0][which]),
        (false, 0) => From::Computer,
        (false, _) => From::Microphone,
      };
      match Ear::open(from) {
        Ok(ear) => self.ears[which] = Some(ear),
        // Without speakers there is nothing to hear, which is no trouble.
        Err(_) if which == 0 => {}
        Err(why) => say(Said::Deaf(explain(&why))),
      }
    }
    let on = on && self.ears[which].is_some();
    self.tracks[which].turn(on);
  }

  fn answer(&mut self, asked: &Receiver<Ask>, say: &mut dyn FnMut(Said)) -> Then {
    loop {
      match asked.try_recv() {
        Ok(Ask::Pause(on)) => {
          self.clock.pause(on, now());
          say(Said::At(self.clock.long(now())));
        }
        Ok(Ask::Sound(on)) => self.listen(0, on, say),
        Ok(Ask::Microphone(on)) => self.listen(1, on, say),
        Ok(Ask::Start(_)) => {}
        Err(TryRecvError::Empty) => return Then::On,
        // Told to, or nobody is there any more.
        Ok(Ask::Stop) | Err(TryRecvError::Disconnected) => return Then::Stop,
      }
    }
  }
}

/// The part of the screen in the file, and the size it has there.
fn shape(wish: &Wish) -> (crate::Area, (u32, u32)) {
  let part = plan::part(wish.screen, wish.part);
  (part, plan::size(part))
}
