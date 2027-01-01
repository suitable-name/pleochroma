//! When a scenario may look at the design it has just changed.

/// Whether the solved depths are those of the design as it is now: no solve runs, and the
/// generation of the depths is the design's own.
#[must_use]
pub fn solved(solving: bool, depths_of: Option<u64>, live: Option<u64>) -> bool {
    !solving && live.is_some() && depths_of == live
}

/// Whether the checks describe that design too: they gave a level, are not stale and not busy.
#[must_use]
pub const fn checked(solved: bool, level: i32, stale: bool, busy: bool) -> bool {
    solved && level >= 0 && !stale && !busy
}

/// Why `now` is not the angle `before` made larger by `step` degrees; `None` when it is.
///
/// Only the sizes of the two angles are compared.
#[must_use]
pub fn step_problem(before: &str, now: &str, step: f64) -> Option<String> {
    let read = |text: &str| {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("the angle reads {text:?}, not a number"))
    };
    match (read(before), read(now)) {
        (Err(why), _) | (_, Err(why)) => Some(why),
        (Ok(old), Ok(new)) => (((new.abs() - old.abs()) - step).abs() >= 1e-6)
            .then(|| format!("the angle went from {before:?} to {now:?}, expected a step of {step}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{checked, solved, step_problem};

    #[test]
    fn depths_of_an_older_design_are_not_solved() {
        for (solving, depths_of, live, expected) in [
            (false, Some(7), Some(7), true),
            (true, Some(7), Some(7), false),
            (false, Some(6), Some(7), false),
            (false, None, Some(7), false),
            (false, Some(7), None, false),
            (false, None, None, false),
        ] {
            assert_eq!(solved(solving, depths_of, live), expected, "{solving} {depths_of:?} {live:?}");
        }
    }

    #[test]
    fn only_fresh_checks_count() {
        for (is_solved, level, stale, busy, expected) in [
            (true, 0, false, false, true),
            (true, 3, false, false, true),
            (false, 0, false, false, false),
            (true, -1, false, false, false),
            (true, 0, true, false, false),
            (true, 0, false, true, false),
        ] {
            assert_eq!(
                checked(is_solved, level, stale, busy),
                expected,
                "{is_solved} {level} {stale} {busy}"
            );
        }
    }

    #[test]
    fn only_one_step_of_the_asked_size_counts() {
        for (before, now) in [
            ("41.00", "41.10"),
            ("-41.00", "-41.10"),
            ("34.123", "34.223"),
            (" 41.00 ", "41.10"),
        ] {
            assert_eq!(step_problem(before, now, 0.1), None, "{before} {now}");
        }
        for (before, now) in [
            ("41.00", "41.20"),
            ("41.00", "41.00"),
            ("41.00", "40.90"),
            ("41.04", "41.10"),
        ] {
            let expected =
                format!("the angle went from {before:?} to {now:?}, expected a step of 0.1");
            assert_eq!(step_problem(before, now, 0.1), Some(expected));
        }
        for (before, now, text) in [
            ("41.00", "", ""),
            ("=P1-2", "41.10", "=P1-2"),
            ("41.00", "NaN", "NaN"),
        ] {
            let expected = format!("the angle reads {text:?}, not a number");
            assert_eq!(step_problem(before, now, 0.1), Some(expected));
        }
    }
}
