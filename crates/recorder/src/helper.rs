//! The process that records.

use std::io;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::wire::{self, Ask, Said};

/// The argument that makes our program the one that records.
pub const FLAG: &str = "--record-screen";

/// Records once, as it is told, until it is told to stop or nobody is there
/// to tell it.
pub fn serve() {
  let (ask, asked) = mpsc::channel();
  let _ = std::thread::Builder::new()
    .name("recorder-in".into())
    .spawn(move || listen(&ask));
  let mut out = io::stdout().lock();
  // The one that asked may be gone: the file is put together all the same.
  let mut say = |said: Said| {
    let _ = wire::send(&said, &mut out);
  };
  work(&asked, &mut say);
}

/// Without anybody there, the channel closes, which stops it.
fn listen(ask: &Sender<Ask>) {
  let mut input = io::stdin().lock();
  while let Ok(asked) = wire::receive(&mut input) {
    if ask.send(asked).is_err() {
      return;
    }
  }
}

fn work(asked: &Receiver<Ask>, say: &mut dyn FnMut(Said)) {
  let Ok(Ask::Start(wish)) = asked.recv() else {
    return;
  };
  match record(&wish, asked, say) {
    Ok((long, bytes)) => say(Said::Done { long, bytes }),
    Err(why) => say(Said::Failed(why)),
  }
}

#[cfg(target_os = "windows")]
use crate::sys::record;

#[cfg(not(target_os = "windows"))]
fn record(
  _: &crate::wire::Wish,
  _: &Receiver<Ask>,
  _: &mut dyn FnMut(Said),
) -> Result<(i64, u64), String> {
  Err("Only Windows can do this".into())
}
