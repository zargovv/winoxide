//! The process that reads and writes media for the editor's window. Codecs
//! are Windows' and other people's, and files come from anywhere: one that
//! crashes or hangs takes only this process with it.
//!
//! What it is told is read on the main thread; pictures for the window are
//! made on one thread, writing a file on another, and looking into files on
//! threads of their own, so that nothing waits for anything else.

use std::io::{self, BufWriter, Write as _};
#[cfg(any(target_os = "windows", test))]
use std::sync::mpsc::Receiver;
use std::sync::mpsc::{self, Sender};

use crate::wire::{Said, Tell};

/// The argument that makes our program the editor's media process.
pub const FLAG: &str = "--edit-media";

/// Says what there is to say, one message after the other.
fn speaker() -> Sender<Said> {
  let (tx, rx) = mpsc::channel::<Said>();
  let _ = std::thread::Builder::new()
    .name("editor-out".into())
    .spawn(move || {
      let mut out = BufWriter::new(io::stdout());
      while let Ok(said) = rx.recv() {
        if said.send(&mut out).and_then(|()| out.flush()).is_err() {
          // Nobody listens any more.
          std::process::exit(0);
        }
      }
    });
  tx
}

/// Serves the window until it is gone.
pub fn serve() -> ! {
  let say = speaker();
  let work = sys::Work::start(say);
  let mut input = io::stdin().lock();
  while let Ok(tell) = Tell::receive(&mut input) {
    work.take(tell);
  }
  work.end();
  std::process::exit(0);
}

/// Hands each message to whoever does it.
#[cfg(target_os = "windows")]
fn route(tell: Tell, preview: &Sender<Tell>, export: &Sender<Tell>, look: impl Fn(Tell)) {
  match tell {
    Tell::Probe { .. } | Tell::Overview { .. } | Tell::Thumbs { .. } => look(tell),
    Tell::Export(_) => {
      let _ = export.send(tell);
    }
    other => {
      let _ = preview.send(other);
    }
  }
}

/// The newest of what waits: older pictures asked for are no longer wanted.
#[cfg(any(target_os = "windows", test))]
fn newest(first: Tell, rest: &Receiver<Tell>) -> Vec<Tell> {
  let mut all = vec![first];
  while let Ok(more) = rest.try_recv() {
    all.push(more);
  }
  let last_show = all.iter().rposition(|t| matches!(t, Tell::Show { .. }));
  let mut kept = Vec::new();
  for (i, t) in all.into_iter().enumerate() {
    if matches!(t, Tell::Show { .. }) && Some(i) != last_show {
      continue;
    }
    kept.push(t);
  }
  kept
}

#[cfg(target_os = "windows")]
mod sys {
  use std::sync::atomic::{AtomicBool, Ordering};
  use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
  use std::sync::{Arc, PoisonError};
  use std::time::{Duration, Instant};

  use photos::Reader;
  use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

  use super::{newest, route};
  use crate::loudness::Meter;
  use crate::model::{Facts, Project, Us};
  use crate::plan;
  use crate::sys::win::layers::{self, Care, Layers};
  use crate::sys::win::play::{Playing, Shared};
  use crate::sys::win::reader::{self, Pictures, Sound};
  use crate::sys::win::{explain, write};
  use crate::wire::{Export, Said, Tell};

  pub struct Work {
    say: Sender<Said>,
    preview: Sender<Tell>,
    export: Sender<Tell>,
    cancel: Arc<AtomicBool>,
    /// A file is being written.
    writing: Arc<AtomicBool>,
    /// Playing starts or stops: that doesn't wait for a picture.
    hurry: Arc<AtomicBool>,
  }

  fn thread(name: &str, f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new()
      .name(name.into())
      .spawn(move || {
        // SAFETY: this thread's own apartment.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        f();
      });
  }

  impl Work {
    pub fn start(say: Sender<Said>) -> Self {
      reader::start();
      let project: Shared = Arc::default();
      let (preview, shown) = mpsc::channel();
      let (export, exports) = mpsc::channel();
      let cancel = Arc::new(AtomicBool::new(false));
      let hurry = Arc::new(AtomicBool::new(false));
      let (s, p) = (say.clone(), project.clone());
      let soon = hurry.clone();
      thread("editor-preview", move || show(&shown, &p, &s, &soon));
      let writing = Arc::new(AtomicBool::new(false));
      let (s, c, w) = (say.clone(), cancel.clone(), writing.clone());
      thread("editor-export", move || {
        while let Ok(tell) = exports.recv() {
          if let Tell::Export(e) = tell {
            w.store(true, Ordering::SeqCst);
            let _ = s.send(exporting(&e, &project, &s, &c));
            w.store(false, Ordering::SeqCst);
          }
        }
      });
      Self {
        say,
        preview,
        export,
        cancel,
        writing,
        hurry,
      }
    }

    /// The window is gone: a file half written goes too, if it can be had in
    /// a while.
    pub fn end(&self) {
      self.cancel.store(true, Ordering::SeqCst);
      let began = Instant::now();
      while self.writing.load(Ordering::SeqCst) && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
      }
    }

    pub fn take(&self, tell: Tell) {
      match tell {
        Tell::Cancel => return self.cancel.store(true, Ordering::SeqCst),
        // Here, not where it is written: canceled before it began counts.
        Tell::Export(_) => self.cancel.store(false, Ordering::SeqCst),
        Tell::Play(_) => self.hurry.store(true, Ordering::Relaxed),
        _ => {}
      }
      let say = self.say.clone();
      route(tell, &self.preview, &self.export, move |t| {
        let say = say.clone();
        thread("editor-look", move || look(t, &say));
      });
    }
  }

  /// What a file holds.
  fn holds(path: &std::path::Path) -> windows::core::Result<Facts> {
    if photos::is_photo(path) {
      return Reader::new()?.size(path).map(Facts::photo);
    }
    reader::facts(path)
  }

  /// Looks into a file.
  fn look(tell: Tell, say: &Sender<Said>) {
    match tell {
      Tell::Probe { n, path } => {
        let said = match holds(&path) {
          Ok(facts) => Said::Facts { n, facts },
          Err(e) => Said::Failed {
            n,
            why: explain(&e),
          },
        };
        let _ = say.send(said);
      }
      Tell::Overview { n, path, stream } => {
        if let Ok(said) = overview(n, &path, stream) {
          let _ = say.send(said);
        }
      }
      Tell::Thumbs {
        n,
        path,
        times,
        height,
      } => {
        let Ok(facts) = holds(&path) else {
          return;
        };
        let Some((w, h, _)) = facts.video else { return };
        let size = plan::fit((w, h), (height * 4, height));
        if facts.is_photo() {
          let small = Reader::new().and_then(|r| layers::photo(&r, &path, size));
          if let (Ok(s), Some(at)) = (small, times.first().copied()) {
            let (size, nv12) = (s.size, s.nv12);
            let _ = say.send(Said::Thumb { n, at, size, nv12 });
          }
          return;
        }
        let Ok(mut p) = Pictures::open(&path, size) else {
          return;
        };
        for at in times {
          if let Ok(Some(nv12)) = p.at(at, || false) {
            let size = p.size;
            if say.send(Said::Thumb { n, at, size, nv12 }).is_err() {
              return;
            }
          }
        }
      }
      _ => {}
    }
  }

  /// The whole sound of a file, drawn small and measured.
  fn overview(n: u32, path: &std::path::Path, stream: u8) -> windows::core::Result<Said> {
    let mut sound = Sound::open(path, stream)?;
    let rate = sound.rate();
    let channels = sound.channels().max(1);
    let mut meter = Meter::new(rate, channels as u16);
    let per_wave = (rate as usize / 100).max(1);
    let per_step = (rate as usize / 10).max(1);
    let (mut wave, mut peaks) = (Vec::new(), Vec::new());
    let (mut low, mut high, mut peak, mut count) = (0f32, 0f32, 0f32, 0usize);
    while let Some(raw) = sound.next_heard()? {
      meter.feed(&raw);
      for frame in raw.chunks_exact(channels) {
        let mono = frame.iter().sum::<f32>() / channels as f32;
        low = low.min(mono);
        high = high.max(mono);
        peak = peak.max(frame.iter().fold(0f32, |m, v| m.max(v.abs())));
        count += 1;
        if count.is_multiple_of(per_wave) {
          let byte = |v: f32| (v.clamp(-1.0, 1.0) * 127.0) as i8;
          wave.push((byte(low), byte(high)));
          (low, high) = (0.0, 0.0);
        }
        if count.is_multiple_of(per_step) {
          peaks.push(peak);
          peak = 0.0;
        }
      }
    }
    let steps = meter.steps;
    peaks.resize(steps.len(), 0.0);
    Ok(Said::Overview {
      n,
      stream,
      wave,
      steps,
      peaks,
    })
  }

  /// Pictures for the window: where it asks, or where playing is.
  fn show(told: &Receiver<Tell>, project: &Shared, say: &Sender<Said>, hurry: &Arc<AtomicBool>) {
    let mut layers = Layers::new(Care::Quick, hurry.clone());
    let mut room = (640, 360);
    let mut playing: Option<Playing> = None;
    let mut last: Option<Us> = None;
    loop {
      let wait = if playing.is_some() {
        Duration::from_millis(15)
      } else {
        Duration::from_secs(3600)
      };
      let tells = match told.recv_timeout(wait) {
        Ok(first) => newest(first, told),
        Err(RecvTimeoutError::Timeout) => Vec::new(),
        Err(RecvTimeoutError::Disconnected) => return,
      };
      // After all that was told was taken: nothing is left that hurries.
      hurry.store(false, Ordering::Relaxed);
      let mut wanted = None;
      for tell in tells {
        match tell {
          Tell::Project(p) => {
            *project.lock().unwrap_or_else(PoisonError::into_inner) = p;
            // Changed under the picture: it is drawn again.
            wanted = wanted.or(last);
          }
          Tell::Show { at, room: r } => {
            room = r;
            wanted = Some(at);
          }
          Tell::Play(Some(from)) => {
            // The old one lets go of the speakers first.
            drop(playing.take());
            playing = Some(Playing::start(project.clone(), from, say.clone()));
          }
          Tell::Play(None) => {
            // The picture where it stopped may have been given up for this.
            wanted = playing.take().map(|p| p.at()).or(last);
          }
          _ => {}
        }
      }
      let p = project
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
      if let Some(play) = &playing {
        let at = play.at();
        if at >= p.length() {
          playing = None;
          let _ = say.send(Said::Ended);
        }
        wanted = Some(at);
      }
      if let Some(at) = wanted {
        last = Some(at);
        let frame = frame(&p, at, room, &mut layers);
        if hurry.load(Ordering::Relaxed) {
          continue;
        }
        if say.send(frame).is_err() {
          return;
        }
      }
    }
  }

  /// The whole frame at a time, as large as fits the room.
  fn frame(p: &Project, at: Us, room: (u32, u32), layers: &mut Layers) -> Said {
    if !p.has_pictures() {
      return Said::Frame {
        at,
        size: (0, 0),
        nv12: Vec::new(),
        titles: Vec::new(),
      };
    }
    let size = plan::fit(plan::frame(p, 0).size, room);
    // Even: color comes at half size.
    let size = ((size.0 & !1).max(2), (size.1 & !1).max(2));
    let nv12 = layers.frame(p, at, size, |_| {});
    Said::Frame {
      at,
      size,
      nv12,
      titles: layers.titles(size),
    }
  }

  /// Writes a file, telling how far it is.
  fn exporting(e: &Export, project: &Shared, say: &Sender<Said>, cancel: &AtomicBool) -> Said {
    let p = project
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
    let mut last = 0.0;
    let mut tell = |share: f32| {
      // Often enough to move smoothly, seldom enough not to flood. It may
      // start over, to get smaller.
      if share - last >= 0.002 || share >= 1.0 || share < last {
        last = share;
        let _ = say.send(Said::Progress(share));
      }
    };
    let progress = write::Progress {
      tell: &mut tell,
      cancel,
    };
    match write::export(&p, e, progress) {
      Ok((to, missed)) => Said::Exported(to, missed),
      Err(why) => Said::NotExported(why),
    }
  }
}

#[cfg(not(target_os = "windows"))]
mod sys {
  use std::sync::mpsc::Sender;

  use crate::wire::{Said, Tell};

  /// Elsewhere there are no codecs to ask.
  pub struct Work(Sender<Said>);

  impl Work {
    pub fn start(say: Sender<Said>) -> Self {
      Self(say)
    }

    #[expect(clippy::unused_self, reason = "the same as on Windows")]
    pub fn end(&self) {}

    #[expect(
      clippy::needless_pass_by_value,
      reason = "the same as on Windows, where it is used up"
    )]
    pub fn take(&self, tell: Tell) {
      let said = match tell {
        Tell::Probe { n, .. } => Said::Failed {
          n,
          why: "Media is read on Windows only".into(),
        },
        Tell::Export(_) => Said::NotExported("Media is written on Windows only".into()),
        _ => return,
      };
      let _ = self.0.send(said);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn only_the_newest_picture_is_made() {
    let (tx, rx) = mpsc::channel();
    for at in [2, 3] {
      tx.send(Tell::Show { at, room: (1, 1) }).expect("sent");
    }
    tx.send(Tell::Play(None)).expect("sent");
    let kept = newest(
      Tell::Show {
        at: 1,
        room: (1, 1),
      },
      &rx,
    );
    assert_eq!(
      kept,
      [
        Tell::Show {
          at: 3,
          room: (1, 1)
        },
        Tell::Play(None)
      ]
    );
  }
}
