//! How a live view splits the machine between the tracer and the display, and the leases that
//! keep the two stages from oversubscribing a single core.
//!
//! The split is a number the caller passes down: a stage that the live view caps takes its
//! thread count as an argument (`0` = the machine's count), and nothing here is remembered per
//! thread.

/// Reserve display capacity while the tracer is runnable. A single-core machine
/// serializes the two stages through the shared lease below instead of oversubscribing.
#[must_use]
pub fn partition() -> (usize, usize) {
    let total = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    partition_for(total)
}

fn partition_for(total: usize) -> (usize, usize) {
    let display = (total / 4).max(1);
    (total.saturating_sub(display).max(1), display)
}

static TRACE_STAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tracing and calibration use the same reserved CPU lane rather than spawning
/// a probe beside an already saturated tracer after a GPU decline.
pub fn trace_lease() -> std::sync::MutexGuard<'static, ()> {
    TRACE_STAGE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

static SINGLE_CORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// On one core, stages share one lease. On larger machines the fixed partition
/// allows display and tracing to overlap without exceeding available capacity.
pub fn single_core_lease() -> Option<std::sync::MutexGuard<'static, ()>> {
    (std::thread::available_parallelism().map_or(1, std::num::NonZero::get) == 1).then(|| {
        SINGLE_CORE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partitions_fit_available_capacity() {
        // One core: both stages get one thread and share the lease.
        assert_eq!(partition_for(1), (1, 1));
        for cores in 2..=256 {
            let (trace, display) = partition_for(cores);
            assert!(trace > 0 && display > 0);
            assert_eq!(trace + display, cores);
        }
    }
}
