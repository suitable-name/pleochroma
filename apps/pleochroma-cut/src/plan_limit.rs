//! The Rough planner's "Scan Plan Time Limit".
//!
//! A plan of a rough with a mesh or around locked stones can run for minutes
//! (`job::obeys_time_limit` of the core says which). The limit is a deadline the plan's
//! progress callback checks, in seconds, `0` for none. When it is reached the plan stops
//! and shows the layouts found so far. This module holds the window-free parts: the
//! deadline, the text of the field, the words of the notes and the stored value.

use crate::settings::SettingsPersister;
use std::time::{Duration, Instant};

/// The limit of a fresh settings file, in seconds.
pub const DEFAULT_LIMIT_SECS: u32 = 120;

/// The largest limit the field takes, in seconds (one day). Larger values are refused.
pub const MAX_LIMIT_SECS: u32 = 86_400;

/// The label of the field on screen.
const FIELD: &str = "Scan Plan Time Limit";

/// Shown when the field does not hold whole seconds.
pub const BAD_LIMIT_MESSAGE: &str =
    "Scan Plan Time Limit must be a whole number of seconds (0 = no limit).";

/// `secs` within the range the field takes: at most [`MAX_LIMIT_SECS`].
#[must_use]
pub const fn clamp_limit_secs(secs: u32) -> u32 {
    if secs > MAX_LIMIT_SECS {
        MAX_LIMIT_SECS
    } else {
        secs
    }
}

/// A running plan's deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanDeadline {
    start: Instant,
    limit: Duration,
}

impl PlanDeadline {
    /// The deadline `limit_secs` after `start`; `None` for `0` (no limit). A limit above
    /// [`MAX_LIMIT_SECS`] counts as that.
    #[must_use]
    pub fn new(start: Instant, limit_secs: u32) -> Option<Self> {
        (limit_secs > 0).then(|| Self {
            start,
            limit: Duration::from_secs(u64::from(clamp_limit_secs(limit_secs))),
        })
    }

    /// Whether `now` is at or past the deadline.
    #[must_use]
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.limit
    }

    /// The time left at `now`, zero once expired.
    #[must_use]
    pub fn remaining(&self, now: Instant) -> Duration {
        self.limit
            .saturating_sub(now.saturating_duration_since(self.start))
    }
}

/// Parses the field: whole seconds, `0` for no limit. Surrounding blanks are ignored.
///
/// # Errors
///
/// Returns the message for the window's `error_text` for text that is not a whole number
/// of seconds, or one above [`MAX_LIMIT_SECS`].
pub fn parse_limit(text: &str) -> Result<u32, String> {
    let secs: u32 = text
        .trim()
        .parse()
        .map_err(|_| BAD_LIMIT_MESSAGE.to_string())?;
    if secs > MAX_LIMIT_SECS {
        return Err(format!(
            "{FIELD} must be at most {MAX_LIMIT_SECS} s (0 = no limit)."
        ));
    }
    Ok(secs)
}

/// The note on a plan that was stopped by the limit but has layouts.
#[must_use]
pub fn stop_note(limit_secs: u64) -> String {
    format!(
        "Stopped at the time limit ({limit_secs} s): partial search; a rerun may differ. \
         Raise the {FIELD} under Plan Settings for a full plan."
    )
}

/// The message for a plan that was stopped by the limit before any layout existed.
#[must_use]
pub fn nothing_found_message(limit_secs: u64) -> String {
    format!(
        "The time limit ({limit_secs} s) was reached before the plan had found any layout. \
         Raise the {FIELD} under Plan Settings (0 = no limit) and plan again."
    )
}

/// The stored limit in seconds; the default when there is no settings persister.
#[must_use]
pub fn stored_limit_secs() -> u32 {
    SettingsPersister::installed_for_this_thread().map_or(DEFAULT_LIMIT_SECS, |persister| {
        persister.snapshot().settings.plan_time_limit_secs
    })
}

/// Stores `secs` as the limit through the settings persister. Returns whether there was
/// one to write through.
pub fn store_limit_secs(secs: u32) -> bool {
    SettingsPersister::installed_for_this_thread().is_some_and(|persister| {
        persister.update(|file| file.settings.plan_time_limit_secs = secs);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsFile;
    use pleochroma_rules::{Fact, Rel, check_facts, values_after};

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn zero_is_no_limit() {
        assert_eq!(PlanDeadline::new(Instant::now(), 0), None);
    }

    #[test]
    fn the_deadline_expires_exactly_at_the_limit() {
        let start = Instant::now();
        let deadline = PlanDeadline::new(start, 5).expect("a limit");
        assert!(!deadline.expired(start));
        assert!(!deadline.expired(at(start, 4)));
        assert!(deadline.expired(at(start, 5)));
        assert!(deadline.expired(at(start, 500)));
        assert_eq!(deadline.remaining(start), Duration::from_secs(5));
    }

    #[test]
    fn the_time_left_counts_down_and_stops_at_zero() {
        let start = Instant::now();
        let deadline = PlanDeadline::new(start, 120).expect("a limit");
        assert_eq!(deadline.remaining(start), Duration::from_secs(120));
        assert_eq!(deadline.remaining(at(start, 20)), Duration::from_secs(100));
        assert_eq!(deadline.remaining(at(start, 999)), Duration::ZERO);
        // A clock reading before the start is no time spent.
        assert_eq!(
            deadline.remaining(start.checked_sub(Duration::from_secs(1)).unwrap_or(start)),
            Duration::from_secs(120)
        );
    }

    #[test]
    fn a_huge_limit_counts_as_the_largest() {
        let start = Instant::now();
        let deadline = PlanDeadline::new(start, u32::MAX).expect("a limit");
        assert_eq!(
            deadline.remaining(start),
            Duration::from_secs(u64::from(MAX_LIMIT_SECS))
        );
    }

    #[test]
    fn the_field_takes_whole_seconds_and_zero() {
        assert_eq!(parse_limit("120"), Ok(120));
        assert_eq!(parse_limit("  5 "), Ok(5));
        assert_eq!(parse_limit("0"), Ok(0));
        assert_eq!(parse_limit("86400"), Ok(86_400));
        for bad in ["", " ", "abc", "-1", "2.5", "1e3", "86401", "99999999999"] {
            assert!(parse_limit(bad).is_err(), "{bad:?}");
        }
        assert_eq!(parse_limit("x"), Err(BAD_LIMIT_MESSAGE.to_string()));
        assert!(parse_limit("86401").unwrap_err().contains("86400"));
    }

    #[test]
    fn the_notes_name_the_limit_and_the_field() {
        assert_eq!(
            stop_note(5),
            "Stopped at the time limit (5 s): partial search; a rerun may differ. \
             Raise the Scan Plan Time Limit under Plan Settings for a full plan."
        );
        assert_eq!(
            nothing_found_message(5),
            "The time limit (5 s) was reached before the plan had found any layout. \
             Raise the Scan Plan Time Limit under Plan Settings (0 = no limit) and plan again."
        );
        assert_eq!(
            parse_limit("x"),
            Err("Scan Plan Time Limit must be a whole number of seconds (0 = no limit).".to_string())
        );
        assert!(BAD_LIMIT_MESSAGE.starts_with(FIELD));
        assert_eq!(
            parse_limit("86401"),
            Err("Scan Plan Time Limit must be at most 86400 s (0 = no limit).".to_string())
        );
    }

    #[test]
    fn the_notes_use_the_names_on_the_screen() {
        let form = include_str!("../ui/components/rough_planner/plan_form.slint");
        assert!(form.contains(&format!("label: \"{FIELD}\";")));
        let window = include_str!("../ui/rough_planner_window.slint");
        assert!(window.contains("title: \"Plan Settings\";"));
        for note in [stop_note(5), nothing_found_message(5)] {
            assert!(note.contains("under Plan Settings"), "{note}");
        }
    }

    #[test]
    fn a_stored_limit_outside_the_range_loads_as_the_one_that_is_used() {
        let rows: [(i64, u32); 7] = [
            (-1, 120),
            (0, 0),
            (1, 1),
            (86_400, 86_400),
            (86_401, 86_400),
            (100_000, 86_400),
            (5_000_000_000, 86_400),
        ];
        for (stored, expected) in rows {
            let file: SettingsFile =
                toml::from_str(&format!("[settings]\nplan_time_limit_secs = {stored}\n"))
                    .expect("a limit");
            let loaded = file.settings.plan_time_limit_secs;
            assert_eq!(loaded, expected, "stored {stored}");
            assert_eq!(parse_limit(&loaded.to_string()), Ok(loaded), "stored {stored}");
        }
    }

    #[test]
    fn the_settings_page_names_the_limits_of_the_two_keys() {
        let page = include_str!("../docs/settings.md");
        let row = page
            .lines()
            .find(|line| line.starts_with("| `plan_time_limit_secs`"))
            .expect("the row of the time limit");
        let last_cell = row
            .trim_end()
            .trim_end_matches('|')
            .rsplit('|')
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('`')
            .to_string();
        let mut stated = values_after(row, "a value above `");
        stated.extend(values_after(row, "counts as `"));
        stated.push(last_cell);
        check_facts(&[Fact {
            row: "the scan plan time limit",
            file: "docs/settings.md",
            stated,
            rel: Rel::Equal,
            code: vec![
                MAX_LIMIT_SECS.to_string(),
                MAX_LIMIT_SECS.to_string(),
                DEFAULT_LIMIT_SECS.to_string(),
            ],
        }]);
    }

    #[test]
    fn an_old_settings_file_loads_the_default_limit() {
        let parsed: SettingsFile =
            toml::from_str("[settings]\nexposure = 1.1\n").expect("an old file");
        assert_eq!(parsed.settings.plan_time_limit_secs, DEFAULT_LIMIT_SECS);
        let set: SettingsFile =
            toml::from_str("[settings]\nplan_time_limit_secs = 0\n").expect("a limit of zero");
        assert_eq!(set.settings.plan_time_limit_secs, 0);
    }
}
