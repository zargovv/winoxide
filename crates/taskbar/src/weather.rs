//! The weather: where it is asked, what the answer means, and when it is
//! asked again. Nothing is asked before the user has chosen a place, and only
//! that place is sent. The answers are Open-Meteo's (<https://open-meteo.com>),
//! which needs no account.

use std::time::{Duration, Instant};

use gpui::{AppContext as _, Context, Task};
use serde::Deserialize;

use crate::state::State;
use crate::sys;

/// Asked again so long after an answer.
const FRESH: Duration = Duration::from_secs(30 * 60);
/// And after none: the more often, the later.
const AGAIN: [Duration; 4] = [
  Duration::from_secs(60),
  Duration::from_secs(3 * 60),
  Duration::from_secs(10 * 60),
  FRESH,
];
/// What is older than this isn't the weather anymore.
const OLD: Duration = Duration::from_secs(3 * 3600);
/// How many places are offered.
pub const HITS: usize = 6;
/// The hours that are shown, and how far apart they are.
pub const HOURS: usize = 7;
const APART: usize = 2;
pub const DAYS: usize = 7;

/// A place the user chose, or could.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
  pub name: String,
  /// What tells it from others of that name.
  pub region: String,
  pub at: (f64, f64),
}

impl Place {
  /// As it is kept: one line.
  #[must_use]
  pub fn text(&self) -> String {
    let Self { name, region, at } = self;
    format!("{:.2}\t{:.2}\t{name}\t{region}", at.0, at.1)
  }

  #[must_use]
  pub fn of(text: &str) -> Option<Self> {
    let mut parts = text.splitn(4, '\t');
    let mut part = || parts.next();
    let at = (part()?.parse().ok()?, part()?.parse().ok()?);
    let name = part()?.to_string();
    Some(Self {
      name,
      region: part().unwrap_or_default().into(),
      at,
    })
    .filter(|p| p.at.0.abs() <= 90.0 && p.at.1.abs() <= 180.0)
  }

  /// To about a kilometer: enough for the weather.
  fn address(&self) -> String {
    let (north, east) = self.at;
    format!(
      "https://api.open-meteo.com/v1/forecast?latitude={north:.2}&longitude={east:.2}\
       &current=temperature_2m,apparent_temperature,is_day,weather_code,wind_speed_10m\
       &hourly=temperature_2m,weather_code,is_day\
       &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
       &timezone=auto&timeformat=unixtime&forecast_days={DAYS}&forecast_hours={}",
      HOURS * APART + 1
    )
  }
}

/// Where places of a name are asked for. None: that is too short to ask.
fn lookup(typed: &str) -> Option<String> {
  let typed = typed.trim();
  if typed.chars().count() < 2 {
    return None;
  }
  let name: String = typed
    .bytes()
    .map(|b| match b {
      b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(b).to_string(),
      _ => format!("%{b:02X}"),
    })
    .collect();
  Some(format!(
    "https://geocoding-api.open-meteo.com/v1/search?name={name}&count={HITS}&language=en&format=json"
  ))
}

/// What the sky does, as far as it has a picture of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sky {
  #[default]
  Clear,
  Partly,
  Cloudy,
  Fog,
  Rain,
  Snow,
  Storm,
}

/// A code of the World Meteorological Organization, in a picture and words.
#[must_use]
pub fn sky(code: u32) -> (Sky, &'static str) {
  match code {
    0 => (Sky::Clear, "Clear"),
    1 => (Sky::Clear, "Mostly clear"),
    2 => (Sky::Partly, "Partly cloudy"),
    45 | 48 => (Sky::Fog, "Fog"),
    51 | 53 | 55 => (Sky::Rain, "Drizzle"),
    56 | 57 => (Sky::Rain, "Freezing drizzle"),
    61 => (Sky::Rain, "Light rain"),
    63 => (Sky::Rain, "Rain"),
    65 => (Sky::Rain, "Heavy rain"),
    66 | 67 => (Sky::Rain, "Freezing rain"),
    71 => (Sky::Snow, "Light snow"),
    73 | 77 => (Sky::Snow, "Snow"),
    75 => (Sky::Snow, "Heavy snow"),
    80..=82 => (Sky::Rain, "Showers"),
    85 | 86 => (Sky::Snow, "Snow showers"),
    95 => (Sky::Storm, "Thunderstorm"),
    96 | 99 => (Sky::Storm, "Thunderstorm with hail"),
    _ => (Sky::Cloudy, "Cloudy"),
  }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hour {
  /// Where that place is.
  pub of_day: u32,
  pub warm: f32,
  pub code: u32,
  pub day: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Day {
  /// From Monday.
  pub weekday: usize,
  pub code: u32,
  pub least: f32,
  pub most: f32,
  /// How likely it rains or snows, in percent.
  pub wet: u32,
}

/// The weather of a place. In degrees Celsius and kilometers an hour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
  pub warm: f32,
  pub feels: f32,
  pub wind: f32,
  pub code: u32,
  pub day: bool,
  pub hours: Vec<Hour>,
  pub days: Vec<Day>,
}

#[derive(Deserialize)]
struct Answer {
  utc_offset_seconds: i64,
  current: Current,
  hourly: Hourly,
  daily: Daily,
}

#[derive(Deserialize)]
struct Current {
  temperature_2m: f32,
  apparent_temperature: f32,
  is_day: u8,
  weather_code: u32,
  wind_speed_10m: f32,
}

/// What isn't known for a time is null.
#[derive(Deserialize)]
struct Hourly {
  time: Vec<i64>,
  temperature_2m: Vec<Option<f32>>,
  weather_code: Vec<Option<u32>>,
  is_day: Vec<Option<u8>>,
}

#[derive(Deserialize)]
struct Daily {
  time: Vec<i64>,
  weather_code: Vec<Option<u32>>,
  temperature_2m_max: Vec<Option<f32>>,
  temperature_2m_min: Vec<Option<f32>>,
  precipitation_probability_max: Vec<Option<u32>>,
}

impl Report {
  /// Reads an answer.
  ///
  /// # Errors
  /// If it isn't one.
  pub fn of(text: &str) -> Result<Self, String> {
    let Answer {
      utc_offset_seconds: off,
      current: now,
      hourly,
      daily,
    } = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let hours = hourly.time.iter().enumerate().skip(1).step_by(APART);
    let hours = hours.filter_map(|(i, time)| {
      Some(Hour {
        of_day: ((time + off).rem_euclid(86_400) / 3600) as u32,
        warm: (*hourly.temperature_2m.get(i)?)?,
        code: (*hourly.weather_code.get(i)?)?,
        day: (*hourly.is_day.get(i)?)? == 1,
      })
    });
    let days = daily.time.iter().enumerate().filter_map(|(i, time)| {
      let wet = daily.precipitation_probability_max.get(i);
      Some(Day {
        // The first day of 1970 was a Thursday.
        weekday: ((time + off).div_euclid(86_400) + 3).rem_euclid(7) as usize,
        code: (*daily.weather_code.get(i)?)?,
        least: (*daily.temperature_2m_min.get(i)?)?,
        most: (*daily.temperature_2m_max.get(i)?)?,
        wet: wet.copied().flatten().unwrap_or(0),
      })
    });
    Ok(Self {
      warm: now.temperature_2m,
      feels: now.apparent_temperature,
      wind: now.wind_speed_10m,
      code: now.weather_code,
      day: now.is_day == 1,
      hours: hours.take(HOURS).collect(),
      days: days.take(DAYS).collect(),
    })
  }

  /// The coldest and the warmest there will be.
  #[must_use]
  pub fn span(&self) -> (f32, f32) {
    let least = self.days.iter().map(|d| d.least);
    let most = self.days.iter().map(|d| d.most);
    (
      least.fold(f32::INFINITY, f32::min),
      most.fold(f32::NEG_INFINITY, f32::max),
    )
  }
}

/// The places in an answer.
fn places(text: &str) -> Result<Vec<Place>, String> {
  #[derive(Deserialize)]
  struct Found {
    #[serde(default)]
    results: Vec<One>,
  }
  #[derive(Deserialize)]
  struct One {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    admin1: Option<String>,
    #[serde(default)]
    country: Option<String>,
  }
  let found: Found = serde_json::from_str(text).map_err(|e| e.to_string())?;
  let all = found.results.into_iter().map(|one| {
    let mut region: Vec<String> = [one.admin1, one.country].into_iter().flatten().collect();
    region.retain(|r| *r != one.name);
    // They are kept in a line, with tabs between.
    let plain = |text: String| text.replace(['\t', '\n', '\r'], " ");
    Place {
      name: plain(one.name),
      region: plain(region.join(", ")),
      at: (one.latitude, one.longitude),
    }
  });
  Ok(all.take(HITS).collect())
}

/// What temperatures are given in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Degrees {
  /// As the user's region has them.
  #[default]
  Windows,
  Celsius,
  Fahrenheit,
}

impl Degrees {
  pub const ALL: [Self; 3] = [Self::Windows, Self::Celsius, Self::Fahrenheit];

  #[must_use]
  pub fn at(at: usize) -> Self {
    Self::ALL.get(at).copied().unwrap_or_default()
  }

  #[must_use]
  pub fn id(self) -> &'static str {
    match self {
      Self::Windows => "windows",
      Self::Celsius => "celsius",
      Self::Fahrenheit => "fahrenheit",
    }
  }

  #[must_use]
  pub fn label(self) -> &'static str {
    match self {
      Self::Windows => "As usual in your region",
      Self::Celsius => "Celsius",
      Self::Fahrenheit => "Fahrenheit",
    }
  }
}

/// "−7°"
#[must_use]
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
  let is = if fahrenheit {
    celsius * 1.8 + 32.0
  } else {
    celsius
  };
  let is = is.round() as i32;
  let sign = if is < 0 { "−" } else { "" };
  format!("{sign}{}°", is.abs())
}

/// Miles go with Fahrenheit.
#[must_use]
pub fn wind(kilometers: f32, fahrenheit: bool) -> String {
  if fahrenheit {
    format!("{:.0} mph", kilometers / 1.609)
  } else {
    format!("{kilometers:.0} km/h")
  }
}

/// How warm that is among all there is in life, from 0 to 1.
#[must_use]
pub fn warmth(celsius: f32) -> f32 {
  ((celsius + 5.0) / 35.0).clamp(0.0, 1.0)
}

/// The weather as the bars show it.
pub struct Weather {
  /// It is to be there.
  pub on: bool,
  pub place: Option<Place>,
  pub degrees: Degrees,
  /// The region has Fahrenheit.
  region: bool,
  report: Option<(Report, Instant)>,
  /// How often there was no answer since the last one.
  failed: usize,
  /// When it is asked again.
  next: Instant,
  asking: Option<Task<()>>,
}

impl Weather {
  #[must_use]
  pub fn new(on: bool, place: Option<Place>, degrees: Degrees) -> Self {
    Self {
      on,
      place,
      degrees,
      region: sys::fahrenheit(),
      report: None,
      failed: 0,
      next: Instant::now(),
      asking: None,
    }
  }

  #[must_use]
  pub fn fahrenheit(&self) -> bool {
    match self.degrees {
      Degrees::Windows => self.region,
      Degrees::Celsius => false,
      Degrees::Fahrenheit => true,
    }
  }

  /// What is known, unless that is too old.
  #[must_use]
  pub fn report(&self) -> Option<&Report> {
    let (report, at) = self.report.as_ref()?;
    (at.elapsed() < OLD).then_some(report)
  }

  /// The last time there was no answer.
  #[must_use]
  pub fn fails(&self) -> bool {
    self.failed > 0
  }

  fn heard(&mut self, answer: Result<Report, String>) {
    self.asking = None;
    match answer {
      Ok(report) => {
        self.report = Some((report, Instant::now()));
        self.failed = 0;
        self.next = Instant::now() + FRESH;
      }
      Err(e) => {
        eprintln!("taskbar: no weather: {e}");
        self.next = Instant::now() + AGAIN[self.failed.min(AGAIN.len() - 1)];
        self.failed += 1;
      }
    }
  }
}

impl State {
  /// Asks for the weather if it is time. Called with every minute, and
  /// whenever something about it changes: there is no clock of its own.
  pub(crate) fn tend_weather(&mut self, cx: &mut Context<Self>) {
    let w = &mut self.weather;
    let due = w.on && w.asking.is_none() && Instant::now() >= w.next;
    let Some(place) = w.place.as_ref().filter(|_| due) else {
      return;
    };
    let answer = sys::fetch(place.address());
    w.asking = Some(cx.spawn(async move |this, cx| {
      let answer = match answer.recv().await {
        Ok(Ok(text)) => Report::of(&text),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("nothing was asked".into()),
      };
      this
        .update(cx, |s, cx| {
          s.weather.heard(answer);
          cx.notify();
        })
        .ok();
    }));
  }

  /// There is a network again: what failed without one needn't wait.
  pub(crate) fn weather_again(&mut self, cx: &mut Context<Self>) {
    if self.weather.fails() {
      self.weather.next = Instant::now();
      self.tend_weather(cx);
    }
  }

  pub fn show_weather(&mut self, on: bool, cx: &mut Context<Self>) {
    self.weather.on = on;
    self.tend_weather(cx);
    cx.notify();
  }

  pub fn measure(&mut self, degrees: Degrees, cx: &mut Context<Self>) {
    self.weather.degrees = degrees;
    cx.notify();
  }

  /// From now on, the weather is that of this place.
  pub(crate) fn settle(&mut self, place: Place, cx: &mut Context<Self>) {
    let (text, home) = (place.text(), self.home.clone());
    cx.background_spawn(async move {
      if let Err(e) = crate::SETTINGS.put(crate::PLACE, &text) {
        home.say("Not remembered for next time", &e.to_string());
      }
    })
    .detach();
    let w = &mut self.weather;
    w.place = Some(place);
    (w.report, w.failed, w.asking, w.next) = (None, 0, None, Instant::now());
    self.tend_weather(cx);
    cx.notify();
  }

  /// As if this were the weather, with codes and degrees of its own.
  pub(crate) fn demo_weather(&mut self, which: &str, cx: &mut Context<Self>) {
    self.weather.on = which != "off";
    let mut said = which.split(' ').map(|n| n.parse::<f32>().unwrap_or(0.0));
    let code = said.next().unwrap_or(0.0) as u32;
    let (warm, day) = (said.next().unwrap_or(7.4), said.next() != Some(0.0));
    let codes = [code, 2, 3, 61, 71, 95, 45];
    let hour = |i: usize| Hour {
      of_day: ((9 + i * 2) % 24) as u32,
      warm: warm + (i as f32 * 0.9).sin() * 4.0,
      code: codes[i % codes.len()],
      day: i < 5,
    };
    let day_of = |i: usize| Day {
      weekday: (i + 1) % 7,
      code: codes[i % codes.len()],
      least: warm - 4.0 - (i as f32).sin() * 4.0,
      most: warm + 3.0 + (i as f32 * 1.3).cos() * 5.0,
      wet: (i as u32 * 17) % 90,
    };
    let report = Report {
      warm,
      feels: warm - 3.0,
      wind: 14.0,
      code,
      day,
      hours: (0..HOURS).map(hour).collect(),
      days: (0..DAYS).map(day_of).collect(),
    };
    self.weather.place = (which != "nowhere").then(|| Place {
      name: "Reykjavik".into(),
      region: "Capital Region, Iceland".into(),
      at: (64.14, -21.9),
    });
    self.weather.heard(if which == "none" {
      Err("made up".into())
    } else {
      Ok(report)
    });
    cx.notify();
  }
}

/// Asks for places of a name. None: that is too short to ask.
pub fn look_up(typed: &str) -> Option<impl Future<Output = Result<Vec<Place>, String>> + use<>> {
  let answer = lookup(typed)?;
  Some(async move {
    let answer = sys::fetch(answer).recv().await;
    places(&answer.map_err(|e| e.to_string())??)
  })
}

#[cfg(test)]
mod tests {
  use super::*;

  /// As it came, with fewer hours and days.
  const ANSWER: &str = r#"{"latitude":64.12922,"longitude":-21.883698,"utc_offset_seconds":3600,
    "timezone":"Atlantic/Reykjavik","elevation":29.0,
    "current":{"time":1798565400,"interval":900,"temperature_2m":-3.2,"apparent_temperature":-7.3,
      "is_day":0,"weather_code":2,"wind_speed_10m":7.6},
    "hourly":{"time":[1798563600,1798567200,1798570800,1798574400,1798578000,1798581600],
      "temperature_2m":[-3.1,-3.2,-3.7,-3.9,-4.0,null],"weather_code":[2,2,1,3,3,2],
      "is_day":[0,0,0,1,1,1]},
    "daily":{"time":[1798498800,1798585200,1798671600],"weather_code":[3,45,null],
      "temperature_2m_max":[2.2,1.3,1.4],"temperature_2m_min":[-4.1,0.4,-9.6],
      "precipitation_probability_max":[37,null,31]}}"#;

  #[test]
  fn an_answer_is_read() {
    let r = Report::of(ANSWER).expect("it is one");
    assert_eq!((r.code, r.day), (2, false));
    // 18:00 there began at 1798563600: the hours are those after it.
    let hours: Vec<_> = r.hours.iter().map(|h| (h.of_day, h.day)).collect();
    assert_eq!(hours, [(19, false), (21, true)], "one isn't known");
    let days: Vec<_> = r.days.iter().map(|d| (d.weekday, d.wet)).collect();
    assert_eq!(days, [(1, 37), (2, 0)], "from Tuesday on");
    assert_eq!(r.span(), (-4.1, 2.2));
    assert!(Report::of(r#"{"error":true,"reason":"Too many"}"#).is_err());
  }

  #[test]
  fn places_are_found_and_kept() {
    let found = places(
      r#"{"results":[{"id":1,"name":"Paris","latitude":48.85341,"longitude":2.3488,
        "admin1":"Île-de-France","country":"France"},
        {"id":2,"name":"Luxembourg","latitude":49.61,"longitude":6.13,"country":"Luxembourg"}]}"#,
    )
    .expect("an answer");
    assert_eq!(found[0].region, "Île-de-France, France");
    assert_eq!(found[1].region, "", "it says no more than the name");
    let kept = Place::of(&found[0].text()).expect("it was written so");
    assert_eq!((kept.name.as_str(), kept.at), ("Paris", (48.85, 2.35)));
    assert_eq!(places(r#"{"generationtime_ms":0.2}"#), Ok(Vec::new()));
    assert_eq!(Place::of("148.85\t2.35\tNowhere\t"), None);
    assert_eq!(Place::of(""), None);
  }

  #[test]
  fn only_what_is_needed_is_sent() {
    let at = Place {
      name: "Home & garden".into(),
      region: String::new(),
      at: (48.853_412, -2.348_8),
    };
    let address = at.address();
    assert!(address.contains("latitude=48.85&longitude=-2.35&"));
    assert!(!address.contains("Home"));
    assert_eq!(lookup(" a "), None);
    let asked = lookup("São&x=1").expect("long enough");
    assert!(asked.contains("name=S%C3%A3o%26x%3D1&count="), "{asked}");
  }

  #[test]
  fn degrees_are_round() {
    assert_eq!(degrees(-0.4, false), "0°");
    assert_eq!(degrees(-7.5, false), "−8°");
    assert_eq!(degrees(-20.0, true), "−4°");
    assert_eq!(degrees(21.0, true), "70°");
    assert_eq!(wind(16.1, true), "10 mph");
  }

  #[test]
  fn without_an_answer_it_waits_longer_each_time() {
    let mut w = Weather::new(true, None, Degrees::Celsius);
    let mut before = Duration::ZERO;
    for _ in 0..AGAIN.len() {
      w.heard(Err("no".into()));
      let wait = w.next - Instant::now();
      assert!(wait > before);
      before = wait;
    }
    w.heard(Err("no".into()));
    assert!(w.fails() && w.report().is_none());
    w.heard(Ok(Report::default()));
    assert!(!w.fails() && w.report().is_some());
  }
}
