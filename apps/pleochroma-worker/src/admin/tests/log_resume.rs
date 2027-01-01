//! A log subscription that names the last line it holds gets no line twice,
//! over a real administration session.

use super::{Client, Fixture, admit, ask, read_push};
use crate::settings::log::ring_layer;
use pleochroma_net::{
    admin::{
        protocol::{AdminPush, AdminReply, AdminRequest},
        status::{LogCursor, LogLevel, LogLine},
    },
    messages::PeerRole,
};
use std::time::{Duration, Instant};
use tracing_subscriber::layer::SubscriberExt;

/// Logs `text` at info level into the process ring.
fn log_into_the_ring(text: &str) {
    let subscriber = tracing_subscriber::registry().with(ring_layer());
    tracing::subscriber::with_default(subscriber, || tracing::info!("{text}"));
}

/// Subscribes to the log at info level after `after`; every other push goes to `seen`.
fn subscribe(client: &mut Client, req_id: u64, after: Option<LogCursor>) {
    // The answer comes before the first push of the stream, so nothing is lost in `seen`.
    let mut seen = Vec::new();
    let answer = ask(
        client,
        &AdminRequest::Subscribe {
            req_id,
            status_ms: 1000,
            level: Some(LogLevel::Info),
            after,
        },
        &mut seen,
    );
    assert_eq!(answer, Ok(AdminReply::Done));
    assert!(seen.is_empty(), "no push comes before the answer: {seen:?}");
}

/// Every log line pushed up to and including the one that says `last` (ten seconds at most).
fn lines_until(client: &mut Client, last: &str) -> Vec<LogLine> {
    let mut lines = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(AdminPush::Log(line)) = read_push(client, Duration::from_millis(500)) {
            let done = line.message.contains(last);
            lines.push(line);
            if done {
                return lines;
            }
        }
    }
    panic!("the log line {last:?} did not arrive");
}

fn ours<'a>(lines: &'a [LogLine], marker: &str) -> Vec<&'a LogLine> {
    lines
        .iter()
        .filter(|line| line.message.contains(marker))
        .collect()
}

#[test]
fn a_resubscription_with_the_last_cursor_gets_no_line_twice() {
    const BEFORE: &str = "s4l-resume-before";
    const WHILE_AWAY: &str = "s4l-resume-while-away";
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);

    log_into_the_ring(BEFORE);
    let mut first = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    subscribe(&mut first, 1, None);
    let held = lines_until(&mut first, BEFORE);
    let mine = ours(&held, BEFORE);
    assert_eq!(mine.len(), 1, "the backlog has the line once");
    let cursor = held.last().map(LogLine::cursor).unwrap();
    drop(first);

    // The administrator is away; one more line is logged; it comes back with its cursor.
    log_into_the_ring(WHILE_AWAY);
    let mut second = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    subscribe(&mut second, 1, Some(cursor));
    let got = lines_until(&mut second, WHILE_AWAY);

    assert!(
        got.iter().all(|line| line.seq > cursor.seq),
        "a line it already held was sent again: {got:?}"
    );
    assert_eq!(ours(&got, BEFORE), Vec::<&LogLine>::new());
    assert_eq!(ours(&got, WHILE_AWAY).len(), 1, "the new line comes once");
}

#[test]
fn a_resubscription_with_the_cursor_of_another_run_gets_the_whole_backlog() {
    const MARKER: &str = "s4l-resume-other-run";
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    log_into_the_ring(MARKER);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let restarted = LogCursor {
        run: crate::settings::log::run_id().wrapping_add(1),
        seq: u64::MAX,
    };
    subscribe(&mut client, 1, Some(restarted));
    let got = lines_until(&mut client, MARKER);
    assert_eq!(
        ours(&got, MARKER).len(),
        1,
        "the numbers of another run say nothing about this one"
    );
    assert!(got.iter().all(|line| line.run != restarted.run));
}
