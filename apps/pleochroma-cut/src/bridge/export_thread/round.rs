//! Float-to-integer conversions for sample counts and sizes, without `as` casts.
//!
//! `as` between a float and an integer saturates and maps NaN to `0`. These helpers do the
//! same through [`Duration`], whose constructor rejects exactly the values `as` would clamp
//! (negative, NaN, too large), so every result is a documented clamp at a real bound.

use std::time::Duration;

/// `value` rounded to the nearest whole number (halves away from zero), as `u64`: `0` for a
/// NaN or a value below one half, `u64::MAX` for a value too large for it.
pub(super) fn rounded_u64(value: f64) -> u64 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    Duration::try_from_secs_f64(value.round()).map_or(u64::MAX, |whole| whole.as_secs())
}

/// [`rounded_u64`] as `u32`, `u32::MAX` for a value too large for it.
pub(super) fn rounded_u32(value: f64) -> u32 {
    u32::try_from(rounded_u64(value)).unwrap_or(u32::MAX)
}

/// `value` with its fraction cut off, as `u64`: `0` for a NaN or a negative value,
/// `u64::MAX` for a value too large for it.
pub(super) fn truncated_u64(value: f64) -> u64 {
    if value.is_nan() || value <= 0.0 {
        return 0;
    }
    // `Duration` rounds to whole nanoseconds, so 0.9999999999 would become one second;
    // the fraction is cut off first.
    Duration::try_from_secs_f64(value.floor()).map_or(u64::MAX, |whole| whole.as_secs())
}

/// [`truncated_u64`] as `u32`, `u32::MAX` for a value too large for it.
pub(super) fn truncated_u32(value: f64) -> u32 {
    u32::try_from(truncated_u64(value)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values a saturating `as` cast gives: a fraction rounds half away from zero,
    /// NaN and negatives are `0`, anything too large is the maximum.
    #[test]
    fn rounding_saturates_like_a_cast_at_every_bound() {
        let cases: [(f64, u32); 13] = [
            (0.0, 0),
            (-0.0, 0),
            (0.4, 0),
            (0.5, 1),
            (1.5, 2),
            (2.5, 3),
            (7.49, 7),
            (1000.0, 1000),
            (-3.0, 0),
            (f64::NAN, 0),
            (f64::INFINITY, u32::MAX),
            (f64::NEG_INFINITY, 0),
            (4_294_967_295.6, u32::MAX),
        ];
        for (value, expected) in cases {
            assert_eq!(rounded_u32(value), expected, "rounded_u32({value})");
            assert_eq!(
                rounded_u64(value).min(u64::from(u32::MAX)),
                u64::from(expected)
            );
        }
        assert_eq!(rounded_u64(1e30), u64::MAX);
        assert_eq!(rounded_u64(4_294_967_296.4), 4_294_967_296);
    }

    /// A value just below a whole number never rounds up through
    /// the `Duration` nanosecond precision.
    #[test]
    fn truncating_never_rounds_a_just_below_integer_value_up() {
        assert_eq!(truncated_u64(0.999_999_999_9), 0);
        assert_eq!(truncated_u64(1.999_999_999_9), 1);
        assert_eq!(truncated_u64(32_767.999_999_999_9), 32_767);
        assert_eq!(truncated_u64(3.0), 3);
    }

    #[test]
    fn truncating_saturates_like_a_cast_at_every_bound() {
        let cases: [(f64, u32); 6] = [
            (12.5, 12),
            (0.99, 0),
            (-1.0, 0),
            (f64::NAN, 0),
            (4_294_967_295.6, u32::MAX),
            (f64::INFINITY, u32::MAX),
        ];
        for (value, expected) in cases {
            assert_eq!(truncated_u32(value), expected, "truncated_u32({value})");
        }
    }

    #[test]
    fn truncating_cuts_the_fraction_and_saturates() {
        assert_eq!(truncated_u64(2.99), 2);
        assert_eq!(truncated_u64(0.99), 0);
        assert_eq!(truncated_u64(-1.0), 0);
        assert_eq!(truncated_u64(f64::NAN), 0);
        assert_eq!(truncated_u64(1e30), u64::MAX);
        assert_eq!(truncated_u64(f64::INFINITY), u64::MAX);
    }
}
