//! The clock and the battery.

use windows::Win32::Globalization::{
  DATE_LONGDATE, DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::core::PCWSTR;

use crate::sys::Now;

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
  Now {
    time: super::text(&time),
    date: super::text(&date),
    day: super::text(&day),
    battery: has.then_some((power.BatteryLifePercent, power.ACLineStatus == 1)),
  }
}
