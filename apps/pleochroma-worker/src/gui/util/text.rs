//! Texts for times, spans, counts, sizes and percentages.
//!
//! One version of each, so every page says the same thing the same way. Every function is
//! pure: a relative time takes the moment "now" from its caller, so nothing here reads the
//! clock.
//!
//! The rounding rule is stated here once: a percentage rounds to the nearest whole percent,
//! and a job that is not finished never shows 100 %, however close it is (see [`percent`]).

/// Seconds in a minute.
const MINUTE: u64 = 60;
/// Seconds in an hour.
const HOUR: u64 = 60 * MINUTE;
/// Seconds in a day.
const DAY: u64 = 24 * HOUR;

/// How long ago, in plain words: "just now", "5 min ago", "3 h ago", "yesterday" or
/// "4 days ago".
///
/// Lower case, so it fits inside a sentence ("Last seen 5 min ago"); use [`sentence_case`] for
/// a text that stands alone.
#[must_use]
pub fn ago(seconds: u64) -> String {
    if seconds < MINUTE {
        "just now".to_owned()
    } else if seconds < HOUR {
        format!("{} min ago", seconds / MINUTE)
    } else if seconds < DAY {
        format!("{} h ago", seconds / HOUR)
    } else if seconds < 2 * DAY {
        "yesterday".to_owned()
    } else {
        format!("{} days ago", seconds / DAY)
    }
}

/// [`ago`] for the moment `then`, seen from `now` (both Unix seconds).
///
/// A moment in the future (a clock that is a little off) reads "just now", never a negative
/// or a wrapped-around span.
#[must_use]
pub fn ago_at(now: u64, then: u64) -> String {
    ago(now.saturating_sub(then))
}

/// "Connected for 12 min", "Connected just now" (under a minute) or "Connected" when the
/// moment it connected is not known; `since` and `now` are Unix seconds.
#[must_use]
pub fn connected_text(since: Option<u64>, now: u64) -> String {
    since.map_or_else(
        || "Connected".to_string(),
        |since| {
            let seconds = now.saturating_sub(since);
            if seconds < 60 {
                "Connected just now".to_string()
            } else {
                format!("Connected for {}", duration_text(seconds))
            }
        },
    )
}

/// The "now" a page measures its relative times from.
///
/// It is the coordinator's own clock as its status carries it (`status_now`, Unix seconds), so
/// a coordinator on another computer whose
/// clock differs from this one still reads right. A status with no time (0) falls back to
/// this computer's clock.
#[must_use]
pub fn coordinator_now(status_now: u64) -> u64 {
    if status_now == 0 {
        crate::control::status::unix_now()
    } else {
        status_now
    }
}

/// `text` with its first letter in upper case: "just now" becomes "Just now".
#[must_use]
pub fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect::<String>()
    })
}

/// A span in plain words: "under a minute", "12 min", "2 h 5 min", "1 day" or "3 days".
///
/// Whole days drop the hours; below a day the smaller unit is dropped when it is zero.
#[must_use]
pub fn duration_text(seconds: u64) -> String {
    if seconds < MINUTE {
        return "under a minute".to_owned();
    }
    let minutes = seconds / MINUTE;
    if minutes < 60 {
        format!("{minutes} min")
    } else if seconds < DAY {
        let (hours, rest) = (minutes / 60, minutes % 60);
        if rest == 0 {
            format!("{hours} h")
        } else {
            format!("{hours} h {rest} min")
        }
    } else {
        let days = seconds / DAY;
        format!("{days} {}", if days == 1 { "day" } else { "days" })
    }
}

/// How long something has been running, for a counter that ticks: "12 s", "2 min 05 s", then
/// from an hour on the words of [`duration_text`] ("1 h 5 min", "3 days").
#[must_use]
pub fn elapsed_text(seconds: u64) -> String {
    if seconds < MINUTE {
        format!("{seconds} s")
    } else if seconds < HOUR {
        format!("{} min {:02} s", seconds / MINUTE, seconds % MINUTE)
    } else {
        duration_text(seconds)
    }
}

/// `value` with a comma between the thousands: 4812 becomes "4,812".
#[must_use]
pub fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// [`group_digits`] for a `usize` count (a number of lines or rows).
#[must_use]
pub fn group_count(count: usize) -> String {
    group_digits(u64::try_from(count).unwrap_or(u64::MAX))
}

/// A byte count in plain units: "512 B", "1.5 KB", "412 MB", "1.5 GB".
///
/// Units are 1024 apart. A value below 10 of its unit shows one decimal, a larger one is
/// whole; the value is rounded to the nearest, and a value that would round to 1024 moves to
/// the next unit ("1.0 MB", never "1024 KB"). The largest unit is TB.
#[must_use]
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let bytes = u128::from(bytes);
    let last = UNITS.len() - 1;
    UNITS
        .iter()
        .enumerate()
        .find_map(|(i, name)| {
            let divisor = 1_u128 << (10 * (i + 1));
            // The value in tenths of the unit and in whole units, each rounded to the nearest
            // from the bytes themselves: rounding the rounded tenths again turned 1023.499 KB
            // into 1024.
            let tenths = (bytes * 10 + divisor / 2) / divisor;
            let whole = (bytes + divisor / 2) / divisor;
            if whole >= 1024 && i < last {
                None
            } else if tenths < 100 {
                Some(format!("{}.{} {name}", tenths / 10, tenths % 10))
            } else {
                Some(format!("{whole} {name}"))
            }
        })
        .unwrap_or_default()
}

/// A fraction as a whole percent, 0 to 100.
///
/// The rounding rule, stated once: the fraction is clamped to 0 to 1 and rounded to the
/// nearest whole percent (halves up). Only a `finished` job shows 100; a job that is still
/// running, queued, failed or cancelled stops at 99, so 99.95 % of a running job reads 99 %
/// and never a finished-looking 100 %. A fraction that is not a number counts as 0.
#[must_use]
pub fn percent(fraction: f32, finished: bool) -> u32 {
    if finished {
        return 100;
    }
    let scaled = f64::from(fraction.clamp(0.0, 1.0)) * 100.0;
    // The number of whole percents 0..99 whose rounding point (n + 0.5) the value has reached;
    // counting needs no float-to-integer cast.
    let reached = (0..99_u32)
        .filter(|n| f64::from(*n) + 0.5 <= scaled)
        .count();
    u32::try_from(reached).unwrap_or(99)
}

/// [`percent`] as text: "45 %".
#[must_use]
pub fn percent_text(fraction: f32, finished: bool) -> String {
    format!("{} %", percent(fraction, finished))
}

/// A picture size: "4096 × 2304", or empty when the size is not known (a side of 0).
#[must_use]
pub fn dimensions_text(width: u32, height: u32) -> String {
    if width == 0 || height == 0 {
        String::new()
    } else {
        format!("{width} \u{d7} {height}")
    }
}

/// The trace rate in plain words, from a rate in million samples per second: "4.2 M samples/s",
/// "42 M samples/s", "1.3 G samples/s"; empty while it is unknown or too small to mean anything.
///
/// The text is what the value rounds to, so 999.96 reads "1.0 G samples/s" and never
/// "1000 M samples/s", and 9.96 reads "10 M samples/s" and never "10.0 M samples/s".
#[must_use]
pub fn rate_text(rate_mps: Option<f64>) -> String {
    match rate_mps {
        Some(rate) if rate.is_finite() && rate >= 999.5 => {
            format!("{:.1} G samples/s", rate / 1000.0)
        }
        Some(rate) if rate.is_finite() && rate >= 9.95 => format!("{rate:.0} M samples/s"),
        Some(rate) if rate.is_finite() && rate >= 0.05 => format!("{rate:.1} M samples/s"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time, duration, digit, byte and percent texts at their edges.
    #[test]
    fn every_kind_of_text_holds_at_its_edges() {
        ago_changes_unit_exactly_at_the_boundaries();
        duration_changes_unit_exactly_at_the_boundaries();
        digits_are_grouped_by_three();
        sizes_change_unit_exactly_at_the_boundaries();
        percent_treats_out_of_range_and_not_a_number_as_the_nearest_end();
        // One edge of each kind, stated here for the evidence record of this scenario.
        assert_eq!(ago(86_400), "yesterday");
        assert_eq!(duration_text(86_400), "1 day");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(size_text(1024), "1.0 KB");
        assert_eq!(percent(f32::NAN, false), 0);
    }

    #[test]
    fn a_picture_size_reads_empty_when_unknown() {
        assert_eq!(dimensions_text(4096, 2304), "4096 \u{d7} 2304");
        assert_eq!(dimensions_text(0, 2304), "");
        assert_eq!(dimensions_text(4096, 0), "");
    }

    #[test]
    fn relative_times_run_on_the_coordinators_clock() {
        // A coordinator whose clock is far from this computer's: its own time decides.
        assert_eq!(coordinator_now(5_000), 5_000);
        assert_eq!(ago_at(coordinator_now(5_000), 4_000), ago(1_000));
        // A status without a time falls back to this computer's clock.
        let own = crate::control::status::unix_now();
        assert!(coordinator_now(0).abs_diff(own) < 60);
    }

    #[test]
    fn a_rate_reads_as_what_it_rounds_to() {
        assert_eq!(rate_text(Some(4.2)), "4.2 M samples/s");
        assert_eq!(rate_text(Some(42.4)), "42 M samples/s");
        assert_eq!(rate_text(Some(1_300.0)), "1.3 G samples/s");
        assert_eq!(rate_text(Some(999.96)), "1.0 G samples/s");
        assert_eq!(rate_text(Some(999.4)), "999 M samples/s");
        assert_eq!(rate_text(Some(9.96)), "10 M samples/s");
        assert_eq!(rate_text(Some(9.94)), "9.9 M samples/s");
        assert_eq!(rate_text(Some(0.0)), "");
        assert_eq!(rate_text(Some(f64::NAN)), "");
        assert_eq!(rate_text(None), "");
    }

    #[test]
    fn ago_changes_unit_exactly_at_the_boundaries() {
        assert_eq!(ago(0), "just now");
        assert_eq!(ago(59), "just now");
        assert_eq!(ago(60), "1 min ago");
        assert_eq!(ago(3599), "59 min ago");
        assert_eq!(ago(3600), "1 h ago");
        assert_eq!(ago(86_399), "23 h ago");
        assert_eq!(ago(86_400), "yesterday");
        assert_eq!(ago(172_799), "yesterday");
        assert_eq!(ago(172_800), "2 days ago");
        assert_eq!(ago(30 * 86_400), "30 days ago");
    }

    #[test]
    fn ago_never_says_one_days() {
        // The settings copy had no "yesterday" and read "1 days ago" for a day.
        assert!(!ago(86_400).contains("1 days"));
        assert!(!ago(100_000).contains("1 days"));
    }

    #[test]
    fn ago_survives_the_largest_span() {
        let text = ago(u64::MAX);
        assert!(text.ends_with(" days ago"), "{text}");
    }

    #[test]
    fn ago_at_reads_a_future_moment_as_just_now() {
        assert_eq!(ago_at(1000, 1000), "just now");
        assert_eq!(ago_at(1000, 1001), "just now");
        assert_eq!(ago_at(0, u64::MAX), "just now");
        assert_eq!(ago_at(1000, 940), "1 min ago");
        assert_eq!(ago_at(u64::MAX, 0), ago(u64::MAX));
    }

    #[test]
    fn sentence_case_raises_only_the_first_letter() {
        assert_eq!(sentence_case("just now"), "Just now");
        assert_eq!(sentence_case("Yesterday"), "Yesterday");
        assert_eq!(sentence_case(""), "");
        assert_eq!(sentence_case("\u{e9}t\u{e9}"), "\u{c9}t\u{e9}");
        assert_eq!(sentence_case("5 min ago"), "5 min ago");
    }

    #[test]
    fn duration_changes_unit_exactly_at_the_boundaries() {
        assert_eq!(duration_text(0), "under a minute");
        assert_eq!(duration_text(59), "under a minute");
        assert_eq!(duration_text(60), "1 min");
        assert_eq!(duration_text(119), "1 min");
        assert_eq!(duration_text(3599), "59 min");
        assert_eq!(duration_text(3600), "1 h");
        assert_eq!(duration_text(3660), "1 h 1 min");
        assert_eq!(duration_text(7500), "2 h 5 min");
        assert_eq!(duration_text(86_399), "23 h 59 min");
        assert_eq!(duration_text(86_400), "1 day");
        assert_eq!(duration_text(172_799), "1 day");
        assert_eq!(duration_text(172_800), "2 days");
    }

    #[test]
    fn duration_survives_the_largest_span() {
        let text = duration_text(u64::MAX);
        assert!(text.ends_with(" days"), "{text}");
    }

    #[test]
    fn elapsed_counts_seconds_then_minutes_with_seconds_then_hours() {
        assert_eq!(elapsed_text(0), "0 s");
        assert_eq!(elapsed_text(1), "1 s");
        assert_eq!(elapsed_text(59), "59 s");
        assert_eq!(elapsed_text(60), "1 min 00 s");
        assert_eq!(elapsed_text(125), "2 min 05 s");
        assert_eq!(elapsed_text(3599), "59 min 59 s");
        assert_eq!(elapsed_text(3600), "1 h");
        assert_eq!(elapsed_text(3900), "1 h 5 min");
        assert_eq!(elapsed_text(90_000), "1 day");
    }

    #[test]
    fn connected_reads_relative_to_now() {
        assert_eq!(connected_text(None, 5_000), "Connected");
        assert_eq!(connected_text(Some(1_000), 1_030), "Connected just now");
        assert_eq!(connected_text(Some(1_000), 900), "Connected just now");
        assert_eq!(connected_text(Some(1_000), 1_720), "Connected for 12 min");
    }

    #[test]
    fn digits_are_grouped_by_three() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(1), "1");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(4812), "4,812");
        assert_eq!(group_digits(100_000), "100,000");
        assert_eq!(group_digits(1_234_567), "1,234,567");
        assert_eq!(group_digits(u64::MAX), "18,446,744,073,709,551,615");
    }

    #[test]
    fn counts_group_like_numbers() {
        assert_eq!(group_count(0), "0");
        assert_eq!(group_count(999), "999");
        assert_eq!(group_count(1284), "1,284");
        assert!(group_count(usize::MAX).contains(','));
    }

    #[test]
    fn sizes_change_unit_exactly_at_the_boundaries() {
        assert_eq!(size_text(0), "0 B");
        assert_eq!(size_text(1), "1 B");
        assert_eq!(size_text(1023), "1023 B");
        assert_eq!(size_text(1024), "1.0 KB");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(10_188), "9.9 KB");
        assert_eq!(size_text(10_240), "10 KB");
        assert_eq!(size_text(1_047_552), "1023 KB");
        assert_eq!(size_text(412 * 1024 * 1024), "412 MB");
        assert_eq!(size_text(1_610_612_736), "1.5 GB");
        assert_eq!(size_text(8 * 1024 * 1024 * 1024), "8.0 GB");
        assert_eq!(size_text(12 * 1024 * 1024 * 1024), "12 GB");
    }

    #[test]
    fn a_size_that_rounds_to_1024_moves_to_the_next_unit() {
        assert_eq!(size_text(1_048_063), "1023 KB");
        assert_eq!(size_text(1_048_064), "1.0 MB");
        assert_eq!(size_text(1_048_575), "1.0 MB");
        assert_eq!(size_text(1_048_576), "1.0 MB");
    }

    #[test]
    fn sizes_survive_the_largest_value() {
        assert_eq!(size_text(1 << 40), "1.0 TB");
        assert_eq!(size_text(u64::MAX), "16777216 TB");
    }

    #[test]
    fn a_running_job_never_shows_100_percent() {
        assert_eq!(percent(1.0, false), 99);
        assert_eq!(percent(0.9995, false), 99);
        assert_eq!(percent(0.995, false), 99);
        assert_eq!(percent(0.994, false), 99);
        assert_eq!(percent_text(0.9995, false), "99 %");
        assert_eq!(percent_text(7.0, false), "99 %");
    }

    #[test]
    fn a_finished_job_shows_100_percent() {
        assert_eq!(percent(1.0, true), 100);
        assert_eq!(percent(0.0, true), 100);
        assert_eq!(percent_text(1.0, true), "100 %");
    }

    #[test]
    fn percent_rounds_to_the_nearest_whole_percent() {
        assert_eq!(percent(0.0, false), 0);
        assert_eq!(percent(0.004, false), 0);
        assert_eq!(percent(0.006, false), 1);
        assert_eq!(percent(0.29, false), 29);
        assert_eq!(percent(0.5, false), 50);
        assert_eq!(percent(0.57, false), 57);
        assert_eq!(percent(0.984, false), 98);
        assert_eq!(percent_text(0.45, false), "45 %");
    }

    #[test]
    fn percent_treats_out_of_range_and_not_a_number_as_the_nearest_end() {
        assert_eq!(percent(-1.0, false), 0);
        assert_eq!(percent(f32::NAN, false), 0);
        assert_eq!(percent(f32::INFINITY, false), 99);
        assert_eq!(percent(f32::NEG_INFINITY, false), 0);
    }
}
