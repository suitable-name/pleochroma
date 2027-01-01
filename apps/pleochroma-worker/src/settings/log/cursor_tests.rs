//! The log's sequence numbers and the cursor a subscription resumes from.
//!
//! These tests use a hub of their own, so no other test's lines (or the ring being filled by the
//! ring test) can change what they count.

use super::{Hub, LogCursor, LogLevel, LogLine, SUBSCRIBER_CAPACITY, publish, run_id};
use std::sync::mpsc;

fn line(text: &str, level: LogLevel) -> LogLine {
    LogLine {
        run: 0,
        seq: 0,
        time: 1,
        level,
        target: "t".to_owned(),
        message: text.to_owned(),
    }
}

fn texts(lines: &[LogLine]) -> Vec<&str> {
    lines.iter().map(|l| l.message.as_str()).collect()
}

fn filled(count: usize) -> Hub {
    let mut hub = Hub::new();
    for i in 0..count {
        hub.take_in(line(&format!("line {i}"), LogLevel::Info));
    }
    hub
}

/// Every line of a run is numbered one more than the line before, and carries the run's id.
#[test]
fn lines_are_numbered_in_order_with_the_id_of_the_run() {
    let mut hub = filled(0);
    let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
    hub.subscribers.push(tx);
    for text in ["a", "b", "c"] {
        hub.take_in(line(text, LogLevel::Info));
    }
    let held = hub.backlog(LogLevel::Trace, 10, None);
    assert_eq!(held.iter().map(|l| l.seq).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(held.iter().all(|l| l.run == run_id()));
    assert_ne!(run_id(), 0, "0 is never a run id");
    let sent: Vec<LogLine> = rx.try_iter().collect();
    assert_eq!(sent, held, "a receiver sees the same numbers as the ring");
    let bytes = postcard::to_allocvec(&held[2]).unwrap();
    assert_eq!(
        postcard::from_bytes::<LogLine>(&bytes).unwrap(),
        held[2],
        "the run and the number survive the wire"
    );
}

/// The numbers belong to the process, not to the ring: a line the ring dropped does not give
/// its number to another.
#[test]
fn a_number_is_never_used_twice_when_the_ring_drops_lines() {
    let mut hub = filled(super::RING_CAPACITY + 5);
    let all = hub.backlog(LogLevel::Trace, usize::MAX, None);
    assert_eq!(all.len(), super::RING_CAPACITY);
    assert_eq!(all.first().map(|l| l.seq), Some(6));
    hub.take_in(line("next", LogLevel::Info));
    let newest = hub.backlog(LogLevel::Trace, 1, None);
    let expected = u64::try_from(super::RING_CAPACITY).unwrap() + 6;
    assert_eq!(newest[0].seq, expected);
}

/// A second subscription with the last sequence it holds gets each line once, never again
/// (the backlog must not be sent again at every reconnect).
#[test]
fn a_second_subscription_with_the_last_sequence_gets_no_line_twice() {
    let mut hub = filled(5);
    let first = hub.backlog(LogLevel::Trace, 200, None);
    assert_eq!(first.len(), 5);
    let cursor = first.last().map(LogLine::cursor).unwrap();

    hub.take_in(line("after one", LogLevel::Info));
    hub.take_in(line("after two", LogLevel::Info));
    let second = hub.backlog(LogLevel::Trace, 200, Some(cursor));
    assert_eq!(texts(&second), ["after one", "after two"]);
    assert!(
        second.iter().all(|l| first.iter().all(|f| f.seq != l.seq)),
        "no line is in both"
    );

    let newest = second.last().map(LogLine::cursor).unwrap();
    assert_eq!(
        hub.backlog(LogLevel::Trace, 200, Some(newest)),
        [] as [LogLine; 0],
        "a reader that holds the newest line gets nothing"
    );
}

/// The cursor of another run means the coordinator restarted: the numbers began again, so the
/// reader gets the whole backlog and starts over.
#[test]
fn a_cursor_of_another_run_gets_the_whole_backlog() {
    let hub = filled(4);
    let stale = LogCursor {
        run: run_id().wrapping_add(1),
        seq: 1_000_000,
    };
    let got = hub.backlog(LogLevel::Trace, 200, Some(stale));
    assert_eq!(got.len(), 4);
    // Even a number that is "in the future" of this run does not hide anything.
    assert_eq!(got.first().map(|l| l.seq), Some(1));
}

/// The level filter and the limit still apply after a cursor: the newest lines that pass.
#[test]
fn the_level_and_the_limit_apply_after_the_cursor() {
    let mut hub = filled(2);
    let cursor = hub
        .backlog(LogLevel::Trace, 10, None)
        .last()
        .map(LogLine::cursor)
        .unwrap();
    hub.take_in(line("debug", LogLevel::Debug));
    hub.take_in(line("warn 1", LogLevel::Warn));
    hub.take_in(line("info", LogLevel::Info));
    hub.take_in(line("warn 2", LogLevel::Warn));
    let got = hub.backlog(LogLevel::Warn, 10, Some(cursor));
    assert_eq!(texts(&got), ["warn 1", "warn 2"]);
    let newest = hub.backlog(LogLevel::Info, 2, Some(cursor));
    assert_eq!(texts(&newest), ["info", "warn 2"]);
}

/// The process-wide ring numbers what the tracing layer logs, growing for every line.
#[test]
fn lines_published_to_the_process_ring_grow_in_sequence() {
    let rx = super::subscribe();
    for i in 0..3 {
        publish(line(&format!("s4l-seq-test-{i}"), LogLevel::Info));
    }
    let mine: Vec<LogLine> = rx
        .try_iter()
        .filter(|l| l.message.starts_with("s4l-seq-test-"))
        .collect();
    assert_eq!(mine.len(), 3);
    assert!(mine.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(mine.iter().all(|l| l.run == run_id() && l.seq > 0));
}
