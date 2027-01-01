//! Helpers for the job-execution tests: a test viewer that collects one request's events (in
//! order, under a deadline), and real CPU `join` workers. The fake workers are in
//! `fake_workers`.

use crate::{
    blocks::thread_start::spawn_named,
    join::{JoinTarget, WorkerSetup, join_once},
    test_support::{ServerFixture, server::tls_client},
};
use glam::Vec3;
use pleochroma_net::{
    SceneState,
    client::handshake_with_hello,
    handshake,
    messages::{
        ClientMessage, DisplayFrameHeader, Done, ErrorMsg, FinalImageHeader, RenderRequest,
        RequestIntent, StreamConfig, StreamEvent, TransferMode, Welcome,
    },
    radiance::PayloadDecoder,
};
use std::{
    net::{SocketAddr, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// A test viewer's TLS stream.
pub type ViewerStream = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

/// How long [`collect`] reads events before it gives the test up. The socket read timeout
/// restarts with every event, so without this a job that keeps sending `PROGRESS` and never ends
/// would hang the test binary instead of failing it.
pub const EVENT_DEADLINE: Duration = Duration::from_secs(120);

/// The end of a loop that reads a request's events: [`Deadline::check`] panics once it has
/// passed, so a stream that keeps heartbeating cannot hang a test. A test that has to prove the
/// panic builds one that does not depend on the clock ([`Deadline::after_checks`]).
pub struct Deadline {
    limit: Duration,
    expiry: Expiry,
}

enum Expiry {
    /// Passes at this instant.
    At(Instant),
    /// Passes once this many checks went by.
    Checks(u32),
}

impl Deadline {
    /// A deadline `limit` from now.
    #[must_use]
    pub fn within(limit: Duration) -> Self {
        Self {
            limit,
            expiry: Expiry::At(Instant::now() + limit),
        }
    }

    /// A deadline of [`EVENT_DEADLINE`] from now.
    #[must_use]
    pub fn standard() -> Self {
        Self::within(EVENT_DEADLINE)
    }

    /// A deadline that lets `checks` checks pass and fails the next one, whatever the clock says
    /// (`limit` is only named in the panic).
    #[must_use]
    pub const fn after_checks(limit: Duration, checks: u32) -> Self {
        Self {
            limit,
            expiry: Expiry::Checks(checks),
        }
    }

    /// Panics, with `detail` (what arrived so far), when the deadline has passed.
    pub fn check(&mut self, detail: impl FnOnce() -> String) {
        let passed = match &mut self.expiry {
            Expiry::At(at) => Instant::now() >= *at,
            Expiry::Checks(left) => left.checked_sub(1).is_none_or(|rest| {
                *left = rest;
                false
            }),
        };
        assert!(
            !passed,
            "the request did not end within {:?}: {}",
            self.limit,
            detail()
        );
    }
}

/// Reads the next event of `client` once `deadline` has been checked (`detail` names what arrived
/// so far, for the panic).
pub fn read_event(
    client: &mut ViewerStream,
    deadline: &mut Deadline,
    detail: impl FnOnce() -> String,
) -> (StreamEvent, Option<Vec<u8>>) {
    deadline.check(detail);
    pleochroma_net::messages::read_stream_event(client).unwrap()
}

/// A viewer handshake; panics if refused.
pub fn viewer(addr: SocketAddr, bundle_dir: &Path) -> (Welcome, ViewerStream) {
    let mut client = tls_client(addr, bundle_dir);
    let welcome = handshake_with_hello(&mut client, &handshake::local_hello()).unwrap();
    (welcome, client)
}

/// Sends `message` to the coordinator.
pub fn send(client: &mut ViewerStream, message: &ClientMessage) {
    pleochroma_net::messages::write_message(client, message).unwrap();
}

/// A `RenderRequest` message.
pub fn render(
    request_id: u32,
    scene: SceneState,
    (first_sample, samples): (u32, u32),
    transfer_mode: TransferMode,
    intent: RequestIntent,
) -> ClientMessage {
    ClientMessage::RenderRequest(Box::new(RenderRequest {
        request_id,
        scene,
        first_sample,
        samples,
        stream: StreamConfig {
            transfer_mode,
            cadence_ms: 100,
            preview: None,
        },
        intent,
    }))
}

/// The kinds of event a [`Transcript`] records, in the order they arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A `FRAME`.
    Frame,
    /// A `PROGRESS`.
    Progress,
    /// A `DISPLAY_FRAME`.
    DisplayFrame,
    /// A `FINAL_IMAGE`.
    FinalImage,
    /// The terminal `DONE`.
    Done,
    /// The terminal `ERROR`.
    Error,
}

/// Everything one request produced, up to and including its `DONE` or `ERROR`.
#[derive(Default)]
pub struct Transcript {
    /// The sum of every `FRAME` delta.
    pub sum: Vec<Vec3>,
    /// Samples the `FRAME`s declared.
    pub frame_samples: u32,
    /// `PROGRESS` events seen.
    pub progress: u32,
    /// The kind of every event the request produced, in order.
    pub order: Vec<Kind>,
    /// The last `DISPLAY_FRAME` and its payload.
    pub display: Option<(DisplayFrameHeader, Vec<u8>)>,
    /// `DISPLAY_FRAME`s seen.
    pub display_frames: u32,
    /// The `FINAL_IMAGE` and its payload.
    pub final_image: Option<(FinalImageHeader, Vec<u8>)>,
    /// `FINAL_IMAGE`s seen (a second one replaces the first in `final_image`, and is counted here).
    pub final_images: u32,
    /// The terminal `DONE`, if the request ended with one.
    pub done: Option<Done>,
    /// The terminal `ERROR`, if the request ended with one.
    pub error: Option<ErrorMsg>,
}

impl Transcript {
    /// What a picture request must have produced: `PROGRESS` first (any number), then exactly one
    /// `FINAL_IMAGE`, then `DONE`, and nothing after it. Fails the test otherwise.
    pub fn assert_final_image_sequence(&self) {
        assert_eq!(
            self.final_images, 1,
            "exactly one FINAL_IMAGE: {:?}",
            self.order
        );
        let [leading @ .., Kind::FinalImage, Kind::Done] = self.order.as_slice() else {
            panic!(
                "PROGRESS, one FINAL_IMAGE, DONE expected, got {:?}",
                self.order
            );
        };
        assert!(
            leading.iter().all(|kind| *kind == Kind::Progress),
            "only PROGRESS may precede the FINAL_IMAGE: {:?}",
            self.order
        );
    }
}

/// [`collect_within`] with the [`EVENT_DEADLINE`].
pub fn collect(
    client: &mut ViewerStream,
    size: (u32, u32),
    on_progress: impl FnMut(&mut ViewerStream, u32),
) -> Transcript {
    collect_within(client, size, EVENT_DEADLINE, on_progress)
}

/// Reads events for a `width x height` request until its `DONE` or an `ERROR`, for at most
/// `limit` (it panics with what arrived so far when the request does not end in time).
/// `on_progress` sees every `PROGRESS` sample count (e.g. to cancel mid-job).
pub fn collect_within(
    client: &mut ViewerStream,
    size: (u32, u32),
    limit: Duration,
    on_progress: impl FnMut(&mut ViewerStream, u32),
) -> Transcript {
    collect_until(client, size, Deadline::within(limit), on_progress)
}

/// [`collect_within`] with the deadline given, checked before every read (so a test can pass one
/// that does not depend on the clock).
pub fn collect_until(
    client: &mut ViewerStream,
    (width, height): (u32, u32),
    mut deadline: Deadline,
    mut on_progress: impl FnMut(&mut ViewerStream, u32),
) -> Transcript {
    let mut transcript = Transcript {
        sum: vec![Vec3::ZERO; width as usize * height as usize],
        ..Transcript::default()
    };
    let mut decoder = PayloadDecoder::new();
    loop {
        let (event, payload) = read_event(client, &mut deadline, || {
            format!(
                "{} frame samples, {} progress events, order {:?}",
                transcript.frame_samples, transcript.progress, transcript.order
            )
        });
        match event {
            StreamEvent::Frame(h) => {
                assert!(
                    transcript.final_image.is_none(),
                    "no FRAME after FINAL_IMAGE"
                );
                decoder
                    .decode_and_add(
                        h.encoding,
                        h.raw_len,
                        &payload.unwrap(),
                        width,
                        height,
                        &mut transcript.sum,
                    )
                    .unwrap();
                transcript.frame_samples += h.samples;
                transcript.order.push(Kind::Frame);
            }
            StreamEvent::Progress(p) => {
                transcript.progress += 1;
                transcript.order.push(Kind::Progress);
                on_progress(client, p.samples_done);
            }
            StreamEvent::DisplayFrame(h) => {
                transcript.display_frames += 1;
                transcript.order.push(Kind::DisplayFrame);
                transcript.display = Some((h, payload.unwrap()));
            }
            StreamEvent::FinalImage(h) => {
                transcript.final_images += 1;
                transcript.order.push(Kind::FinalImage);
                transcript.final_image = Some((h, payload.unwrap()));
            }
            StreamEvent::Done(done) => {
                transcript.order.push(Kind::Done);
                transcript.done = Some(done);
                return transcript;
            }
            StreamEvent::Error(error) => {
                transcript.order.push(Kind::Error);
                transcript.error = Some(error);
                return transcript;
            }
            _ => {}
        }
    }
}

/// Runs a real CPU `join` worker against `server`'s worker port on a background thread, with
/// (`cache`) or without an HDR asset cache; it serves until the coordinator goes away. Returns
/// its setup (to inspect the cache) and a flag that is raised when its connection has ended.
pub fn spawn_joined(
    server: &ServerFixture,
    bundle_dir: &Path,
    cache: bool,
) -> (Arc<WorkerSetup>, Arc<AtomicBool>) {
    spawn_observed(server, bundle_dir, cache, None)
}

/// As `spawn_joined`, with a receiver for requests and actual worker dispatches.
pub fn spawn_observed(
    server: &ServerFixture,
    bundle_dir: &Path,
    cache: bool,
    observer: Option<std::sync::mpsc::Sender<crate::test_support::trace::observed::Event>>,
) -> (Arc<WorkerSetup>, Arc<AtomicBool>) {
    let worker_addr = server.worker_addr.expect("a coordinator has a worker port");
    let target = JoinTarget::from_bundle(&worker_addr.to_string(), bundle_dir).unwrap();
    let setup = server.cpu_worker_with_cache(cache);
    let ended = Arc::new(AtomicBool::new(false));
    let (running, done) = (Arc::clone(&setup), Arc::clone(&ended));
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();
    spawn_named("test-joined-worker", move || {
        crate::test_support::trace::observed::install(observer);
        let _injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
        let _ = join_once(&target, &running);
        done.store(true, Ordering::SeqCst);
    })
    .expect("the joined worker thread starts");
    (setup, ended)
}

/// [`spawn_joined`] with an HDR asset cache; returns the flag raised when the connection ended.
pub fn spawn_worker(server: &ServerFixture, bundle_dir: &Path) -> Arc<AtomicBool> {
    spawn_joined(server, bundle_dir, true).1
}

/// Whether `a` and `b` agree to 1e-5 relative (plus a tiny absolute floor for values
/// near zero).
pub fn close(a: &[Vec3], b: &[Vec3]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            (x.to_array().iter().zip(y.to_array()))
                .all(|(p, q)| (p - q).abs() <= 1e-5f32.mul_add(p.abs().max(q.abs()), 1e-7))
        })
}

mod deadline_tests {
    use super::{Deadline, TransferMode, collect_until, read_event, render, send, viewer};
    use crate::{
        coordinator::tests::{
            fake_workers::{Serving, spawn_serving_worker},
            fixtures::{bundles, coordinator},
        },
        test_support::{WAIT, scene, server::wait_for},
    };
    use pleochroma_net::messages::{RequestIntent, StreamEvent};
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::Arc,
        time::Duration,
    };

    /// The text of the panic `outcome` ended in.
    fn panic_text<T>(outcome: std::thread::Result<T>) -> String {
        let Err(payload) = outcome else {
            panic!("the deadline must end the read in a panic");
        };
        payload
            .downcast_ref::<String>()
            .cloned()
            .expect("a formatted panic message")
    }

    /// A deadline of two checks lets two pass and fails the third with the limit and the detail
    /// in the message; a deadline that is already over fails the first.
    ///
    /// Fails when `check` stops counting, or leaves out the limit or what arrived so far.
    #[test]
    fn a_deadline_fails_its_first_check_after_the_allowed_ones() {
        let mut counted = Deadline::after_checks(Duration::from_secs(1), 2);
        counted.check(String::new);
        counted.check(String::new);
        let message = panic_text(catch_unwind(AssertUnwindSafe(|| {
            counted.check(|| "three frames".to_owned());
        })));
        assert!(message.contains("within 1s"), "{message}");
        assert!(message.contains("three frames"), "{message}");

        let mut over = Deadline::within(Duration::ZERO);
        let message = panic_text(catch_unwind(AssertUnwindSafe(|| {
            over.check(String::new);
        })));
        assert!(message.contains("within 0ns"), "{message}");
    }

    /// The loop of a single-reply request (a live pass) that skips what is not its
    /// reply stops at the deadline too: [`read_event`] checks before every read.
    ///
    /// Fails when `read_event` reads without checking: the loop then reads the request to its
    /// end and returns instead of panicking.
    #[test]
    fn a_loop_that_skips_events_panics_at_the_event_deadline() {
        let handle = coordinator("support-skip-loop");
        let (viewer_bundle, worker_bundle) = bundles(&handle);
        let registry = Arc::clone(handle.registry.as_ref().unwrap());
        spawn_serving_worker(
            (handle.worker_addr.unwrap(), &worker_bundle),
            Serving::plain(),
        );
        assert!(wait_for(WAIT, || registry.capacity().workers == 1));
        let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
        send(
            &mut client,
            &render(
                1,
                scene(8, 6),
                (0, 40),
                TransferMode::FinalOnly,
                RequestIntent::Batch,
            ),
        );
        let mut deadline = Deadline::after_checks(Duration::from_secs(5), 1);
        let mut seen = 0_u32;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            loop {
                let (event, _) =
                    read_event(&mut client, &mut deadline, || format!("{seen} events"));
                seen += 1;
                if matches!(event, StreamEvent::Done(_) | StreamEvent::Error(_)) {
                    return;
                }
            }
        }));
        let message = panic_text(outcome);
        assert!(message.contains("did not end within 5s"), "{message}");
    }

    /// A request whose stream keeps delivering events but passes the deadline panics at once,
    /// with the deadline and what arrived so far in the message, instead of reading on until the
    /// socket timeout (which restarts with every event) or the end of the job.
    ///
    /// Fails when the loop is not bounded by the deadline: it then reads the whole request to its
    /// `DONE` and returns a transcript instead of panicking.
    #[test]
    fn a_stalled_stream_panics_at_the_event_deadline() {
        let handle = coordinator("support-deadline");
        let (viewer_bundle, worker_bundle) = bundles(&handle);
        let registry = Arc::clone(handle.registry.as_ref().unwrap());
        spawn_serving_worker(
            (handle.worker_addr.unwrap(), &worker_bundle),
            Serving::plain(),
        );
        assert!(wait_for(WAIT, || registry.capacity().workers == 1));
        let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
        send(
            &mut client,
            &render(
                1,
                scene(8, 6),
                (0, 40),
                TransferMode::FinalOnly,
                RequestIntent::Batch,
            ),
        );
        // The deadline passes after the first event was read.
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            collect_until(
                &mut client,
                (8, 6),
                Deadline::after_checks(Duration::from_secs(5), 1),
                |_, _| {},
            )
        }));
        let message = panic_text(outcome);
        assert!(
            message.contains("did not end within 5s"),
            "the deadline is named: {message}"
        );
        assert!(
            !message.contains("order []"),
            "what arrived so far is named: {message}"
        );
    }
}
