//! Tests for stream-timeout classification and the heartbeat backstop.
//!
//! [`poll_for_client_message`] treats `WriteZero` as a timeout, through the net crate's one
//! predicate (`pleochroma_net::framing::is_read_timeout`).
//! `run_stream_with` takes any producer (see `tests/stall.rs`), but the heartbeat of the wind-down
//! wait is easiest to observe on its own: these tests drive [`wait_for_tracer_to_stop`] directly
//! with a plain `Write` and an injectable bound. No test here sleeps or reads a clock: the wait
//! ends when the writer (the stand-in for a tracer that stops) says so.

use super::fixtures::{decode_events, heartbeat_test_request, shared_state, tiny_scene};
use crate::stream_emit::{
    TimeoutCache, TimeoutRead,
    emitter::{
        ClientPoll, EmitterAccum, emit_tick, poll_for_client_message, wait_for_tracer_to_stop,
    },
    tracer::SharedState,
};
use pleochroma_net::messages::{StreamEvent, read_stream_event};
use std::{
    io::{ErrorKind, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

/// The worker keeps no timeout predicate of its own. The one kinds
/// list is `pleochroma_net::framing::is_read_timeout` (table-tested in the net crate), and the
/// worker's poll treats each of its kinds as "nothing pending" (the `poll_for_client_message`
/// tests below). Fails when a second `is_stream_timeout` comes back into `stream_emit`.
#[test]
fn the_worker_has_no_timeout_predicate_of_its_own() {
    let source = include_str!("../mod.rs");
    assert!(
        !source.contains(concat!("fn is_stream", "_timeout")),
        "stream_emit defines its own timeout predicate"
    );
}

/// A `Read + Write + TimeoutRead` double whose only read returns the scripted `io::Error`.
struct ErroringRead(ErrorKind);

impl std::io::Read for ErroringRead {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(self.0, "scripted"))
    }
}

impl Write for ErroringRead {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::blocks::deadline_stream::TimeoutWrite for ErroringRead {
    fn set_write_timeout(&mut self, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for ErroringRead {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A TLS stream can report a socket timeout as `WriteZero` on a read, because
/// `rustls::Stream::read` may need to flush outgoing bytes first. It must count as a
/// timeout, not as a fatal protocol error.
#[test]
fn poll_for_client_message_tolerates_a_write_zero_on_the_first_byte() {
    let mut stream = ErroringRead(ErrorKind::WriteZero);
    let mut timeouts = TimeoutCache::new();
    let result = poll_for_client_message(
        &mut stream,
        &crate::serve::ConnectionTimeouts::default().standing_replies(),
        1,
        Duration::from_millis(1),
        &mut timeouts,
    );
    assert!(matches!(result, Ok(ClientPoll::Pending)));
}

/// Counts the read timeouts set on it.
struct CountingTimeouts(Vec<Option<Duration>>);

impl TimeoutRead for CountingTimeouts {
    fn set_read_timeout(&mut self, duration: Option<Duration>) -> std::io::Result<()> {
        self.0.push(duration);
        Ok(())
    }
}

/// `TimeoutCache` is what keeps an idle connection's poll from setting its socket option on
/// every pass (about 50 times a second): a value equal to the last one applied is not set again,
/// and a different value is.
#[test]
fn a_repeated_timeout_is_applied_once() {
    let mut stream = CountingTimeouts(Vec::new());
    let mut cache = TimeoutCache::new();
    for _ in 0..50 {
        cache
            .apply(&mut stream, Some(Duration::from_millis(20)))
            .unwrap();
    }
    cache
        .apply(&mut stream, Some(Duration::from_secs(1)))
        .unwrap();
    assert_eq!(
        stream.0,
        vec![
            Some(Duration::from_millis(20)),
            Some(Duration::from_secs(1))
        ]
    );
}

/// The number of whole events written to `out` so far; a partly written one does not count.
fn whole_events(out: &[u8]) -> usize {
    let mut cursor = out;
    let mut count = 0;
    while !cursor.is_empty() && read_stream_event(&mut cursor).is_ok() {
        count += 1;
    }
    count
}

/// A writer that marks the producer `finished` once `limit` whole events have been written to it:
/// the stand-in for a tracer that stops after being waited on that many heartbeats.
struct StopAfter {
    state: Arc<Mutex<SharedState>>,
    limit: usize,
    out: Vec<u8>,
}

impl Write for StopAfter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.extend_from_slice(buf);
        if whole_events(&self.out) >= self.limit {
            crate::blocks::lock::lock(&self.state).finished = true;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Waits for a tracer that stops after `limit` heartbeats (heartbeat bound of 2 ms, so every pass
/// of the wait writes one), with `samples_done` samples and `rows` rows reported, and returns
/// what was written.
fn heartbeats(samples_done: u32, rows: u64, limit: usize) -> Vec<StreamEvent> {
    let scene = tiny_scene();
    let pixel_count = scene.width as usize * scene.height as usize;
    let state = Arc::new(Mutex::new(shared_state(pixel_count, samples_done)));
    let counter = Arc::clone(&state.lock().unwrap().rows_done);
    for _ in 0..rows {
        crate::render_core::row_progress::RowSink::row_done(&*counter);
    }
    let (_progress_tx, progress_rx) = std::sync::mpsc::channel::<()>();
    let mut out = StopAfter {
        state: Arc::clone(&state),
        limit,
        out: Vec::new(),
    };
    let mut last_emit = std::time::Instant::now();
    let mut emission_count: u32 = 0;

    wait_for_tracer_to_stop(
        &mut out,
        &heartbeat_test_request(),
        &state,
        &progress_rx,
        Duration::from_millis(2),
        &mut last_emit,
        &mut emission_count,
    );
    assert_eq!(
        usize::try_from(emission_count).unwrap(),
        decode_events(&out.out).len()
    );
    decode_events(&out.out)
}

/// A silent tracer must still get at least two `StreamEvent::Progress` heartbeats while it is
/// waited on twice. A long calibration probe, GPU sub-batch or wide-cadence cancellation
/// wind-down would otherwise go silent.
#[test]
fn wait_for_tracer_to_stop_heartbeats_at_least_twice_when_the_tracer_produces_nothing() {
    let events = heartbeats(0, 0, 2);
    let progress_count = events
        .iter()
        .filter(|e| matches!(e, StreamEvent::Progress(_)))
        .count();
    assert_eq!(progress_count, 2, "{events:?}");
}

/// Within `heartbeat_bound` no heartbeat is written, since recent progress already proves
/// liveness. The bound here is far longer than any wait of this test could take, and the
/// tracer stops at once, from another thread, in whatever order the two threads run.
#[test]
fn wait_for_tracer_to_stop_suppresses_the_heartbeat_within_the_interval() {
    let scene = tiny_scene();
    let pixel_count = scene.width as usize * scene.height as usize;
    let request = heartbeat_test_request();
    let state = Arc::new(Mutex::new(shared_state(pixel_count, 0)));
    let (progress_tx, progress_rx) = std::sync::mpsc::channel::<()>();
    let mut out = Vec::new();
    let mut last_emit = std::time::Instant::now();
    let mut emission_count: u32 = 0;

    let finisher = {
        let state = Arc::clone(&state);
        crate::blocks::thread_start::spawn_named("test-finish", move || {
            crate::blocks::lock::lock(&state).finished = true;
            let _ = progress_tx.send(());
        })
        .expect("the test thread starts")
    };

    wait_for_tracer_to_stop(
        &mut out,
        &request,
        &state,
        &progress_rx,
        Duration::from_secs(3600),
        &mut last_emit,
        &mut emission_count,
    );
    finisher.join().unwrap();

    assert!(
        out.is_empty(),
        "no heartbeat should have been written within the interval: {:?}",
        decode_events(&out)
    );
}

/// A heartbeat reports the `samples_done` current when it fires, never a stale value.
#[test]
fn wait_for_tracer_to_stop_heartbeat_carries_the_latest_samples_done() {
    let events = heartbeats(42, 0, 1);
    let last_progress = events.iter().rev().find_map(|e| match e {
        StreamEvent::Progress(p) => Some(p.samples_done),
        _ => None,
    });
    assert_eq!(
        last_progress,
        Some(42),
        "heartbeat must carry the current samples_done: {events:?}"
    );
}

/// A heartbeat carries the rows the tracer finished inside the sub-batch it is on, read from the
/// shared counter the tracer bumps, while `samples_done` stands still (nothing the
/// worker sent grew inside one long sub-batch).
#[test]
fn heartbeat_carries_the_rows_done_inside_a_sub_batch() {
    let beats: Vec<(u32, u64)> = heartbeats(1, 17, 2)
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Progress(p) => Some((p.samples_done, p.rows_done)),
            _ => None,
        })
        .collect();
    assert_eq!(beats, vec![(1, 17), (1, 17)], "the wind-down heartbeats");
}

/// Hold the real CPU collector after each row of a single sample. Every tick must
/// report that row before the tracer can publish its sample or finish the request.
#[test]
fn ticks_inside_the_first_sample_carry_a_growing_rows_done() {
    use crate::{
        assets::TrayPin,
        cli::ComputeMode,
        render_core::row_progress::OnRow,
        stream_emit::{
            sizing::{SubbatchSeeds, TARGET_SUBBATCH},
            tracer::{TracerJob, run_tracer},
        },
    };
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use std::sync::{atomic::AtomicBool, mpsc};

    let mut request = heartbeat_test_request();
    request.samples = 1;
    request.stream.preview = None;
    let job = TracerJob {
        scene: request.scene.clone(),
        first_sample: request.first_sample,
        samples: request.samples,
        threads: 2,
        compute_mode: ComputeMode::OnlyCpu,
        pin: Arc::new(TrayPin::new(None)),
        subbatch: TARGET_SUBBATCH,
        seeds: SubbatchSeeds::isolated(),
        hold_split: false,
    };
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(SharedState::new(pixels)));
    let observed = Arc::clone(&state);
    let mut emitter = EmitterAccum::new(pixels);
    let mut emission_count = 0;
    let (ticks, events) = mpsc::channel();
    let (progress, _wake) = mpsc::channel();
    // The request's own counter, which the tracer carries into every CPU pass, emits one
    // heartbeat after each row it counts.
    state.lock().unwrap().rows_done = Arc::new(OnRow::new(move || {
        assert!(!observed.lock().unwrap().finished);
        let mut out = Vec::new();
        emit_tick(
            &mut out,
            &request,
            &observed,
            &mut emitter,
            &mut emission_count,
        )
        .unwrap();
        ticks.send(out).unwrap();
    }));
    run_tracer(
        &job,
        &GpuBackend::disabled(),
        &state,
        &AtomicBool::new(false),
        &progress,
    );

    let guard = state.lock().unwrap();
    assert!(guard.finished && guard.failed.is_none() && !guard.panicked);
    assert_eq!(guard.samples_done, 1);
    drop(guard);
    let beats: Vec<_> = events
        .try_iter()
        .map(|bytes| {
            let events = decode_events(&bytes);
            let [StreamEvent::Progress(p)] = events.as_slice() else {
                panic!("expected one heartbeat, got {events:?}");
            };
            (p.samples_done, p.rows_done)
        })
        .collect();
    assert!(job.scene.height >= 2);
    assert_eq!(
        beats,
        (1..=u64::from(job.scene.height))
            .map(|row| (0, row))
            .collect::<Vec<_>>()
    );
}
