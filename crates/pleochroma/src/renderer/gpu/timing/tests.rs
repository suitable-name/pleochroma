use super::*;

fn at(base: Instant, ms: u64) -> Instant {
    base + Duration::from_millis(ms)
}

#[test]
fn slot_counts_match_their_enums() {
    assert_eq!(SLOTS, 16);
    assert_eq!(TURN_SLOTS, 4);
    assert_eq!(PASS_SLOTS, 2);
}

#[test]
fn a_disabled_mark_reads_no_clock_and_records_nothing() {
    // The test environment does not set PLEOCHROMA_GPU_TIMING.
    if enabled() {
        return;
    }
    let mut mark = Mark::now();
    assert!(mark.instant().is_none());
    mark.lap(Slot::PollWait);
    assert_eq!(take_chunk_slots(), [0; SLOTS]);
    assert!(take_dispatch(None, 0, 1, 1).is_none());
    assert!(begin_pass().is_none());
    assert!(end_pass(None, true).is_none());
}

#[test]
fn idle_is_startup_for_the_first_chunk_and_the_gap_to_the_last_completion_after() {
    let base = Instant::now();
    let mut state = State::EMPTY;
    state.pass_began = Some(base);
    let slots = [0; SLOTS];

    // First chunk submitted 7 ms after the request began, done at 30 ms.
    let (idle, wall) = state.record_chunk(
        &slots,
        (100, 100),
        (at(base, 7), at(base, 30)),
        Duration::from_millis(25),
    );
    assert_eq!((idle, wall), (7_000_000, 23_000_000));
    assert_eq!(state.startup_ns, 7_000_000);
    assert_eq!(state.pass.idle_ns, 0);

    // Second chunk queued while the first still ran: no idle.
    let (idle, _) = state.record_chunk(
        &slots,
        (100, 100),
        (at(base, 10), at(base, 55)),
        Duration::from_millis(45),
    );
    assert_eq!(idle, 0);

    // Third chunk submitted 12 ms after the second completed (a turn boundary): idle.
    let (idle, _) = state.record_chunk(
        &slots,
        (60, 60),
        (at(base, 67), at(base, 80)),
        Duration::from_millis(13),
    );
    assert_eq!(idle, 12_000_000);
    assert_eq!(state.pass.idle_ns, 12_000_000);
    assert_eq!(state.pass.chunks, 3);
    assert_eq!(state.pass.pixels, 260);
    assert_eq!(state.chunk_pixels, vec![100, 100, 60]);
    assert_eq!(state.last_done, Some(at(base, 80)));
}

#[test]
fn summary_derives_the_decision_percentages() {
    let base = Instant::now();
    let mut state = State::EMPTY;
    state.pass_began = Some(base);
    let mut slots = [0; SLOTS];
    slots[Slot::TransportBind as usize] = 1_000_000;
    slots[Slot::TransportEncode as usize] = 2_000_000;
    slots[Slot::TransportSubmit as usize] = 3_000_000;
    slots[Slot::DispatchTotal as usize] = 8_000_000;
    state.record_chunk(
        &slots,
        (10, 10),
        (at(base, 1), at(base, 101)),
        Duration::from_millis(100),
    );
    state.turns = 1;
    state.turn_wall_ns = 110_000_000;
    state.pass.turn_ns[TurnSlot::SceneUpload as usize] = 1_000_000;
    state.pass.turn_ns[TurnSlot::TailDrain as usize] = 10_000_000;

    let summary = state.summarise(Duration::from_millis(200), true);
    assert!(summary.completed);
    assert_eq!(summary.chunks, 1);
    assert!((summary.bind_group_ms - 1.0).abs() < 1e-9);
    assert!((summary.encode_ms - 2.0).abs() < 1e-9);
    assert!((summary.submit_ms - 3.0).abs() < 1e-9);
    assert!((summary.p24_bind_encode_submit_pct_of_chunk_wall - 6.0).abs() < 1e-9);
    assert!((summary.p24_bind_encode_submit_pct_of_wall - 3.0).abs() < 1e-9);
    assert!((summary.p24_dispatch_cpu_pct_of_wall - 4.0).abs() < 1e-9);
    assert!((summary.h04_upload_plus_tail_pct_of_turn_wall - 10.0).abs() < 1e-9);
    assert!((summary.startup_gap_ms - 1.0).abs() < 1e-9);
}

/// A request owns its counters. A second request that begins
/// while the first is running (one static state reset by `begin_pass` would do both) neither wipes nor
/// joins the first's counters: each summary holds its own chunks only, and `end_pass` hands
/// each request its own summary (no global hand-off slot).
#[test]
fn overlapping_passes_each_report_their_own_events_only() {
    let first = new_pass();
    let chunk = |pass: &PassTiming, pixels: usize| ChunkTiming {
        pass: Some(pass.clone()),
        slots: [0; SLOTS],
        chunk_index: 0,
        pixels,
        tuples: pixels,
    };
    let first_chunk = chunk(&first, 100);
    // The second request begins while the first one still has a chunk in flight.
    let second = new_pass();
    let second_chunk = chunk(&second, 40);
    let drained = Instant::now();
    finish_chunk(Some(&first_chunk), drained, Some(drained), None);
    finish_chunk(Some(&second_chunk), drained, Some(drained), None);
    finish_chunk(Some(&first_chunk), drained, Some(drained), None);

    let wall = Duration::from_millis(1);
    let of_first = first.lock().summarise(wall, true);
    let of_second = second.lock().summarise(wall, true);
    assert_eq!(
        (of_first.chunks, of_first.chunk_pixels),
        (2, vec![100, 100])
    );
    assert_eq!((of_second.chunks, of_second.chunk_pixels), (1, vec![40]));
    assert_eq!((of_first.tuples, of_second.tuples), (200, 40));
    // The summary each request ends with is its own, whichever ends first.
    let ended_second = end_pass(Some(&second), true).expect("the second request's summary");
    let ended_first = end_pass(Some(&first), false).expect("the first request's summary");
    assert_eq!((ended_first.chunks, ended_first.completed), (2, false));
    assert_eq!((ended_second.chunks, ended_second.completed), (1, true));
}

#[test]
fn percentages_of_nothing_are_zero() {
    assert!(pct(1.0, 0.0).abs() < f64::EPSILON);
    assert!((pct(1.0, 4.0) - 25.0).abs() < 1e-12);
}
