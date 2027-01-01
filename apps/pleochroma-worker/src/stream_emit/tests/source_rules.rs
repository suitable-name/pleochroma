//! Rules about the docs and the tests of the stream emitter that no behaviour test sees.

use crate::test_support::source::prose;

/// The doc comment lines directly above the item that starts with `item`.
fn doc_above(source: &str, item: &str) -> String {
    let at = source.find(item).expect("the item is declared");
    let mut lines: Vec<&str> = source[..at]
        .lines()
        .rev()
        .take_while(|line| line.starts_with("///"))
        .collect();
    lines.reverse();
    prose(&lines.join("\n"))
}

/// Each of the two final-payload functions has the doc that describes it.
#[test]
fn the_final_payload_docs_sit_on_their_own_functions() {
    let emit = include_str!("../emitter/emit.rs");
    let payload = doc_above(emit, "fn emit_final_payload<");
    let display = doc_above(emit, "fn emit_final_display<");
    assert!(
        payload.starts_with("The last payload of a finished request"),
        "{payload}"
    );
    assert!(
        display.starts_with("The final `DISPLAY_FRAME`"),
        "{display}"
    );
}

/// The tracer doc states the cancel latency of CPU sub-batches, one row.
#[test]
fn the_tracer_doc_states_the_cpu_cancel_latency() {
    let doc = prose(include_str!("../tracer.rs"));
    assert!(doc.contains("the latency is one row (CPU) or one chunk (GPU), not a whole sub-batch"));
}

/// The `heartbeat_bound` doc names where the bound is computed.
#[test]
fn the_heartbeat_bound_doc_names_where_it_is_computed() {
    let doc = prose(include_str!("../emitter/wind_down.rs"));
    assert!(doc.contains("computed by `LoopState` each time it starts a wind-down"));
    assert!(!doc.contains("computed once by `run_stream`"));
}

/// Both docs state the `setsockopt` rate the 20 ms poll window gives.
#[test]
fn both_docs_state_the_poll_rate_of_the_loop() {
    let window = "const EMITTER_POLL: Duration = Duration::from_millis(20);";
    assert!(include_str!("../emitter/mod.rs").contains(window));
    let cache = prose(include_str!("../mod.rs"));
    let polling = prose(include_str!("../emitter/polling.rs"));
    assert!(cache.contains("~50 setsockopt syscalls/s"));
    assert!(polling.contains("~50 times/s"));
}

/// A split function says what it does, not which length lint asked for it.
#[test]
fn no_split_comment_cites_the_length_lint() {
    for source in [
        include_str!("../emitter/emit.rs"),
        include_str!("../emitter/mod.rs"),
        include_str!("../tracer.rs"),
    ] {
        let lower = source.to_lowercase();
        assert!(!lower.contains("clippy") && !lower.contains("too_many_lines"));
    }
}

/// The timing-sensitive tests inject their measurements and block on events
/// instead of sleeping. Fails when one of the four files sleeps or times itself again.
#[test]
fn the_timing_tests_inject_time_instead_of_sleeping() {
    let adaptive = include_str!("adaptive_link.rs");
    let liveness = include_str!("liveness.rs");
    let stall = include_str!("stall.rs");
    let display = include_str!("../emitter/display.rs");
    assert!(adaptive.contains("link.record_write(") && !adaptive.contains("sleep("));
    assert!(!liveness.contains("sleep("));
    assert!(stall.contains("StepClock::") && !stall.contains("elapsed <"));
    assert!(display.contains(".wait(") && !display.contains("sleep("));
}

/// The tick tests configure no full-scale preview under `FinalOnly`, which
/// validation refuses.
#[test]
fn no_tick_test_pins_a_refused_configuration() {
    let ticks = prose(include_str!("emit_tick.rs"));
    let small = "stream_config_with_preview_at(TransferMode::FinalOnly, 2, 2)";
    assert!(ticks.contains(small));
    assert!(!ticks.contains("TransferMode::FinalOnly, scene.width"));
}

/// The sizing tests hold no timed loop that copies the sizing code.
#[test]
fn the_sizing_tests_hold_no_timed_repro_loop() {
    let sizing = include_str!("batch_sizing.rs");
    assert!(!sizing.contains("#[ignore") && !sizing.contains("Instant::now"));
    assert!(sizing.contains("trace_range_seeded("));
}
