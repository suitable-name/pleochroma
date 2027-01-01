//! Tests of the check's latched stop flag.

use super::{super::stop::LatchedStop, *};
use std::{cell::Cell, sync::Arc};

/// How many times a completed check of `inputs` reads its stop flag when it never reads `true`.
fn reads_of_an_unstopped_check(inputs: &CheckInputs<'_>) -> usize {
    let reads = Cell::new(0usize);
    let counted = || {
        reads.set(reads.get() + 1);
        false
    };
    let completed = run_check(inputs, None, &counted);
    assert!(completed.is_some(), "an unstopped check completes");
    reads.get()
}

#[test]
fn the_latch_stays_set_once_the_flag_was_seen() {
    let reads = Cell::new(0usize);
    let inner = || {
        reads.set(reads.get() + 1);
        reads.get() == 2
    };
    let latch = LatchedStop::new(&inner);
    assert!(!latch.stopped());
    assert!(latch.stopped());
    assert!(latch.stopped());
    assert!(latch.stopped());
    assert_eq!(
        reads.get(),
        2,
        "the caller's flag is not read again once it was seen set"
    );
}

/// Runs a check whose flag reads `true` on its `k`-th read only. Returns whether the check was
/// abandoned and whether it read its flag that often.
fn stopped_on_read(
    inputs: &CheckInputs<'_>,
    cached: Option<Arc<AnalysisResult>>,
    k: usize,
) -> (bool, bool) {
    let seen = Cell::new(0usize);
    let stop_on_the_k_th_read = || {
        seen.set(seen.get() + 1);
        seen.get() == k
    };
    let result = run_check(inputs, cached, &stop_on_the_k_th_read);
    (result.is_none(), seen.get() >= k)
}

/// A check that changes no angle and reuses the analysis reads its flag a fixed number of
/// times, so a stop on every read can be asked for, the last one included.
#[test]
fn a_stop_on_any_read_up_to_the_last_one_abandons_the_check() {
    let design = brilliant();
    let target = resolved(&selection_named("Diamond"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    };
    let (cached, _) = run_check(&inputs, None, &|| false).expect("an unstopped check completes");
    let reads = Cell::new(0usize);
    let counted = || {
        reads.set(reads.get() + 1);
        false
    };
    assert!(run_check(&inputs, Some(Arc::clone(&cached)), &counted).is_some());
    let reads = reads.get();
    assert!(
        reads >= 4,
        "the check reads its stop flag several times: {reads}"
    );
    for k in 1..=reads {
        assert_eq!(
            stopped_on_read(&inputs, Some(Arc::clone(&cached)), k),
            (true, true),
            "a stop on read {k} of {reads} abandons the check"
        );
    }
}

/// A projection shares its probes with helper threads as the machine has them free, and only
/// the check's own thread reads the flag, so the number of reads differs between runs. A run
/// is abandoned exactly when it came to read the stop.
#[test]
fn a_stop_seen_once_abandons_the_check_even_when_the_flag_falls_back() {
    let design = brilliant();
    let target = resolved(&selection_named("Sapphire"));
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
    };
    let reads = reads_of_an_unstopped_check(&inputs);
    assert!(
        reads >= 4,
        "the check reads its stop flag several times: {reads}"
    );
    for k in [1, 2, reads / 4, reads / 2, 3 * reads / 4, reads] {
        let (abandoned, read) = stopped_on_read(&inputs, None, k);
        assert_eq!(
            abandoned, read,
            "a stop on read {k} of {reads} abandons the check"
        );
        // The first two reads come before any solve, so every run makes them.
        assert!(read || k > 2, "read {k} of {reads} was never made");
    }
}
