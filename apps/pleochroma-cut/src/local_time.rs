//! Local dates and times as displayed by the operating system.
//!
//! The standard library has no local time conversion. SQLite is already part of the
//! program, and its `localtime` modifier asks the operating system for the offset at
//! the given instant.

use pleochroma_cut_core::rough_plan::saved::naming::civil_from_unix_seconds;
use rusqlite::Connection;
#[cfg(test)]
use std::cell::Cell;
use std::{
    sync::{LazyLock, Mutex, Once, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_OFFSET: i64 = 26 * 3_600;

#[cfg(test)]
thread_local! {
    static TEST_OFFSET: Cell<Option<i64>> = const { Cell::new(None) };
}

/// An instant as the clock on this computer's wall shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallClock(i64);

impl WallClock {
    pub fn at(unix_seconds: i64) -> Self {
        Self::with_offset(unix_seconds, offset_at(unix_seconds))
    }

    pub fn now() -> Self {
        Self::at(unix_seconds_of(SystemTime::now()))
    }

    pub const fn with_offset(unix_seconds: i64, offset_seconds: i64) -> Self {
        Self(unix_seconds.saturating_add(offset_seconds))
    }

    /// The wall time as if it were UTC, for shared functions that format Unix seconds.
    /// Never store this value or compare it with a stored time.
    pub const fn seconds(self) -> i64 {
        self.0
    }

    pub fn civil(self) -> (i64, u32, u32, u32, u32, u32) {
        civil_from_unix_seconds(self.seconds())
    }

    pub fn date_text(self) -> String {
        let (year, month, day, ..) = self.civil();
        format!("{year:04}-{month:02}-{day:02}")
    }

    pub fn time_text(self) -> String {
        let (_, _, _, hour, minute, _) = self.civil();
        format!("{hour:02}:{minute:02}")
    }
}

fn unix_seconds_of(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
}

fn offset_at(unix_seconds: i64) -> i64 {
    static CLOCK: LazyLock<Mutex<Option<Connection>>> =
        LazyLock::new(|| Mutex::new(Connection::open_in_memory().ok()));
    static WARNED: Once = Once::new();

    #[cfg(test)]
    if let Some(offset) = TEST_OFFSET.get() {
        return offset;
    }

    let offset = {
        let clock = CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
        offset_from(clock.as_ref(), unix_seconds)
    };
    offset.unwrap_or_else(|| {
        WARNED.call_once(|| tracing::warn!("Could not determine local time. Showing UTC."));
        0
    })
}

fn offset_from(clock: Option<&Connection>, unix_seconds: i64) -> Option<i64> {
    let offset = clock?
        .query_row(
            "SELECT CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER) - ?1",
            [unix_seconds],
            |row| row.get::<_, i64>(0),
        )
        .ok()?;
    plausible(offset)
}

fn plausible(offset: i64) -> Option<i64> {
    (-MAX_OFFSET..=MAX_OFFSET).contains(&offset).then_some(offset)
}

#[cfg(test)]
pub fn with_test_offset<T>(offset_seconds: i64, run: impl FnOnce() -> T) -> T {
    struct RestoreOffset(Option<i64>);

    impl Drop for RestoreOffset {
        fn drop(&mut self) {
            TEST_OFFSET.set(self.0);
        }
    }

    let _restore = RestoreOffset(TEST_OFFSET.replace(Some(offset_seconds)));
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{panic::catch_unwind, time::Duration};

    #[test]
    fn the_wall_clock_applies_the_offset_of_the_computer() -> rusqlite::Result<()> {
        let offset = WallClock::with_offset(1_798_068_600, 3_600);
        assert_eq!(offset.date_text(), "2026-12-24");
        assert_eq!(offset.time_text(), "00:30");
        assert_eq!(offset.civil(), (2026, 12, 24, 0, 30, 0));
        assert_eq!(offset.seconds(), 1_798_072_200);

        let utc = WallClock::with_offset(1_798_068_600, 0);
        assert_eq!(utc.date_text(), "2026-12-23");
        assert_eq!(utc.time_text(), "23:30");
        assert_eq!(WallClock::with_offset(i64::MAX, 3_600).seconds(), i64::MAX);
        assert_eq!(WallClock::with_offset(i64::MIN, -3_600).seconds(), i64::MIN);

        let clock = Connection::open_in_memory()?;
        for instant in [1_768_478_400_i64, 1_784_116_800_i64] {
            let expected: String = clock.query_row(
                "SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')",
                [instant],
                |row| row.get(0),
            )?;
            let at = WallClock::at(instant);
            assert_eq!(format!("{} {}", at.date_text(), at.time_text()), expected);
        }
        Ok(())
    }

    #[test]
    fn a_clock_without_an_answer_shows_utc() -> rusqlite::Result<()> {
        let clock = Connection::open_in_memory()?;
        assert_eq!(offset_from(None, 0), None);
        assert_eq!(offset_from(Some(&clock), i64::MAX), None);
        for (offset, expected) in [
            (0, Some(0)),
            (93_600, Some(93_600)),
            (93_601, None),
            (-93_600, Some(-93_600)),
            (-93_601, None),
        ] {
            assert_eq!(plausible(offset), expected);
        }
        assert_eq!(offset_at(i64::MAX), 0);
        assert_eq!(unix_seconds_of(UNIX_EPOCH - Duration::from_secs(1)), 0);
        assert_eq!(unix_seconds_of(UNIX_EPOCH + Duration::from_secs(5)), 5);

        let before = WallClock::at(100);
        with_test_offset(3_600, || {
            assert_eq!(WallClock::at(100).seconds(), 3_700);
            with_test_offset(-7_200, || assert_eq!(WallClock::at(100).seconds(), -7_100));
            assert_eq!(WallClock::at(100).seconds(), 3_700);
        });
        assert_eq!(WallClock::at(100), before);
        let panic = catch_unwind(|| {
            with_test_offset(3_600, || {
                assert_eq!(WallClock::at(100).seconds(), 3_700);
                panic!("stop");
            });
        })
        .expect_err("the test offset body panics");
        assert_eq!(panic.downcast_ref::<&str>().copied(), Some("stop"));
        assert_eq!(WallClock::at(100), before);
        Ok(())
    }
}
