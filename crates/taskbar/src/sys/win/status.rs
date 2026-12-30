//! The clock and the battery.

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
  DATE_LONGDATE, DATE_SHORTDATE, DATE_YEARMONTH, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx,
  LOCALE_IFIRSTDAYOFWEEK, LOCALE_IMEASURE, LOCALE_SSHORTESTDAYNAME1, TIME_NOMINUTESORSECONDS,
  TIME_NOSECONDS,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

use crate::sys::{Battery, Date, Now};

/// The time and the battery right now.
#[must_use]
pub fn now() -> Now {
  let (mut time, mut date, mut day) = ([0u16; 80], [0u16; 80], [0u16; 80]);
  let mut power = SYSTEM_POWER_STATUS::default();
  // SAFETY: buffers with their lengths; the user's own format and zone.
  let known = unsafe {
    GetTimeFormatEx(
      PCWSTR::null(),
      TIME_NOSECONDS,
      None,
      PCWSTR::null(),
      Some(&mut time),
    );
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_SHORTDATE,
      None,
      PCWSTR::null(),
      Some(&mut date),
      PCWSTR::null(),
    );
    GetDateFormatEx(
      PCWSTR::null(),
      DATE_LONGDATE,
      None,
      PCWSTR::null(),
      Some(&mut day),
      PCWSTR::null(),
    );
    GetSystemPowerStatus(&raw mut power).is_ok()
  };
  // 128: there is none; 255: not known.
  let has = known && power.BatteryFlag & 128 == 0 && power.BatteryLifePercent <= 100;
  // SAFETY: asks for the time.
  let today = unsafe { GetLocalTime() };
  Now {
    time: super::text(&time),
    date: super::text(&date),
    day: super::text(&day),
    today: Date {
      year: today.wYear.into(),
      month: today.wMonth.into(),
      day: today.wDay.into(),
    },
    battery: has.then(|| Battery {
      percent: power.BatteryLifePercent,
      plugged: power.ACLineStatus == 1,
      minutes: (power.BatteryLifeTime != u32::MAX).then_some(power.BatteryLifeTime / 60),
      saves: power.SystemStatusFlag == 1,
    }),
  }
}

/// A month's name with its year, as the user writes it.
#[must_use]
pub fn month(year: i32, month: u32) -> String {
  let day = SYSTEMTIME {
    wYear: year as u16,
    wMonth: month as u16,
    wDay: 1,
    ..SYSTEMTIME::default()
  };
  let mut name = [0u16; 80];
  // SAFETY: the buffer goes with its length.
  unsafe {
    let (user, none) = (PCWSTR::null(), PCWSTR::null());
    let day = Some(&raw const day);
    GetDateFormatEx(user, DATE_YEARMONTH, day, none, Some(&mut name), none);
  }
  super::text(&name)
}

/// An hour of the day, as the user writes it: "3 PM", or "15:00".
#[must_use]
pub fn hour(hour: u32) -> String {
  let time = SYSTEMTIME {
    wHour: hour as u16,
    ..SYSTEMTIME::default()
  };
  let said = |how| {
    let mut said = [0u16; 80];
    // SAFETY: the buffer goes with its length.
    unsafe {
      let (user, time) = (PCWSTR::null(), Some(&raw const time));
      GetTimeFormatEx(user, how, time, PCWSTR::null(), Some(&mut said));
    }
    super::text(&said)
  };
  let short = said(TIME_NOMINUTESORSECONDS);
  // A number alone doesn't look like a time.
  if short.chars().all(|c| c.is_ascii_digit()) {
    said(TIME_NOSECONDS)
  } else {
    short
  }
}

/// Whether the user's region measures in miles, and so in Fahrenheit.
#[must_use]
pub fn fahrenheit() -> bool {
  let mut said = [0u16; 4];
  // SAFETY: the buffer goes with its length.
  unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IMEASURE, Some(&mut said)) };
  super::text(&said) == "1"
}

/// The days' short names, from Monday, and which one the user's week begins
/// with.
#[must_use]
pub fn week() -> ([String; 7], u32) {
  let asked = |what: u32| {
    let mut said = [0u16; 80];
    // SAFETY: the buffer goes with its length.
    unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut said)) };
    super::text(&said)
  };
  // Numbered one after the other from Monday's.
  let names = std::array::from_fn(|i| asked(LOCALE_SSHORTESTDAYNAME1 + i as u32));
  let first = asked(LOCALE_IFIRSTDAYOFWEEK).parse().unwrap_or(0);
  (names, first)
}
