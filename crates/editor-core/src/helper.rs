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
  use std::collections::HashMap;
  use std::collections::hash_map::Entry;
  use std::sync::atomic::{AtomicBool, Ordering};
  use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
  use std::sync::{Arc, PoisonError};
  use std::time::Duration;

  use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

  use super::{newest, route};
  use crate::loudness::Meter;
  use crate::model::{Project, Us};
  use crate::plan;
  use crate::sys::win::play::{Playing, Shared};
  use crate::sys::win::reader::{self, Pictures, Pixels, Sound};
  use crate::sys::win::{explain, write};
  use crate::wire::{Said, Tell};

  pub struct Work {
    say: Sender<Said>,
    preview: Sender<Tell>,
    export: Sender<Tell>,
    cancel: Arc<AtomicBool>,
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
      let (s, p) = (say.clone(), project.clone());
      thread("editor-preview", move || show(&shown, &p, &s));
      let (s, c) = (say.clone(), cancel.clone());
      thread("editor-export", move || {
        exporting(&exports, &project, &s, &c);
      });
      Self {
        say,
        preview,
        export,
        cancel,
      }
    }

    pub fn take(&self, tell: Tell) {
      if tell == Tell::Cancel {
        self.cancel.store(true, Ordering::Relaxed);
        return;
      }
      let say = self.say.clone();
      route(tell, &self.preview, &self.export, move |t| {
        let say = say.clone();
        thread("editor-look", move || look(t, &say));
      });
    }
  }

  /// Looks into a file.
  fn look(tell: Tell, say: &Sender<Said>) {
    match tell {
      Tell::Probe { n, path } => {
        let said = match reader::facts(&path) {
          Ok(facts) => Said::Facts { n, facts },
          Err(e) => Said::Failed {
            n,
            why: explain(&e),
          },
        };
        let _ = say.send(said);
      }
      Tell::Overview { n, path } => {
        if let Ok(said) = overview(n, &path) {
          let _ = say.send(said);
        }
      }
      Tell::Thumbs {
        n,
        path,
        times,
        height,
      } => {
        let Ok(facts) = reader::facts(&path) else {
          return;
        };
        let Some((w, h, _)) = facts.video else { return };
        let size = plan::fit((w, h), (height * 4, height));
        let Ok(mut p) = Pictures::open(&path, size, Pixels::Nv12) else {
          return;
        };
        for at in times {
          if let Ok(Some(nv12)) = p.at(at) {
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
  fn overview(n: u32, path: &std::path::Path) -> windows::core::Result<Said> {
    let facts = reader::facts(path)?;
    let Some((rate, _)) = facts.audio else {
      return Err(windows::core::Error::empty());
    };
    let mut sound = Sound::open(path)?;
    let channels = sound.channels().max(1);
    let mut meter = Meter::new(rate, channels as u16);
    let per_wave = (rate as usize / 100).max(1);
    let per_step = (rate as usize / 10).max(1);
    let (mut wave, mut peaks) = (Vec::new(), Vec::new());
    let (mut low, mut high, mut peak, mut count) = (0f32, 0f32, 0f32, 0usize);
    while let Some((_, raw)) = sound.next_raw()? {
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
      wave,
      steps,
      peaks,
    })
  }

  /// Pictures for the window: where it asks, or where playing is.
  fn show(told: &Receiver<Tell>, project: &Shared, say: &Sender<Said>) {
    let mut pictures: HashMap<u32, Pictures> = HashMap::new();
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
      let mut wanted = None;
      for tell in tells {
        match tell {
          Tell::Project(p) => {
            *project.lock().unwrap_or_else(PoisonError::into_inner) = p;
            // Changed under the picture: it is drawn again.
            wanted = wanted.or(last);
          }
          Tell::Show { at, room: r } => {
            if r != room {
              pictures.clear();
              room = r;
            }
            wanted = Some(at);
          }
          Tell::Play(Some(from)) => {
            // The old one lets go of the speakers first.
            drop(playing.take());
            playing = Some(Playing::start(project.clone(), from));
          }
          Tell::Play(None) => playing = None,
          _ => {}
        }
      }
      let p = project
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
      if let Some(play) = &playing {
        let at = play.at();
        let _ = say.send(Said::Clock(at));
        if at >= p.length() {
          playing = None;
          let _ = say.send(Said::Ended);
        }
        wanted = Some(at);
      }
      if let Some(at) = wanted {
        last = Some(at);
        let frame = frame(&p, at, room, &mut pictures);
        if say.send(frame).is_err() {
          return;
        }
      }
    }
  }

  /// The picture at a time, as large as fits the room.
  fn frame(p: &Project, at: Us, room: (u32, u32), pictures: &mut HashMap<u32, Pictures>) -> Said {
    let none = Said::Frame {
      at,
      size: (0, 0),
      nv12: Vec::new(),
    };
    let Some(clip) = p.seen_at(at) else {
      return none;
    };
    pictures.retain(|id, _| p.clip(*id).is_some());
    if let Entry::Vacant(slot) = pictures.entry(clip.id) {
      let Some(source) = p.source(clip.source) else {
        return none;
      };
      let full = source.facts.video.map_or(room, |(w, h, _)| (w, h));
      let size = plan::fit(full, room);
      let Ok(pics) = Pictures::open(&source.path, size, Pixels::Nv12) else {
        return none;
      };
      slot.insert(pics);
    }
    let Some(pics) = pictures.get_mut(&clip.id) else {
      return none;
    };
    match pics.at(clip.source_time(at)) {
      Ok(Some(mut nv12)) => {
        plan::dim(&mut nv12, pics.size, clip.level(at));
        Said::Frame {
          at,
          size: pics.size,
          nv12,
        }
      }
      _ => none,
    }
  }

  fn exporting(told: &Receiver<Tell>, project: &Shared, say: &Sender<Said>, cancel: &AtomicBool) {
    while let Ok(tell) = told.recv() {
      let Tell::Export(e) = tell else { continue };
      cancel.store(false, Ordering::Relaxed);
      let p = project
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
      let mut last = 0.0;
      let mut tell = |share: f32| {
        // Often enough to move smoothly, seldom enough not to flood.
        if share - last >= 0.002 || share >= 1.0 {
          last = share;
          let _ = say.send(Said::Progress(share));
        }
      };
      let progress = write::Progress {
        tell: &mut tell,
        cancel,
      };
      let said = match write::export(&p, &e, progress) {
        Ok(()) => Said::Exported(e.to.clone()),
        Err(why) => Said::NotExported(why),
      };
      let _ = say.send(said);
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
