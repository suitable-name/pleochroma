//! Text and timing rules shared by the harness waits.

use std::time::Duration;

/// Wording for a condition that never became true within the limit.
#[must_use]
pub fn not_reached(what: &str, timeout: Duration) -> String {
    format!("{what}: not reached within {} ms", timeout.as_millis())
}

/// Wording for a condition that became false during the wait.
#[must_use]
pub fn no_longer(what: &str, after: Duration) -> String {
    format!("{what}: no longer true after {} ms", after.as_millis())
}

/// Checks before the first step and after each step until the deadline.
///
/// # Errors
///
/// The first observed failure, with its elapsed time.
pub fn stays_while(
    what: &str,
    real_time: Duration,
    elapsed: &mut dyn FnMut() -> Duration,
    step: &mut dyn FnMut(),
    condition: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    loop {
        let held = condition();
        let after = elapsed();
        if !held {
            return Err(no_longer(what, after));
        }
        if after >= real_time {
            return Ok(());
        }
        step();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn stays_while_looks_until_the_time_is_over() {
        for (limit, false_at, expected_steps, expected_looks, expected) in [
            (30, None, 3, 4, Ok(())),
            (30, Some(3), 2, 3, Err("w: no longer true after 20 ms")),
            (30, Some(1), 0, 1, Err("w: no longer true after 0 ms")),
            (0, None, 0, 1, Ok(())),
        ] {
            let steps = Cell::new(0);
            let mut looks = 0;
            let result = stays_while(
                "w",
                Duration::from_millis(limit),
                &mut || Duration::from_millis(steps.get() * 10),
                &mut || steps.set(steps.get() + 1),
                &mut || {
                    looks += 1;
                    Some(looks) != false_at
                },
            );
            assert_eq!(result, expected.map_err(str::to_owned));
            assert_eq!((steps.get(), looks), (expected_steps, expected_looks));
        }
        assert_eq!(not_reached("the list", Duration::from_secs(2)), "the list: not reached within 2000 ms");
        assert_eq!(no_longer("the list", Duration::from_millis(20)), "the list: no longer true after 20 ms");
        assert_eq!(
            not_reached("Undo brings the override back", Duration::from_secs(30)),
            "Undo brings the override back: not reached within 30000 ms",
        );
    }
}
