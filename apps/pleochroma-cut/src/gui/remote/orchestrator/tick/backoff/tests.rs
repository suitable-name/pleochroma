use super::*;

/// A permanently blocked dispatch is retried with a growing delay a
/// bounded number of times, then stops; it never retries on every tick forever.
#[test]
fn a_permanently_blocked_dispatch_backs_off_then_stops() {
    let start = Instant::now();
    let cause = (7, 1);
    let mut backoff = DispatchBackoff::default();
    let mut now = start;
    let mut delays = Vec::new();
    loop {
        assert!(
            backoff.ready(cause, now),
            "an attempt is allowed when the delay passed"
        );
        match backoff.record_failure(cause, now) {
            BackoffStep::Retry => {
                assert!(
                    !backoff.ready(cause, now),
                    "not again on the very next tick"
                );
                let wait = backoff.retry_at.expect("a retry time").duration_since(now);
                delays.push(wait);
                now += wait;
            }
            BackoffStep::Stop => break,
        }
    }
    assert_eq!(delays.len(), (MAX_ATTEMPTS - 1) as usize);
    assert!(
        delays.windows(2).all(|pair| pair[1] == pair[0] * 2),
        "{delays:?}"
    );
    assert_eq!(delays[0], BASE_DELAY);
    assert!(
        !backoff.ready(cause, now + Duration::from_secs(3600)),
        "stopped until the cause changes, however long it takes"
    );
}

/// A new scene generation or endpoint revision starts afresh, and a
/// started dispatch clears the count.
#[test]
fn a_changed_cause_or_a_started_dispatch_resets_the_backoff() {
    let now = Instant::now();
    let mut backoff = DispatchBackoff::default();
    for _ in 0..MAX_ATTEMPTS {
        backoff.record_failure((1, 1), now);
    }
    assert!(!backoff.ready((1, 1), now));
    assert!(backoff.ready((2, 1), now), "another scene generation");
    assert!(backoff.ready((1, 2), now), "another endpoint revision");
    assert_eq!(backoff.record_failure((2, 1), now), BackoffStep::Retry);
    backoff.clear();
    assert!(backoff.ready((2, 1), now));
}
