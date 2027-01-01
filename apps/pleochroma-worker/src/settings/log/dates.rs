//! Dates and times of the log, in UTC: the clock, the day count and the names of the daily files.

use pleochroma_net::admin::status::UnixSeconds;
use std::time::{SystemTime, UNIX_EPOCH};

/// What the file names start with.
const FILE_PREFIX: &str = "coordinator-";

/// What the file names end with.
const FILE_SUFFIX: &str = ".log";

/// The time of day of a unix time, `14:02:07` (UTC).
#[must_use]
pub fn clock(time: UnixSeconds) -> String {
    let s = time % 86_400;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}

/// Now as unix seconds and the milliseconds within the second.
pub(super) fn now() -> (UnixSeconds, u32) {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or((0, 0), |d| (d.as_secs(), d.subsec_millis()))
}

/// Days since 1970-01-01 of a unix time.
pub(super) fn day_of(time: UnixSeconds) -> i64 {
    i64::try_from(time / 86_400).unwrap_or(0)
}

/// The file name of a day: `coordinator-2026-11-16.log`.
pub(super) fn file_name(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{FILE_PREFIX}{y:04}-{m:02}-{d:02}{FILE_SUFFIX}")
}

/// The day a log file name stands for; `None` for any other name.
pub(super) fn parse_file_day(name: &str) -> Option<i64> {
    let date = name.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_SUFFIX)?;
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i64 = date.get(0..4)?.parse().ok()?;
    let m: u32 = date.get(5..7)?.parse().ok()?;
    let d: u32 = date.get(8..10)?.parse().ok()?;
    checked_days_from_civil(y, m, d)
}

/// The calendar date (year, month, day) of a day count since 1970-01-01.
pub(super) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    i32::try_from(days + UNIX_EPOCH_JULIAN_DAY)
        .ok()
        .and_then(|julian| time::Date::from_julian_day(julian).ok())
        .map_or((1970, 1, 1), |date| {
            (
                i64::from(date.year()),
                u32::from(u8::from(date.month())),
                u32::from(date.day()),
            )
        })
}

/// The day count since 1970-01-01 of a calendar date (0 for a date that does not exist).
#[cfg(test)]
pub(super) fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    checked_days_from_civil(year, month, day).unwrap_or(0)
}

/// The day count since 1970-01-01 of a calendar date, `None` for a date that does not exist.
fn checked_days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let year = i32::try_from(year).ok()?;
    let month = time::Month::try_from(u8::try_from(month).ok()?).ok()?;
    let date = time::Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()?;
    Some(i64::from(date.to_julian_day()) - UNIX_EPOCH_JULIAN_DAY)
}

/// The Julian day number of 1970-01-01.
const UNIX_EPOCH_JULIAN_DAY: i64 = 2_440_588;
