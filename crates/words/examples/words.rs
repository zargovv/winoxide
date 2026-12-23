//! Reads the pictures it is given and prints what is in them.
fn main() {
  for path in std::env::args().skip(1) {
    println!("== {path}");
    let Ok(picture) = image::open(&path) else {
      println!("no picture");
      continue;
    };
    let from = std::time::Instant::now();
    match words::read(&picture.to_rgba8()) {
      Ok(lines) => {
        println!(
          "{} words, {} ms",
          words::count(&lines),
          from.elapsed().as_millis()
        );
        println!("{}", words::joined(&lines));
      }
      Err(e) => println!("{e}"),
    }
  }
}
