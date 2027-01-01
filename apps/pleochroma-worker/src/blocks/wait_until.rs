//! Waiting, within a bound, for something to become free.

use super::clock::Clock;
use std::time::Duration;

/// How often a wait looks again.
pub const LOOK_EVERY: Duration = Duration::from_millis(100);

/// Looks until `free` says yes or `limit` has passed: `free` is asked, then `sleep` runs
/// between two looks. True when `free` said yes.
pub fn wait_until_free(
    clock: &dyn Clock,
    sleep: &dyn Fn(Duration),
    limit: Duration,
    free: &dyn Fn() -> bool,
) -> bool {
    let deadline = clock.now() + limit;
    loop {
        if free() {
            return true;
        }
        if clock.now() >= deadline {
            return false;
        }
        sleep(LOOK_EVERY);
    }
}
