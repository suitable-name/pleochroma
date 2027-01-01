//! The clocks of a connection: the silence deadlines, the wait for a cancel's answer and the
//! next look.

use super::*;

// ---- `check_liveness`: the socket-free liveness decision behind `run_connection`'s idle
// arm. `RemoteStream` is a concrete TLS stream that tests cannot replace, so the decision
// is tested on its own.

#[test]
fn check_liveness_is_a_no_op_when_nothing_is_current() {
    let mut current: Option<CurrentRequest> = None;
    let t0 = Instant::now();
    let later = t0 + Duration::from_millis(500);
    assert!(!check_liveness(
        &mut current,
        t0,
        later,
        Duration::from_millis(10)
    ));
    assert!(current.is_none());
}

#[test]
fn check_liveness_is_a_no_op_before_the_deadline() {
    let (cur, updates) = current_request(4, 1, 1);
    let mut current = Some(cur);
    // `last_event` is "now" -- nowhere near the deadline yet.
    let t0 = Instant::now();
    assert!(!check_liveness(
        &mut current,
        t0,
        t0,
        Duration::from_secs(30)
    ));
    assert!(current.is_some());
    assert!(
        updates.lock().unwrap().is_empty(),
        "no update reaches the UI"
    );
}

/// The scenario [`super::LIVENESS_TIMEOUT`] exists to catch: a worker that accepted a
/// request and then never sends another byte, so every poll stays quiet. The limit is strict,
/// and a request whose clock keeps restarting never reaches it.
#[test]
fn check_liveness_fails_a_request_only_after_its_deadline() {
    let timeout = Duration::from_secs(20);
    let t0 = Instant::now();
    let (cur, updates) = current_request(5, 1, 1);
    let mut current = Some(cur);

    assert!(!check_liveness(&mut current, t0, t0 + timeout, timeout));
    assert!(current.is_some());
    assert!(updates.lock().unwrap().is_empty());

    let past = t0 + timeout + Duration::from_millis(1);
    assert!(check_liveness(&mut current, t0, past, timeout));
    assert!(
        current.is_none(),
        "a timed-out request must be dropped so the next dispatch reconnects"
    );
    assert!(matches!(
        &updates.lock().unwrap()[..],
        [RemoteUpdate::Failed { request_id: 5, message, .. }] if message.contains("silent for 20s")
    ));

    let (cur, updates) = current_request(6, 1, 1);
    let mut current = Some(cur);
    for n in 1..=5_u64 {
        let event = t0 + Duration::from_secs(n * 60);
        assert!(!check_liveness(&mut current, event, event, timeout));
    }
    // A clock behind the last event is no silence.
    assert!(!check_liveness(&mut current, past, t0, timeout));
    assert!(current.is_some());
    assert!(updates.lock().unwrap().is_empty());

    let mut none: Option<CurrentRequest> = None;
    let hour = t0 + Duration::from_secs(3600);
    assert!(!check_liveness(&mut none, t0, hour, timeout));
}

// ---- `liveness_deadline`: which of `FIRST_EVENT_TIMEOUT` and `liveness_timeout` applies to
// the current idle wait.

#[test]
fn liveness_deadline_grants_the_first_event_grace_before_any_event_has_arrived() {
    let liveness_timeout = Duration::from_secs(8);
    assert_eq!(
        liveness_deadline(false, liveness_timeout),
        FIRST_EVENT_TIMEOUT,
        "the wait for a request's very first event must use the longer grace, not the \
         steady-state deadline"
    );
}

#[test]
fn liveness_deadline_switches_to_the_tighter_steady_state_timeout_once_seen() {
    let liveness_timeout = Duration::from_millis(123); // an arbitrary, distinctive value
    assert_eq!(
        liveness_deadline(true, liveness_timeout),
        liveness_timeout,
        "once a request has produced at least one event, every wait after it must use \
         the caller's own (heartbeat-derived) liveness_timeout, not the first-event grace"
    );
}

#[test]
fn first_event_timeout_is_strictly_longer_than_liveness_timeout() {
    // The whole point of the two-tier deadline: a worker's first tick (calibration,
    // warm-up, a coarse cadence at a high resolution) is allowed to take longer than
    // every steady-state heartbeat interval after it.
    assert!(FIRST_EVENT_TIMEOUT > LIVENESS_TIMEOUT);
}

// ---- `cancel_ack_overdue`: the pure decision that bounds a one-shot connection after
// CANCEL, so a coordinator that keeps heartbeating without honouring it cannot park the
// thread forever. Instants are constructed, never slept for.

#[test]
fn cancel_ack_overdue_is_false_when_no_cancel_was_sent() {
    let now = Instant::now();
    assert!(!cancel_ack_overdue(None, now, Duration::from_secs(10)));
}

#[test]
fn cancel_ack_overdue_is_false_inside_the_window() {
    let sent = Instant::now();
    let now = sent + Duration::from_secs(9);
    assert!(!cancel_ack_overdue(
        Some(sent),
        now,
        Duration::from_secs(10)
    ));
    // Exactly at the bound is still inside it: the comparison is strict.
    let at_bound = sent + Duration::from_secs(10);
    assert!(!cancel_ack_overdue(
        Some(sent),
        at_bound,
        Duration::from_secs(10)
    ));
}

#[test]
fn cancel_ack_overdue_is_true_past_the_window() {
    let sent = Instant::now();
    let now = sent + Duration::from_secs(11);
    assert!(cancel_ack_overdue(Some(sent), now, Duration::from_secs(10)));
}

#[test]
fn cancel_ack_timeout_is_ten_seconds() {
    assert_eq!(CANCEL_ACK_TIMEOUT, Duration::from_secs(10));
}

#[test]
fn the_next_look_is_the_earliest_of_the_three_clocks() {
    let t0 = Instant::now();
    let secs = Duration::from_secs;
    let cases = [
        (secs(8), None, None, secs(8)),
        (secs(30), Some(t0 + secs(1)), None, secs(11)),
        (secs(8), Some(t0 + secs(1)), None, secs(8)),
        (secs(8), None, Some(t0 + secs(5)), secs(5)),
    ];
    for (silence, cancel, reading, expected) in cases {
        assert_eq!(next_look(t0, silence, cancel, reading), t0 + expected);
    }
}

#[test]
fn check_liveness_ignores_a_long_busy_phase_that_ends_with_a_fresh_event() {
    let (cur, updates) = current_request(8, 1, 1);
    let mut current = Some(cur);
    let timeout = Duration::from_millis(20);

    // `last_event` is five seconds old, as after a long stretch without reading the socket.
    let stale_last_event = Instant::now();
    let now = stale_last_event + Duration::from_secs(5);

    // A real event resets `last_event` before the check runs, so a fresh timestamp is
    // what decides here and the stale gap before it has no effect.
    assert!(!check_liveness(&mut current, now, now, timeout));
    assert!(
        current.is_some(),
        "an event arriving right after a long busy phase must never be treated as the \
         worker having gone silent"
    );
    assert!(
        updates.lock().unwrap().is_empty(),
        "no update reaches the UI"
    );

    // With no event since then, the stale timestamp trips the deadline: real silence.
    assert!(check_liveness(&mut current, stale_last_event, now, timeout));
    assert!(current.is_none());
}
