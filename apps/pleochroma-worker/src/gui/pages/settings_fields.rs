//! The rules of the Settings page's typed fields, taken from the settings model so the page, the
//! file check and the remote administrator all agree: the port ranges, the name, and the size of
//! a small picture in whole millions of pixel samples.

use crate::settings::{
    CoordinatorSettings,
    model::{MAX_BASE_PORT, MIN_PORT},
};
use pleochroma_net::admin::validate;

/// Pixel samples in one million: the true million (10^6) the page's " million" unit says, so the
/// default of 64 000 000 reads "64 million".
pub(super) const MEGA: u64 = 1_000_000;

/// A port as typed, for a listener whose highest allowed number is `max`: empty is `None`,
/// otherwise a number from [`MIN_PORT`] to `max`. The words name the same range the check uses.
fn parse_port_up_to(text: &str, max: u16) -> Result<Option<u16>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    text.parse::<u16>()
        .ok()
        .filter(|p| (MIN_PORT..=max).contains(p))
        .map(Some)
        .ok_or_else(|| format!("A port is a number from {MIN_PORT} to {max}, such as 7878."))
}

/// An override port as typed: empty clears it, otherwise [`MIN_PORT`] to 65535.
pub(super) fn parse_port(text: &str) -> Result<Option<u16>, String> {
    parse_port_up_to(text, u16::MAX)
}

/// The base port as typed: [`MIN_PORT`] to [`MAX_BASE_PORT`] (three more ports follow it), and
/// it cannot be empty.
pub(super) fn parse_base_port(text: &str) -> Result<u16, String> {
    parse_port_up_to(text, MAX_BASE_PORT)?
        .ok_or_else(|| "Enter a port number, such as 7878.".to_owned())
}

/// What the name field's text asks for.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum NameChange {
    /// Nothing to save.
    Keep,
    /// Go back to the computer's own name.
    UseComputerName,
    /// Save this name.
    Set(String),
}

/// The change the name field asks for. The field shows the computer's name while none is set,
/// so leaving it alone sets nothing, and an empty text means "use the computer's name".
pub(super) fn name_change(text: &str, current: &CoordinatorSettings) -> NameChange {
    let text = text.trim();
    if text.is_empty() {
        return if current.name.is_empty() {
            NameChange::Keep
        } else {
            NameChange::UseComputerName
        };
    }
    if current.name.is_empty() && text == current.display_name() {
        NameChange::Keep
    } else {
        NameChange::Set(text.to_owned())
    }
}

/// The small-picture size as the stepper shows it: whole [`MEGA`]s, rounded to the nearest
/// (never cut down), inside the range the model accepts. A value in the settings file that is
/// not a whole million shows rounded.
pub(super) fn megapixels_shown(pixels: u64) -> i32 {
    let (lo, hi) = validate::WHOLE_IMAGE_PIXELS;
    let pixels = pixels.clamp(lo, hi);
    let shown = (pixels / MEGA + u64::from(pixels % MEGA >= MEGA / 2)).clamp(1, hi / MEGA);
    i32::try_from(shown).unwrap_or(i32::MAX)
}

/// What a step of the size field writes: `None` when `stepped` is what the field already shows
/// for `saved` (an untouched field, or a value that only rounds to it), so the saved value is
/// never rewritten as its rounded self; otherwise the whole millions chosen.
pub(super) fn megapixels_to_write(saved: u64, stepped: u32) -> Option<u64> {
    (i64::from(stepped) != i64::from(megapixels_shown(saved))).then(|| u64::from(stepped) * MEGA)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The base port stops at 65532 as the model does, and the words name that range.
    #[test]
    fn the_base_port_range_is_the_models_range() {
        assert_eq!(parse_base_port("1024"), Ok(1024));
        assert_eq!(parse_base_port("65532"), Ok(MAX_BASE_PORT));
        let refused = parse_base_port("65533").unwrap_err();
        assert!(refused.contains("1024 to 65532"), "{refused}");
        assert!(parse_base_port("1023").is_err());
        assert!(parse_base_port("").is_err());
        let at = |port| CoordinatorSettings {
            port,
            ..CoordinatorSettings::default()
        };
        assert!(at(MAX_BASE_PORT).validate().is_ok());
        assert!(at(MAX_BASE_PORT + 1).validate().is_err());
    }

    /// An override port may use the whole range up to 65535, or be cleared.
    #[test]
    fn an_override_port_reaches_65535_and_clears_when_empty() {
        assert_eq!(parse_port(""), Ok(None));
        assert_eq!(parse_port("65535"), Ok(Some(65535)));
        assert!(parse_port("65536").is_err());
        assert!(parse_port("1023").unwrap_err().contains("1024 to 65535"));
    }

    /// An empty name text goes back to the computer's name; an unchanged shown name
    /// saves nothing.
    #[test]
    fn an_empty_name_means_the_computers_name() {
        let mut current = CoordinatorSettings::default();
        assert_eq!(name_change("  ", &current), NameChange::Keep);
        assert_eq!(
            name_change(&current.display_name(), &current),
            NameChange::Keep
        );
        assert_eq!(
            name_change(" Studio ", &current),
            NameChange::Set("Studio".to_owned())
        );
        current.name = "Studio".to_owned();
        assert_eq!(name_change("", &current), NameChange::UseComputerName);
    }

    /// The blank name the window sends to go back to the computer's name passes the
    /// check a remote administrator's request passes (`pleochroma_net::admin::validate`) and the
    /// model's own, and clears the saved name. Fails if either side refuses a blank name again.
    #[test]
    fn the_blank_name_of_the_window_is_accepted_by_the_wire_check_and_the_model() {
        let blank = crate::control::backend::SettingsPatch {
            display_name: Some(String::new()),
            ..crate::control::backend::SettingsPatch::default()
        };
        assert_eq!(validate::patch(&blank), Ok(()));
        let named = CoordinatorSettings {
            name: "Studio".to_owned(),
            ..CoordinatorSettings::default()
        };
        assert_eq!(named.with_patch(&blank).expect("accepted").name, "");
    }

    /// The small-picture size is in true millions, rounded to the nearest, never cut
    /// down, and kept inside the model's range; the default 64 000 000 reads "64 million",
    /// 2 500 000 reads 3 and 2 499 999 reads 2, and a size above the old stepper top is not
    /// pulled down.
    #[test]
    fn the_small_picture_size_is_in_true_millions_and_rounded() {
        assert_eq!(MEGA, 1_000_000);
        assert_eq!(
            megapixels_shown(crate::cli::DEFAULT_WHOLE_IMAGE_PIXEL_SAMPLES),
            64
        );
        assert_eq!(megapixels_shown(2_500_000), 3);
        assert_eq!(megapixels_shown(2_499_999), 2);
        assert_eq!(megapixels_shown(0), 1);
        assert_eq!(megapixels_shown(5000 * MEGA), 5000);
        assert_eq!(
            megapixels_shown(u64::MAX),
            i32::try_from(validate::WHOLE_IMAGE_PIXELS.1 / MEGA).unwrap()
        );
    }

    /// An untouched field writes nothing back, and a value that is not a whole million
    /// is not rewritten by a step that leaves the shown number as it is.
    #[test]
    fn an_untouched_size_field_writes_nothing_back() {
        let saved = 2_500_000;
        assert_eq!(
            megapixels_to_write(saved, 3),
            None,
            "3 is what 2 500 000 shows"
        );
        assert_eq!(megapixels_to_write(saved, 4), Some(4_000_000));
        assert_eq!(megapixels_to_write(64_000_000, 64), None);
        assert_eq!(megapixels_to_write(64_000_000, 80), Some(80_000_000));
    }

    /// The `lo` and `hi` of the stepper that sets `key` in the Slint source.
    fn stepper_range(source: &str, key: &str) -> (u64, u64) {
        let line = source
            .lines()
            .find(|line| line.contains(&format!("set-int(\"{key}\"")))
            .unwrap_or_else(|| panic!("no stepper for {key}"));
        let number = |name: &str| -> u64 {
            let at = line
                .find(name)
                .unwrap_or_else(|| panic!("{key}: no {name}"));
            line[at + name.len()..]
                .trim_start()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|digits| digits.parse().ok())
                .unwrap_or_else(|| panic!("{key}: {name} is not a number"))
        };
        (number("lo:"), number("hi:"))
    }

    /// Every stepper of the Settings page spans the range the model accepts, so a value
    /// set by a remote administrator or in the file is not pulled down by one click.
    #[test]
    fn the_steppers_span_the_models_ranges() {
        let source = include_str!("../../../ui/pages/settings_sections.slint");
        let wide = |(lo, hi): (u32, u32)| (u64::from(lo), u64::from(hi));
        let steppers = [
            ("job_memory", wide(validate::JOB_MEMORY_MIB)),
            ("whole_seconds", wide(validate::WHOLE_IMAGE_SECONDS)),
            (
                "whole_megapixels",
                (
                    validate::WHOLE_IMAGE_PIXELS.0.div_ceil(MEGA),
                    validate::WHOLE_IMAGE_PIXELS.1 / MEGA,
                ),
            ),
            ("jobs_per_device", wide(validate::JOBS_PER_DEVICE)),
            ("cpu_threads", wide(validate::CPU_THREADS)),
            ("retention_days", wide(validate::JOB_RETENTION_DAYS)),
            ("cache_mib", wide(validate::CACHE_SIZE_MIB)),
        ];
        for (key, expected) in steppers {
            assert_eq!(stepper_range(source, key), expected, "{key}");
        }
    }
}
