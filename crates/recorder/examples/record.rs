//! Tries the recorder out, away from Winoxide: records for some seconds.
//! `record <file> <seconds> <width>x<height> [fps] [asks]`, where the asks are
//! like `2:pause; 3:go; 4:mic`. With `RECORDER_CARD=1` it records made-up
//! pictures and tones; `window` for the size records a window of its own.

#[cfg(not(target_os = "windows"))]
fn main() {}

#[cfg(target_os = "windows")]
fn main() {
  use std::io::Write as _;
  use std::sync::mpsc;
  use std::time::Duration;

  use recorder::wire::{Area, Ask, Wish};

  let args: Vec<String> = std::env::args().skip(1).collect();
  let arg = |n: usize| args.get(n).map_or("", String::as_str);
  let seconds: f32 = arg(1).parse().unwrap_or(3.0);
  let (w, h) = arg(2)
    .split_once('x')
    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
    .unwrap_or((1280, 720));
  let screen = Area { x: 0, y: 0, w, h };
  let wish = Wish {
    screen,
    part: screen,
    fps: arg(3).parse().unwrap_or(30),
    pointer: false,
    sound: true,
    microphone: false,
    to: arg(0).into(),
    made_up: std::env::var_os("RECORDER_CARD").is_some(),
  };
  let (ask, asked) = mpsc::channel();
  let asks: Vec<(f32, Ask)> = arg(4)
    .split(';')
    .filter_map(|a| {
      let (at, what) = a.trim().split_once(':')?;
      let what = match what {
        "pause" => Ask::Pause(true),
        "go" => Ask::Pause(false),
        "mic" => Ask::Microphone(true),
        "quiet" => Ask::Sound(false),
        _ => return None,
      };
      Some((at.parse().ok()?, what))
    })
    .chain([(seconds, Ask::Stop)])
    .collect();
  std::thread::spawn(move || {
    let mut gone = 0.0;
    for (at, what) in asks {
      std::thread::sleep(Duration::from_secs_f32((at - gone).max(0.0)));
      gone = at;
      let _ = ask.send(what);
    }
  });
  let done = recorder::sys::record(&wish, &asked, &mut |said| {
    println!("{said:?}");
    let _ = std::io::stdout().flush();
  });
  println!("{done:?}");
}
