//! Windows' own text recognition (`Windows.Media.Ocr`).

use image::{Rgba, RgbaImage};
use std::collections::HashMap;

use image::imageops::{self, FilterType};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrLine};
use windows::Storage::Streams::DataWriter;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::core::{Error, HSTRING};

use crate::{Line, Trouble};

/// More of the user's languages aren't tried: each takes its time.
const LANGUAGES: usize = 4;
/// Letters on a screen are smaller than those it was made for: they are read
/// better at this size. A large picture has large ones.
const LARGER: u32 = 2;
const LARGE: u32 = 12_000_000;
/// And a long line isn't seen at all where it nearly fills the picture.
const MARGIN: u32 = 40;

impl From<Error> for Trouble {
  fn from(e: Error) -> Self {
    Self::Failed(e.message())
  }
}

/// For each language that can be read, the user's first one first.
pub fn read(picture: &RgbaImage) -> Result<Vec<Vec<Line>>, Trouble> {
  let engines = engines()?;
  if engines.is_empty() {
    return Err(Trouble::NoLanguage);
  }
  let (w, h) = picture.dimensions();
  if w == 0 || h == 0 {
    return Ok(Vec::new());
  }
  let picture = &with_margin(picture);
  let (w, h) = picture.dimensions();
  let most = OcrEngine::MaxImageDimension()? as f32;
  let by = if w * h * LARGER * LARGER <= LARGE {
    LARGER as f32
  } else {
    1.0
  };
  let by = by.min(most / w.max(h) as f32);
  let side = |v: u32| ((v as f32 * by) as u32).max(1);
  let bitmap = if (by - 1.0).abs() < f32::EPSILON {
    bitmap(picture)?
  } else {
    let (w, h) = (side(w), side(h));
    bitmap(&imageops::resize(picture, w, h, FilterType::CatmullRom))?
  };
  let all = engines.iter().map(|(engine, spaced)| {
    let found = engine.RecognizeAsync(&bitmap)?.get()?;
    let lines = found.Lines()?.into_iter();
    lines.map(|l| line(&l, *spaced, by)).collect()
  });
  all.collect::<Result<_, Error>>().map_err(Into::into)
}

/// In the color there is most of at its edges.
fn with_margin(picture: &RgbaImage) -> RgbaImage {
  let (w, h) = picture.dimensions();
  let mut colors: HashMap<Rgba<u8>, u32> = HashMap::new();
  let sides = (0..h).flat_map(|y| [(0, y), (w - 1, y)]);
  for (x, y) in (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain(sides) {
    *colors.entry(*picture.get_pixel(x, y)).or_default() += 1;
  }
  let most = colors.into_iter().max_by_key(|(_, times)| *times);
  let color = most.map_or(Rgba([255; 4]), |(color, _)| color);
  let mut out = RgbaImage::from_pixel(w + 2 * MARGIN, h + 2 * MARGIN, color);
  imageops::replace(&mut out, picture, MARGIN.into(), MARGIN.into());
  out
}

/// With whether its language has spaces between words.
fn engines() -> Result<Vec<(OcrEngine, bool)>, Error> {
  let mine = GlobalizationPreferences::Languages()?.into_iter();
  let mine = mine.filter_map(|tag| Language::CreateLanguage(&tag).ok());
  let mut all: Vec<Language> = mine
    .filter(|l| OcrEngine::IsLanguageSupported(l).unwrap_or(false))
    .collect();
  if all.is_empty() {
    all.extend(OcrEngine::AvailableRecognizerLanguages()?);
  }
  let engine = |l: Language| {
    let tag = l.LanguageTag().unwrap_or_default().to_string();
    let spaced = !["zh", "ja"].iter().any(|t| tag.starts_with(t));
    Some((OcrEngine::TryCreateFromLanguage(&l).ok()?, spaced))
  };
  Ok(all.into_iter().filter_map(engine).take(LANGUAGES).collect())
}

fn bitmap(picture: &RgbaImage) -> Result<SoftwareBitmap, Error> {
  let mut bytes = picture.as_raw().clone();
  for pixel in bytes.as_chunks_mut::<4>().0 {
    pixel.swap(0, 2);
  }
  let writer = DataWriter::new()?;
  writer.WriteBytes(&bytes)?;
  let (w, h) = (picture.width() as i32, picture.height() as i32);
  let buffer = writer.DetachBuffer()?;
  SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)
}

/// A line has no place of its own, only its words have.
fn line(line: &OcrLine, spaced: bool, by: f32) -> Result<Line, Error> {
  let text = |t: &HSTRING| t.to_string();
  let (mut words, mut around) = (Vec::new(), [f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
  for word in line.Words()? {
    let at = word.BoundingRect()?;
    around = [
      around[0].min(at.X),
      around[1].min(at.Y),
      around[2].max(at.X + at.Width),
      around[3].max(at.Y + at.Height),
    ];
    words.push(text(&word.Text()?));
  }
  let [left, top, right, bottom] = around.map(|v| v / by - MARGIN as f32);
  Ok(Line {
    at: [left, top, right - left, bottom - top],
    text: words.join(if spaced { " " } else { "" }),
  })
}
