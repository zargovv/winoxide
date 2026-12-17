//! What plays, from Windows' own media sessions: the same that its volume
//! panel and the keyboard's media keys go by. Documented, and a program takes
//! part in it only if it wants to.
//!
//! All of it on a thread of its own, and nothing is waited for without end.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use async_channel::Sender as Events;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
  GlobalSystemMediaTransportControlsSession as Session,
  GlobalSystemMediaTransportControlsSessionManager as Manager,
  GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::Graphics::Imaging::{
  CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
  WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
  WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{
  CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{Error, Result};
use windows_core::RuntimeType;
use windows_future::{AsyncOperationCompletedHandler, IAsyncOperation};

use crate::media::{Ask, Can, Cover, Media};
use crate::sys::Event;

/// How long anything is waited for.
const PATIENCE: Duration = Duration::from_millis(1500);
/// A new track says so several times in a row.
const SETTLES: Duration = Duration::from_millis(60);
/// Twice as large as it is shown, for dense screens.
const SIDE: u32 = 72;
/// No cover is larger, in bytes.
const MOST: u64 = 16 << 20;

enum Order {
  Ask(String, Ask),
  /// Programs came or went.
  Sessions,
  /// This one plays something else.
  Track(String),
  /// Something was paused, or goes on.
  State,
  Stop,
}

/// Tells what plays, for as long as this is there.
pub struct Player {
  orders: Sender<Order>,
  thread: Option<JoinHandle<()>>,
}

impl Player {
  /// # Errors
  /// If there can be no thread for it.
  pub fn start(events: Events<Event>) -> std::io::Result<Self> {
    let (orders, todo) = channel();
    let tell = orders.clone();
    let thread = std::thread::Builder::new()
      .name("taskbar-media".into())
      .spawn(move || {
        // SAFETY: COM for this thread, for as long as it lives.
        unsafe {
          let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if let Err(e) = serve(&todo, &tell, &events) {
          eprintln!("taskbar: not told what plays: {e}");
        }
        // What was told last is no longer known.
        let _ = events.send_blocking(Event::Media(Vec::new()));
        // SAFETY: as above.
        unsafe { CoUninitialize() };
      })?;
    Ok(Self {
      orders,
      thread: Some(thread),
    })
  }

  pub fn ask(&self, source: &str, what: Ask) {
    let _ = self.orders.send(Order::Ask(source.into(), what));
  }
}

impl Drop for Player {
  fn drop(&mut self) {
    let _ = self.orders.send(Order::Stop);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
  }
}

pub(super) fn wait<T: RuntimeType + 'static>(work: &IAsyncOperation<T>) -> Result<T> {
  let (done, told) = channel();
  work.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
    let _ = done.send(());
    Ok(())
  }))?;
  if told.recv_timeout(PATIENCE).is_err() {
    let _ = work.Cancel();
    return Err(Error::new(E_ABORT, "no answer in time"));
  }
  work.GetResults()
}

/// One program's session, and that it is listened to.
struct Heard {
  session: Session,
  source: String,
  tokens: [Option<i64>; 2],
  /// What was read last, and whether that has to be done again.
  media: Media,
  stale: bool,
}

impl Heard {
  fn of(session: Session, tell: &Sender<Order>) -> Result<Self> {
    let source = session.SourceAppUserModelId()?.to_string();
    let (tracks, states, name) = (tell.clone(), tell.clone(), source.clone());
    let track = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
      let _ = tracks.send(Order::Track(name.clone()));
      Ok(())
    }));
    let state = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
      let _ = states.send(Order::State);
      Ok(())
    }));
    Ok(Self {
      session,
      source,
      tokens: [track.ok(), state.ok()],
      media: Media::default(),
      stale: true,
    })
  }

  /// Reads what is new. The cover is only decoded if it is another one.
  fn read(&mut self, covers: &mut HashMap<String, (u64, Arc<Cover>)>) -> Result<()> {
    let info = self.session.GetPlaybackInfo()?;
    self.media.playing = info.PlaybackStatus()? == Status::Playing;
    let can = info.Controls()?;
    self.media.can = Can {
      previous: can.IsPreviousEnabled().unwrap_or_default(),
      toggle: can.IsPlayPauseToggleEnabled().unwrap_or_default()
        || can.IsPlayEnabled().unwrap_or_default()
        || can.IsPauseEnabled().unwrap_or_default(),
      next: can.IsNextEnabled().unwrap_or_default(),
    };
    if !self.stale {
      return Ok(());
    }
    self.stale = false;
    let about = wait(&self.session.TryGetMediaPropertiesAsync()?)?;
    self.media.source.clone_from(&self.source);
    self.media.title = about.Title()?.to_string();
    self.media.artist = about.Artist()?.to_string();
    // Many have none.
    let bytes = about.Thumbnail().and_then(|there| all_of(&there)).ok();
    self.media.cover = bytes.and_then(|bytes| {
      let mut hasher = DefaultHasher::new();
      bytes.hash(&mut hasher);
      let id = hasher.finish();
      if let Some((was, cover)) = covers.get(&self.source)
        && *was == id
      {
        return Some(cover.clone());
      }
      let cover = Arc::new(decoded(&bytes).ok()?);
      covers.insert(self.source.clone(), (id, cover.clone()));
      Some(cover)
    });
    Ok(())
  }
}

impl Drop for Heard {
  fn drop(&mut self) {
    let [track, state] = self.tokens;
    if let Some(token) = track {
      let _ = self.session.RemoveMediaPropertiesChanged(token);
    }
    if let Some(token) = state {
      let _ = self.session.RemovePlaybackInfoChanged(token);
    }
  }
}

fn serve(todo: &Receiver<Order>, tell: &Sender<Order>, events: &Events<Event>) -> Result<()> {
  let manager = wait(&Manager::RequestAsync()?)?;
  let changed = tell.clone();
  let token = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
    let _ = changed.send(Order::Sessions);
    Ok(())
  }))?;
  let mut covers = HashMap::new();
  let mut all: Vec<Heard> = Vec::new();
  let mut told: Vec<Media> = Vec::new();
  let mut next = Some(Order::Sessions);
  'on: while let Some(first) = next.take().or_else(|| todo.recv().ok()) {
    let mut fresh = false;
    let mut order = Some(first);
    // Until nothing more comes for a moment.
    while let Some(now) = order {
      match now {
        Order::Stop => break 'on,
        Order::Ask(source, what) => {
          if let Some(it) = all.iter().find(|h| h.source == source) {
            // It says itself what came of it.
            let _ = match what {
              Ask::Previous => it.session.TrySkipPreviousAsync(),
              Ask::Toggle => it.session.TryTogglePlayPauseAsync(),
              Ask::Next => it.session.TrySkipNextAsync(),
            };
          }
        }
        Order::Sessions => fresh = true,
        Order::Track(source) => {
          for it in all.iter_mut().filter(|h| h.source == source) {
            it.stale = true;
          }
        }
        Order::State => {}
      }
      order = todo.recv_timeout(SETTLES).ok();
    }
    if fresh {
      all.clear();
      for session in manager.GetSessions()? {
        all.extend(Heard::of(session, tell));
      }
      covers.retain(|source, _| all.iter().any(|h| h.source == *source));
    }
    // One that is just ending can't be asked any more.
    let there = all
      .iter_mut()
      .filter_map(|h| h.read(&mut covers).ok().map(|()| h.media.clone()));
    let now: Vec<Media> = there.filter(|m| !m.title.is_empty()).collect();
    if now != told {
      told.clone_from(&now);
      if events.send_blocking(Event::Media(now)).is_err() {
        break;
      }
    }
  }
  let _ = manager.RemoveSessionsChanged(token);
  Ok(())
}

/// All the bytes of a picture.
fn all_of(there: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
  let stream = wait(&there.OpenReadAsync()?)?;
  let size = stream.Size()?.min(MOST) as u32;
  let reader = DataReader::CreateDataReader(&stream)?;
  let got = wait(&reader.LoadAsync(size)?)?;
  let mut bytes = vec![0; got as usize];
  reader.ReadBytes(&mut bytes)?;
  let _ = reader.Close();
  Ok(bytes)
}

/// The middle of it, small.
fn decoded(bytes: &[u8]) -> Result<Cover> {
  // SAFETY: plain COM calls on a thread with COM. The bytes are there for as
  // long as they are read, and the buffer is as large as the part asked for.
  unsafe {
    let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_ALL)?;
    let stream = wic.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let options = WICDecodeMetadataCacheOnDemand;
    let picture = wic
      .CreateDecoderFromStream(&stream, std::ptr::null(), options)?
      .GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    picture.GetSize(&raw mut w, &raw mut h)?;
    let by = SIDE as f32 / w.min(h).max(1) as f32;
    let small = |v: u32| ((v as f32 * by).round() as u32).max(SIDE);
    let (w, h) = (small(w), small(h));
    let scaled = wic.CreateBitmapScaler()?;
    scaled.Initialize(&picture, w, h, WICBitmapInterpolationModeFant)?;
    let plain = wic.CreateFormatConverter()?;
    plain.Initialize(
      &scaled,
      &GUID_WICPixelFormat32bppBGRA,
      WICBitmapDitherTypeNone,
      None,
      0.0,
      WICBitmapPaletteTypeCustom,
    )?;
    let part = WICRect {
      X: ((w - SIDE) / 2) as i32,
      Y: ((h - SIDE) / 2) as i32,
      Width: SIDE as i32,
      Height: SIDE as i32,
    };
    let mut bgra = vec![0u8; (SIDE * SIDE * 4) as usize];
    plain.CopyPixels(&raw const part, SIDE * 4, &mut bgra)?;
    Ok(Cover { side: SIDE, bgra })
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// By hand, on a real desktop. Says how many there are, not what they play.
  #[test]
  #[ignore = "needs a desktop where something plays"]
  fn it_tells_what_there_is_and_ends_at_once() {
    let (events, told) = async_channel::unbounded();
    let start = std::time::Instant::now();
    let player = Player::start(events).expect("a thread");
    std::thread::sleep(Duration::from_secs(2));
    while let Ok(event) = told.try_recv() {
      if let Event::Media(all) = event {
        let covers = all.iter().filter(|m| m.cover.is_some()).count();
        let toggles = all.iter().filter(|m| m.can.toggle).count();
        println!("{} sessions, {covers} covers, {toggles} toggles", all.len());
      }
    }
    let end = std::time::Instant::now();
    drop(player);
    println!("ended in {:?} of {:?}", end.elapsed(), start.elapsed());
    assert!(end.elapsed() < PATIENCE);
  }
}
