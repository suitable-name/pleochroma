use super::*;
use std::{cell::Cell, sync::mpsc};

#[derive(Debug, PartialEq, Eq)]
enum Work {
    Fast(u8),
    Full(u8),
    Cancelled,
}

const fn classify(work: Work) -> Request<Work> {
    match work {
        Work::Fast(_) => Request::Fast(work),
        Work::Full(_) => Request::Full(work),
        Work::Cancelled => Request::Cancelled,
    }
}

type Step = (u64, u64, Result<Work, RecvTimeoutError>);

fn scripted(
    capacity: usize,
    window_us: u64,
    steps: impl IntoIterator<Item = Step>,
) -> (Vec<Work>, VecDeque<Work>, CollectionTiming) {
    let clock = Cell::new(Instant::now());
    let mut pending = VecDeque::new();
    let mut steps = steps.into_iter();
    let (batch, timing) = collect_fast(
        Work::Fast(0),
        &mut pending,
        capacity,
        Duration::from_micros(window_us),
        || clock.get(),
        |timeout| {
            let (expected, duration, result) = steps.next().expect("unexpected queue read");
            assert_eq!(timeout, Duration::from_micros(expected));
            clock.set(clock.get() + Duration::from_micros(duration));
            result
        },
        classify,
    );
    assert!(steps.next().is_none(), "expected queue reads were skipped");
    (batch, pending, timing)
}

#[test]
fn coalesce_settings_parse_default_zero_custom_and_clamped_values() {
    for invalid in [None, Some("bad"), Some(""), Some("-5")] {
        assert_eq!(coalesce_micros(invalid), 250);
    }
    assert_eq!(coalesce_micros(Some("0")), 0);
    assert_eq!(coalesce_micros(Some(" 29 ")), 29);
    assert_eq!(coalesce_micros(Some("10001")), 10_000);
}

#[test]
fn zero_window_inspects_ready_burst_without_waiting() {
    let (batch, pending, timing) = scripted(
        4,
        0,
        [
            (0, 3, Ok(Work::Fast(1))),
            (0, 2, Ok(Work::Fast(2))),
            (0, 1, Err(RecvTimeoutError::Timeout)),
        ],
    );
    assert_eq!(batch, [Work::Fast(0), Work::Fast(1), Work::Fast(2)]);
    assert_eq!(pending, VecDeque::<Work>::new());
    assert_eq!(timing.elapsed, Duration::from_micros(6));
    assert_eq!(timing.waited, Duration::ZERO);
    assert_eq!(timing.overshoot, Duration::ZERO);
}

#[test]
fn custom_window_passes_remaining_budget_and_records_wake_up_overshoot() {
    let (batch, pending, timing) = scripted(
        8,
        coalesce_micros(Some("29")),
        [
            (0, 4, Ok(Work::Fast(1))),
            (0, 23, Err(RecvTimeoutError::Timeout)),
            (2, 10, Err(RecvTimeoutError::Timeout)),
        ],
    );
    assert_eq!(batch, [Work::Fast(0), Work::Fast(1)]);
    assert_eq!(pending, VecDeque::<Work>::new());
    assert_eq!(timing.elapsed, Duration::from_micros(37));
    assert_eq!(timing.waited, Duration::from_micros(10));
    assert_eq!(timing.overshoot, Duration::from_micros(8));
}

#[test]
fn default_window_resumes_on_arrivals_and_parks_live_full_before_later_fast() {
    let (batch, pending, timing) = scripted(
        8,
        coalesce_micros(None),
        [
            (0, 0, Err(RecvTimeoutError::Timeout)),
            (250, 11, Ok(Work::Fast(1))),
            (0, 2, Ok(Work::Cancelled)),
            (0, 0, Err(RecvTimeoutError::Timeout)),
            (237, 9, Ok(Work::Full(2))),
        ],
    );
    assert_eq!(batch, [Work::Fast(0), Work::Fast(1)]);
    assert_eq!(pending, VecDeque::from([Work::Full(2)]));
    assert_eq!(timing.elapsed, Duration::from_micros(22));
    assert_eq!(timing.waited, Duration::from_micros(20));
    assert_eq!(timing.overshoot, Duration::ZERO);
}

#[test]
fn capacity_caps_both_ready_batch_and_cancelled_inspections() {
    let (batch, _, timing) = scripted(1, coalesce_micros(None), []);
    assert_eq!(batch, [Work::Fast(0)]);
    assert_eq!(timing.waited, Duration::ZERO);
    let (batch, _, _) = scripted(2, coalesce_micros(None), [(0, 0, Ok(Work::Fast(1)))]);
    assert_eq!(batch, [Work::Fast(0), Work::Fast(1)]);
    let (batch, _, timing) = scripted(
        2,
        coalesce_micros(None),
        [(0, 0, Ok(Work::Cancelled)), (0, 0, Ok(Work::Cancelled))],
    );
    assert_eq!(batch, [Work::Fast(0)]);
    assert_eq!(timing.waited, Duration::ZERO);
}

#[test]
fn disconnected_queue_does_not_wait_with_budget_remaining() {
    let (batch, _, timing) = scripted(
        8,
        coalesce_micros(None),
        [(0, 0, Err(RecvTimeoutError::Disconnected))],
    );
    assert_eq!(batch, [Work::Fast(0)]);
    assert_eq!(timing.waited, Duration::ZERO);
}

#[test]
fn real_channel_reports_elapsed_against_window() {
    for window_us in [
        coalesce_micros(Some("0")),
        coalesce_micros(None),
        coalesce_micros(Some("29")),
    ] {
        let (sender, receiver) = mpsc::sync_channel(2);
        let mut pending = VecDeque::new();
        let (batch, timing) = collect_fast(
            Work::Fast(0),
            &mut pending,
            4,
            Duration::from_micros(window_us),
            Instant::now,
            |timeout| receive(&receiver, timeout),
            classify,
        );
        drop(sender);
        eprintln!(
            "Fast lone request: target {window_us} µs, collection {:?}, timed receive {:?}, overshoot {:?}",
            timing.elapsed, timing.waited, timing.overshoot,
        );
        assert_eq!(batch, [Work::Fast(0)]);
        assert_eq!(pending, VecDeque::<Work>::new());
        assert!(timing.elapsed >= timing.waited);
        assert!(timing.waited >= timing.overshoot);
        if window_us == 0 {
            assert!(timing.waited.is_zero());
        }
    }
}

#[test]
fn real_queue_stops_at_full_and_preserves_later_fast() {
    let (sender, receiver) = mpsc::sync_channel(4);
    for work in [Work::Cancelled, Work::Fast(1), Work::Full(2), Work::Fast(3)] {
        sender.send(work).unwrap();
    }
    let mut pending = VecDeque::new();
    let (batch, timing) = collect_fast(
        Work::Fast(0),
        &mut pending,
        4,
        Duration::ZERO,
        Instant::now,
        |timeout| receive(&receiver, timeout),
        classify,
    );
    assert_eq!(batch, [Work::Fast(0), Work::Fast(1)]);
    assert_eq!(pending.pop_front(), Some(Work::Full(2)));
    assert_eq!(receiver.try_recv().unwrap(), Work::Fast(3));
    assert!(timing.waited.is_zero());
}

/// DOC-09: the README coalescing contract stays pinned to the collector window constants.
#[test]
fn readme_coalescing_contract_matches_the_collector_window() {
    const README: &str = include_str!("../../../../apps/pleochroma-trainer/README.md");
    assert_eq!(super::DEFAULT_COALESCE_MICROS, 250);
    assert_eq!(super::MAX_COALESCE_MICROS, 10_000);
    assert_eq!(super::coalesce_micros(None), super::DEFAULT_COALESCE_MICROS);
    assert_eq!(super::coalesce_micros(Some("0")), 0);
    assert_eq!(
        super::coalesce_micros(Some("10001")),
        super::MAX_COALESCE_MICROS
    );

    let readme = README.split_whitespace().collect::<Vec<_>>().join(" ");
    let summary =
        "`PLEOCHROMA_AI_OPTICS_COALESCE_US` (default 250 µs, `0` disables the timed wait)";
    let documented_summary = readme
        .split_once("`PLEOCHROMA_AI_OPTICS_COALESCE_US` (default ")
        .and_then(|(_, rest)| rest.split_once(" µs, `0` disables the timed wait)"))
        .expect("README summary states the default coalescing window");
    assert_eq!(
        documented_summary
            .0
            .parse::<u64>()
            .expect("documented default window"),
        super::DEFAULT_COALESCE_MICROS,
    );
    assert!(readme.contains(summary));

    let (before, after) = readme
        .split_once(" µs, capped at ")
        .expect("README states the default and capped coalescing window");
    let start = before
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1);
    let default_us: u64 = before[start..].parse().expect("documented default window");
    let end = after
        .find(|c: char| !(c.is_ascii_digit() || c == ','))
        .expect("documented window cap terminator");
    let cap_us: u64 = after[..end]
        .replace(',', "")
        .parse()
        .expect("documented capped window");
    assert_eq!(default_us, super::DEFAULT_COALESCE_MICROS);
    assert_eq!(cap_us, super::MAX_COALESCE_MICROS);
    for sentence in [
        "sets the wait window after a Fast batch starts (default 250 µs, capped at 10,000 µs).",
        "With `0`, the worker drains ready requests without waiting.",
        "With a positive window, it waits for an arrival only when the queue is empty, using the remaining budget.",
        "A live Full request ends collection and runs after the current batch and before later queue entries.",
        "Cancelled requests count toward the inspection limit, which is the effective Fast capacity.",
        "Host scheduling can extend collection past the target.",
        "Optical diagnostics report the configured window and cumulative wall time for collection, timed receives and receive overruns.",
    ] {
        assert!(
            readme.contains(sentence),
            "README is missing the coalescing contract: {sentence}"
        );
    }
}
