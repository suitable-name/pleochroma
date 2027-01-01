//! The export date a printed cutting sheet carries: the month and year, in English, read from
//! the clock of this computer, in local time, here in the app layer. The shared sheet builders
//! are pure and take the text as given.

use crate::local_time::WallClock;
use pleochroma_editor::cut_sheet::month_year_text;

/// `"October 2026"`: the month and the year `clock` shows.
pub fn date_text_at(clock: WallClock) -> String {
    let (year, month, ..) = clock.civil();
    month_year_text(year, month)
}

/// The month and the year on this computer's clock, as the sheet prints them.
pub fn current_date_text() -> String {
    date_text_at(WallClock::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_time::with_test_offset;

    /// Fails unless `text` is an English month and a year from 2024 on.
    fn assert_month_and_year(text: &str) {
        let (month, year) = text.split_once(' ').expect("month and year");
        assert!(year.parse::<i64>().is_ok_and(|y| y >= 2024), "{text}");
        assert!(
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December"
            ]
            .contains(&month),
            "{text}"
        );
    }

    /// Month and year change at local midnight, east and west of Greenwich.
    #[test]
    fn the_sheet_prints_the_month_of_the_cutters_clock() {
        for (seconds, offset, expected) in [
            (1_793_489_400, 0, "October 2026"),
            (1_793_489_400, 3_600, "November 2026"),
            (1_793_489_400, 1_799, "October 2026"),
            (1_793_489_400, 1_800, "November 2026"),
            (1_793_493_000, 0, "November 2026"),
            (1_793_493_000, -3_600, "October 2026"),
            (1_798_759_800, 3_600, "January 2027"),
            (1_798_759_800, 0, "December 2026"),
        ] {
            let clock = WallClock::with_offset(seconds, offset);
            assert_eq!(date_text_at(clock), expected, "{seconds} {offset}");
        }
    }

    /// 45 days each way, so that the two months differ on every day of the year.
    #[test]
    fn the_current_date_follows_this_computers_offset() {
        let east = with_test_offset(3_888_000, current_date_text);
        let west = with_test_offset(-3_888_000, current_date_text);
        assert_ne!(east, west);
        assert_month_and_year(&east);
        assert_month_and_year(&west);
    }

    /// The epoch, a leap day and a day in March 2024.
    #[test]
    fn the_date_is_the_english_month_and_year() {
        let text = |seconds| date_text_at(WallClock::with_offset(seconds, 0));
        assert_eq!(text(0), "January 1970");
        assert_eq!(text(1_709_208_000), "February 2024");
        assert_eq!(text(1_709_618_828), "March 2024");
    }

    #[test]
    fn the_current_date_names_a_month() {
        assert_month_and_year(&current_date_text());
    }
}
