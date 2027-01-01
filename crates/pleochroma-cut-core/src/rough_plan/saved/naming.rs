//! Names and dates of saved plans.
//!
//! The clock is the caller's: every date, name and stamp here takes Unix seconds from the
//! caller, and nothing in this module reads the system time.

use super::dto::MAX_NAME_CHARS;
use crate::rough_plan::{RoughBase, RoughModel};
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};

/// The file extension of an exported plan (Pleochroma Suite Rough Document), without the dot.
pub const EXPORT_EXTENSION: &str = "psrd";

/// The file name suffix of an exported plan, with the dot.
pub const EXPORT_SUFFIX: &str = ".psrd";

/// The extension of a plain TOML file, which an import still accepts when it holds a plan.
pub const IMPORT_TOML_EXTENSION: &str = "toml";

/// The date as "YYYY-MM-DD". Pass the seconds of the clock whose date is wanted.
#[must_use]
pub fn format_unix_date(unix_secs: i64) -> String {
    let (year, month, day, ..) = civil_from_unix_seconds(unix_secs);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Converts Unix seconds (UTC) into `(year, month, day, hour, minute, second)` without a date
/// crate.
///
/// Proleptic Gregorian, from Howard Hinnant's public-domain `civil_from_days`
/// (<http://howardhinnant.github.io/date_algorithms.html>). The tests cover the epoch and a leap
/// day.
#[must_use]
pub fn civil_from_unix_seconds(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    // Every field is bounded by the algorithm's ranges (hour < 24, minute and second < 60,
    // day <= 31, month <= 12), so the narrowing never reaches its fallback.
    let narrow = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    let days = secs.div_euclid(86_400);
    let time_of_day = secs.rem_euclid(86_400).cast_unsigned();
    let hour = narrow(time_of_day / 3600);
    let minute = narrow((time_of_day % 3600) / 60);
    let second = narrow(time_of_day % 60);

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = (z - era * 146_097).cast_unsigned(); // [0, 146096]
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365; // [0, 399]
    let year = year_of_era.cast_signed() + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100); // [0, 365]
    let mp = (5 * day_of_year + 2) / 153; // [0, 11]
    let day = narrow(day_of_year - (153 * mp + 2) / 5 + 1); // [1, 31]
    let month = narrow(if mp < 10 { mp + 3 } else { mp - 9 }); // [1, 12]
    let year = if month <= 2 { year + 1 } else { year };

    (year, month, day, hour, minute, second)
}

/// The suggested name of a plan saved at `unix_secs`.
///
/// For example `Pebble 18x11x10 mm Aquamarine 2026-09-30`, or
/// `Cylinder Ø12x30 mm Quartz 2026-09-30`. Sizes are rounded to whole millimeters. Pass the
/// seconds of the clock whose date is wanted.
#[must_use]
pub fn default_plan_name(model: &RoughModel, material_name: &str, unix_secs: i64) -> String {
    let date = format_unix_date(unix_secs);
    match model.base {
        RoughBase::Block { x_mm, y_mm, z_mm } => {
            format!("Block {x_mm:.0}x{y_mm:.0}x{z_mm:.0} mm {material_name} {date}")
        }
        RoughBase::Pebble { x_mm, y_mm, z_mm } => {
            format!("Pebble {x_mm:.0}x{y_mm:.0}x{z_mm:.0} mm {material_name} {date}")
        }
        RoughBase::Cylinder {
            diameter_mm,
            length_mm,
            ..
        } => format!("Cylinder \u{d8}{diameter_mm:.0}x{length_mm:.0} mm {material_name} {date}"),
        RoughBase::Hull {
            x_mm, y_mm, z_mm, ..
        } => format!("Mesh {x_mm:.0}x{y_mm:.0}x{z_mm:.0} mm {material_name} {date}"),
    }
}

/// A plan name as it is stored: without outer spaces and at most
/// [`MAX_NAME_CHARS`] characters.
#[must_use]
pub fn clean_plan_name(name: &str) -> String {
    name.trim().chars().take(MAX_NAME_CHARS).collect()
}

/// `name` when it is free, else the first free "name (2)", "name (3)", ... An ending "(n)" is
/// counted on.
///
/// The result has at most [`MAX_NAME_CHARS`] characters: the name is shortened, never the
/// number.
#[must_use]
pub fn unique_plan_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    let (stem, start) = split_counter(name).unwrap_or((name, 2));
    let mut number = u64::from(start);
    loop {
        let counter = format!(" ({number})");
        let room = MAX_NAME_CHARS.saturating_sub(counter.chars().count());
        let head: String = stem.chars().take(room).collect();
        let candidate = format!("{}{counter}", head.trim_end());
        if !taken(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// The stem of a name that ends in " (n)" and the number after `n`, when both `n` and that
/// number fit a `u32`.
fn split_counter(name: &str) -> Option<(&str, u32)> {
    let (stem, digits) = name.strip_suffix(')')?.rsplit_once(" (")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let next = digits.parse::<u32>().ok()?.checked_add(1)?;
    Some((stem, next))
}

/// A file name for exporting the plan called `name`.
///
/// Leading dots are dropped (the file would be hidden), the stem follows
/// [`portable_file_stem`] at 120 characters, an empty stem becomes `rough-plan`, and the
/// export suffix is appended.
#[must_use]
pub fn export_file_name(name: &str) -> String {
    let shown =
        name.trim_start_matches(|c: char| c == '.' || (c.is_whitespace() && !c.is_control()));
    let stem = portable_file_stem(shown, MAX_FILE_STEM_CHARS);
    if stem.is_empty() {
        format!("rough-plan{EXPORT_SUFFIX}")
    } else {
        format!("{stem}{EXPORT_SUFFIX}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rough_plan::Axis;

    #[test]
    fn the_epoch_is_1970_01_01() {
        assert_eq!(format_unix_date(0), "1970-01-01");
    }

    #[test]
    fn the_time_of_day_and_times_before_the_epoch_follow_the_calendar() {
        assert_eq!(
            civil_from_unix_seconds(1_700_000_000),
            (2023, 11, 14, 22, 13, 20)
        );
        // A leap day.
        assert_eq!(
            civil_from_unix_seconds(1_709_208_000),
            (2024, 2, 29, 12, 0, 0)
        );
        // The day after a leap day.
        assert_eq!(
            civil_from_unix_seconds(1_709_251_200),
            (2024, 3, 1, 0, 0, 0)
        );
        assert_eq!(civil_from_unix_seconds(-1), (1969, 12, 31, 23, 59, 59));
    }

    #[test]
    fn year_zero_has_a_leap_day_at_the_end_of_the_previous_era() {
        assert_eq!(civil_from_unix_seconds(-62_162_208_000), (0, 2, 28, 0, 0, 0));
        assert_eq!(civil_from_unix_seconds(-62_162_121_600), (0, 2, 29, 0, 0, 0));
        assert_eq!(civil_from_unix_seconds(-62_162_035_201), (0, 2, 29, 23, 59, 59));
        assert_eq!(civil_from_unix_seconds(-62_162_035_200), (0, 3, 1, 0, 0, 0));
    }

    #[test]
    fn a_leap_day_is_formatted_as_such() {
        // 2000 is a leap year (divisible by 400).
        assert_eq!(format_unix_date(951_782_400), "2000-02-29");
        assert_eq!(format_unix_date(951_782_400 + 86_399), "2000-02-29");
        assert_eq!(format_unix_date(951_782_400 + 86_400), "2000-03-01");
    }

    #[test]
    fn a_recent_date_and_the_day_boundaries_are_exact() {
        assert_eq!(format_unix_date(1_790_726_400), "2026-09-30");
        assert_eq!(format_unix_date(1_790_726_400 + 43_200), "2026-09-30");
        assert_eq!(format_unix_date(1_790_726_400 + 86_400), "2026-10-01");
        assert_eq!(format_unix_date(1_790_726_400 - 1), "2026-09-29");
    }

    #[test]
    fn days_on_a_year_boundary_do_not_spill_into_the_next_year() {
        // 1461 days after the epoch is 1974-01-01; the days around it sit on the
        // year-of-era rounding edge of the calendar arithmetic.
        assert_eq!(format_unix_date(1_460 * 86_400), "1973-12-31");
        assert_eq!(format_unix_date(1_461 * 86_400), "1974-01-01");
        assert_eq!(format_unix_date(11_016 * 86_400 - 1), "2000-02-28");
    }

    #[test]
    fn the_default_name_follows_the_base_and_rounds_to_whole_millimetres() {
        let today = 1_790_726_400;
        let pebble = RoughModel::new(
            RoughBase::Pebble {
                x_mm: 18.4,
                y_mm: 11.0,
                z_mm: 9.6,
            },
            Vec::new(),
        );
        assert_eq!(
            default_plan_name(&pebble, "Aquamarine", today),
            "Pebble 18x11x10 mm Aquamarine 2026-09-30"
        );
        let block = RoughModel::new(
            RoughBase::Block {
                x_mm: 20.0,
                y_mm: 12.4,
                z_mm: 8.0,
            },
            Vec::new(),
        );
        assert_eq!(
            default_plan_name(&block, "Quartz", today),
            "Block 20x12x8 mm Quartz 2026-09-30"
        );
        let cylinder = RoughModel::new(
            RoughBase::Cylinder {
                diameter_mm: 12.2,
                length_mm: 30.0,
                axis: Axis::Y,
            },
            Vec::new(),
        );
        assert_eq!(
            default_plan_name(&cylinder, "Quartz", today),
            "Cylinder \u{d8}12x30 mm Quartz 2026-09-30"
        );
    }

    #[test]
    fn export_names_lose_characters_a_file_system_rejects() {
        assert_eq!(
            export_file_name("Pebble 18x11x10 mm Aquamarine 2026-09-30"),
            "Pebble 18x11x10 mm Aquamarine 2026-09-30.psrd"
        );
        assert_eq!(
            export_file_name("a/b:c*d?\"e<f>g|h\\i"),
            "a_b_c_d__e_f_g_h_i.psrd"
        );
        assert_eq!(export_file_name("  ..  "), "rough-plan.psrd");
    }

    #[test]
    fn the_export_constants_agree() {
        assert_eq!(EXPORT_SUFFIX, format!(".{EXPORT_EXTENSION}"));
        assert!(export_file_name("anything").ends_with(EXPORT_SUFFIX));
    }

    #[test]
    fn windows_device_names_get_an_underscore_in_front() {
        assert_eq!(export_file_name("CON"), "_CON.psrd");
        assert_eq!(export_file_name("nul"), "_nul.psrd");
        assert_eq!(export_file_name("Com1"), "_Com1.psrd");
        assert_eq!(export_file_name("LPT9"), "_LPT9.psrd");
        assert_eq!(export_file_name("COM\u{b9}"), "_COM\u{b9}.psrd");
        assert_eq!(export_file_name("conin$"), "_conin$.psrd");
        // Windows reserves the device name whatever follows the first dot.
        assert_eq!(export_file_name("aux.backup"), "_aux.backup.psrd");
        // Not devices: COM0, COM10, a longer word, a name that only contains one.
        for plain in ["COM0", "COM10", "CONSOLE", "my CON", "LPT"] {
            assert_eq!(export_file_name(plain), format!("{plain}.psrd"));
        }
    }

    #[test]
    fn a_long_name_is_cut_to_120_characters_before_the_suffix() {
        let long = "x".repeat(300);
        assert_eq!(export_file_name(&long), format!("{}.psrd", "x".repeat(120)));
        // The cut never leaves a trailing space or dot (Windows drops them).
        let spaced = format!("{} tail", "y".repeat(119));
        assert_eq!(
            export_file_name(&spaced),
            format!("{}.psrd", "y".repeat(119))
        );
    }

    /// DT10-3: fails when trailing dots and blanks are trimmed one kind after the other, which
    /// left a trailing space, or when a device name pushes the stem past 120 characters.
    #[test]
    fn mixed_tails_and_long_device_names_stay_portable() {
        assert_eq!(export_file_name("a . ."), "a.psrd");
        assert_eq!(export_file_name("..hidden"), "hidden.psrd");
        let device = format!("CON.{}", "x".repeat(200));
        assert_eq!(
            export_file_name(&device),
            format!("_CON.{}.psrd", "x".repeat(115))
        );
    }

    #[test]
    fn free_names_count_on_and_stay_within_the_limit() {
        let long = "é".repeat(MAX_NAME_CHARS);
        let cut = format!("{} yyyy", "x".repeat(195));
        let rows: [(&str, Vec<&str>, String); 9] = [
            ("Aqua", vec![], "Aqua".to_owned()),
            ("Aqua", vec!["Aqua"], "Aqua (2)".to_owned()),
            ("Aqua", vec!["Aqua", "Aqua (2)"], "Aqua (3)".to_owned()),
            ("Aqua (2)", vec!["Aqua (2)"], "Aqua (3)".to_owned()),
            ("Aqua (x)", vec!["Aqua (x)"], "Aqua (x) (2)".to_owned()),
            (
                "Aqua (4294967295)",
                vec!["Aqua (4294967295)"],
                "Aqua (4294967295) (2)".to_owned(),
            ),
            ("Aqua (9)", vec!["Aqua (9)", "Aqua (10)"], "Aqua (11)".to_owned()),
            (
                long.as_str(),
                vec![long.as_str()],
                format!("{} (2)", "é".repeat(196)),
            ),
            (
                cut.as_str(),
                vec![cut.as_str()],
                format!("{} (2)", "x".repeat(195)),
            ),
        ];
        for (name, taken, expected) in rows {
            let free = unique_plan_name(name, |candidate| taken.contains(&candidate));
            assert_eq!(free, expected, "{name}");
            assert!(free.chars().count() <= MAX_NAME_CHARS, "{name}");
        }
    }

    #[test]
    fn a_stored_name_is_trimmed_and_capped_at_200_characters() {
        assert_eq!(clean_plan_name("  Aqua  "), "Aqua");
        let long = "n".repeat(250);
        assert_eq!(clean_plan_name(&long).chars().count(), MAX_NAME_CHARS);
    }
}
