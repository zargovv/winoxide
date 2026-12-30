//! Asks a server something, with what Windows has for that: its proxy, its
//! certificates.

use std::sync::Once;
use std::sync::mpsc::channel;
use std::time::Duration;

use async_channel::Receiver;
use windows::Foundation::Uri;
use windows::Web::Http::Filters::{
  HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior,
};
use windows::Web::Http::HttpClient;
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::{Error, HSTRING, Result};
use windows_future::AsyncOperationWithProgressCompletedHandler;

const PATIENCE: Duration = Duration::from_secs(20);

/// What is at an address, as text, or why there is nothing. It has a thread
/// for as long as that takes.
#[must_use]
pub fn fetch(address: String) -> Receiver<std::result::Result<String, String>> {
  let (tell, told) = async_channel::bounded(1);
  let thread = std::thread::Builder::new().name("taskbar-web".into());
  // Without one, the sender is gone, and that is heard.
  let _ = thread.spawn(move || {
    stay();
    let _ = tell.send_blocking(get(&address).map_err(|e| format!("{} {}", e.code(), e.message())));
  });
  told
}

/// Keeps COM there for good. Windows' web client is remembered between two
/// requests; if the last thread with COM ended meanwhile, it would be gone.
fn stay() {
  static ONCE: Once = Once::new();
  ONCE.call_once(|| {
    // SAFETY: counts up, and nobody counts down again.
    if let Err(e) = unsafe { CoIncrementMTAUsage() } {
      eprintln!("taskbar: COM may not stay: {e}");
    }
  });
}

fn get(address: &str) -> Result<String> {
  let how = HttpBaseProtocolFilter::new()?;
  // Not packed: what Open-Meteo packs, Windows fails to unpack ("decoding
  // failed"), and there are only some 2 KB.
  how.SetAutomaticDecompression(false)?;
  // An old answer is no answer, and what was asked isn't left on the disk.
  let kept = how.CacheControl()?;
  kept.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
  kept.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
  let asked =
    HttpClient::Create(&how)?.GetStringAsync(&Uri::CreateUri(&HSTRING::from(address))?)?;
  let (done, over) = channel();
  asked.SetCompleted(&AsyncOperationWithProgressCompletedHandler::new(
    move |_, _| {
      let _ = done.send(());
      Ok(())
    },
  ))?;
  if over.recv_timeout(PATIENCE).is_err() {
    let _ = asked.Cancel();
    return Err(Error::new(E_ABORT, "no answer in time"));
  }
  Ok(asked.GetResults()?.to_string())
}
