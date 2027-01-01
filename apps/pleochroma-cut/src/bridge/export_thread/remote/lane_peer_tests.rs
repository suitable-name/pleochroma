//! The remote lane against a scripted coordinator over real mutual TLS: what a broken or
//! refused request and an abandoned render cost.

use super::{
    FinalPictureOutcome, RemoteCapability, RemoteLaneJob, RemoteLaneOutcome, RemoteProgress,
    dispatch::{BatchEnd, run_remote_batch},
    run_final_image_request, run_remote_lane, scene_state_from_snapshot,
};
use crate::bridge::{
    export_thread::{
        batch::{LaneStop, LocalRate, SharedLanes},
        sample_cursor::SampleCursor,
        scene_snapshot::SceneSnapshot,
    },
    remote::{
        frame_accumulator::remote_accumulator,
        scripted_peer::{PeerStream, ScriptedPeer, done, frame, welcome_as},
    },
    render_thread::RenderContext,
};
use glam::Vec3;
use pleochroma::color::ColorSpace;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::{
    Backend, ClientMessage, ErrorMsg, StreamEvent, error_codes, read_control_message,
    write_stream_event,
};
use std::{
    collections::HashSet,
    io::Write as _,
    net::Shutdown,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

/// One request the peer has read. `connection` and the requests count from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    connection: usize,
    request_id: u32,
    first_sample: u32,
    samples: u32,
}

/// What the peer does with one request.
#[derive(Debug, Clone, Copy)]
enum Answer {
    Whole,
    FrameThenClose,
    Refuse(u32),
    UntilCancelled,
}

struct LanePeer {
    peer: ScriptedPeer,
    seen: Arc<Mutex<Vec<Seen>>>,
    cancels: Arc<AtomicUsize>,
}

impl LanePeer {
    /// A peer that renders on `backend` and answers request number `n` with `answer(n)`.
    fn start(backend: Backend, answer: impl Fn(usize) -> Answer + Send + Sync + 'static) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let cancels = Arc::new(AtomicUsize::new(0));
        let (noted, counted) = (Arc::clone(&seen), Arc::clone(&cancels));
        let peer = ScriptedPeer::start(
            move |hello| welcome_as(hello, backend.clone(), false),
            move |connection, stream| serve(connection, stream, (&noted, &counted), &answer),
        );
        Self {
            peer,
            seen,
            cancels,
        }
    }

    fn capability(&self, coordinator: bool) -> RemoteCapability {
        RemoteCapability {
            worker: self.peer.worker().clone(),
            max_pixels: 1 << 20,
            hdr: false,
            coordinator,
            zoning: false,
        }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn send(stream: &mut PeerStream, event: &StreamEvent, payload: Option<&[u8]>) {
    write_stream_event(&mut *stream, event, payload).expect("the event is written");
    stream.flush().expect("sent");
}

/// Reads the messages of one connection until the client hangs up.
fn serve(
    connection: usize,
    stream: &mut PeerStream,
    (seen, cancels): (&Mutex<Vec<Seen>>, &AtomicUsize),
    answer: &dyn Fn(usize) -> Answer,
) {
    while let Ok(message) = read_control_message::<_, ClientMessage>(stream) {
        let (request_id, first_sample, samples) = match &message {
            ClientMessage::RenderRequest(request) => {
                (request.request_id, request.first_sample, request.samples)
            }
            ClientMessage::FinalImageRequest(request) => {
                (request.request_id, request.first_sample, request.samples)
            }
            _ => continue,
        };
        let number = {
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.push(Seen {
                connection,
                request_id,
                first_sample,
                samples,
            });
            seen.len() - 1
        };
        match (answer(number), message) {
            (Answer::UntilCancelled, _) => {
                while let Ok(next) = read_control_message::<_, ClientMessage>(stream) {
                    if matches!(next, ClientMessage::Cancel(_)) {
                        cancels.fetch_add(1, Ordering::SeqCst);
                        send(stream, &done(request_id, 0, true), None);
                        break;
                    }
                }
            }
            (Answer::Whole, ClientMessage::RenderRequest(request)) => {
                let (event, bytes) = frame(&request);
                send(stream, &event, Some(&bytes));
                send(stream, &done(request_id, samples, false), None);
            }
            (Answer::FrameThenClose, ClientMessage::RenderRequest(request)) => {
                let (event, bytes) = frame(&request);
                send(stream, &event, Some(&bytes));
                stream
                    .sock
                    .shutdown(Shutdown::Both)
                    .expect("the socket closes");
                return;
            }
            (
                Answer::Refuse(code),
                ClientMessage::RenderRequest(_) | ClientMessage::FinalImageRequest(_),
            ) => {
                let refusal = StreamEvent::Error(ErrorMsg {
                    code,
                    message: "no".into(),
                    request_id: Some(request_id),
                });
                send(stream, &refusal, None);
            }
            _ => send(stream, &done(request_id, 0, true), None),
        }
    }
}

/// The remote lane over `lanes` for the 8 x 8 picture of the default scene.
fn drive(
    peer: &LanePeer,
    (coordinator, fallback_to_local): (bool, bool),
    lanes: SharedLanes<'_>,
    progress: &RemoteProgress,
) -> RemoteLaneOutcome {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let capability = peer.capability(coordinator);
    run_remote_lane(
        lanes,
        &RemoteLaneJob {
            capability: &capability,
            scene_state: &state,
            progress,
            width: 8,
            height: 8,
            initial_rate: 1.0,
            fallback_to_local,
        },
    )
}

struct LaneRun {
    outcome: RemoteLaneOutcome,
    cursor: SampleCursor,
    progress: RemoteProgress,
}

fn run(peer: &LanePeer, coordinator: bool, budget: u32, fallback: bool) -> LaneRun {
    let cursor = SampleCursor::new(0, budget);
    let progress = RemoteProgress::new(64);
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let lane_done = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &lane_done,
        local_rate: &local_rate,
    };
    let outcome = drive(peer, (coordinator, fallback), lanes, &progress);
    LaneRun {
        outcome,
        cursor,
        progress,
    }
}

#[test]
fn an_abandoned_render_cancels_the_request_in_flight() {
    let (started_tx, started) = mpsc::channel();
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, move |_| {
        started_tx.send(()).expect("the test listens");
        Answer::UntilCancelled
    });
    let cursor = SampleCursor::new(0, 64);
    let progress = RemoteProgress::new(64);
    let cancel = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let lane_done = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let lanes = SharedLanes {
        cursor: &cursor,
        stop: LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        remote_lane_done: &lane_done,
        local_rate: &local_rate,
    };

    let outcome = thread::scope(|s| {
        let lane = s.spawn(|| drive(&peer, (false, true), lanes, &progress));
        started
            .recv_timeout(Duration::from_secs(60))
            .expect("the request arrives");
        abandoned.store(true, Ordering::Relaxed);
        lane.join().expect("the lane ends")
    });

    assert_eq!(peer.cancels.load(Ordering::SeqCst), 1);
    assert_eq!(peer.seen().len(), 1);
    assert_eq!(outcome.fatal, None);
    assert!(lane_done.load(Ordering::Acquire));
}

#[test]
fn an_unconfirmed_chunk_goes_back_whole_and_the_lane_goes_on() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |number| {
        if number == 0 {
            Answer::FrameThenClose
        } else {
            Answer::Whole
        }
    });

    let ran = run(&peer, false, 64, true);

    assert_eq!(ran.outcome.fatal, None);
    let seen = peer.seen();
    let ranges: Vec<_> = seen
        .iter()
        .map(|request| (request.first_sample, request.samples))
        .collect();
    assert_eq!(ranges, [(0, 32), (32, 32)]);
    assert_ne!(seen[0].connection, seen[1].connection);
    assert_ne!(seen[0].request_id, seen[1].request_id);
    assert_eq!(ran.progress.committed_samples(), 32);
    assert_eq!(ran.cursor.claim_local_bounded(64), SampleRange::new(0, 32));
    assert_eq!(ran.cursor.claim_local_bounded(64), None);
    assert!(ran.progress.take_note().is_some());
    assert!(ran.progress.take_note().is_none());
    assert_eq!(ran.progress.into_buffer(), vec![Vec3::ONE; 64]);
}

#[test]
fn a_refusal_of_the_server_ends_the_lane_after_one_request() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| {
        Answer::Refuse(error_codes::VALIDATION_FAILED)
    });
    let alone = run(&peer, false, 96, false);
    assert_eq!(peer.seen().len(), 1);
    assert_eq!(
        alone.outcome.fatal.as_deref(),
        Some("The coordinator cannot render this (no).")
    );

    let both = run(&peer, false, 96, true);
    assert_eq!(peer.seen().len(), 2);
    assert_eq!(both.outcome.fatal, None);
    assert_eq!(
        both.progress.take_note().as_deref(),
        Some("The coordinator cannot render this (no). This computer renders the rest.")
    );

    let failing = LanePeer::start(Backend::Cpu { threads: 1 }, |_| {
        Answer::Refuse(error_codes::TRACE_PANIC)
    });
    let ran = run(&failing, false, 32, true);
    assert_eq!(failing.seen().len(), 1);
    let note = ran.progress.take_note().expect("a note");
    assert!(note.starts_with("The coordinator failed (no)."), "{note}");
    assert!(!note.contains("cannot render this"), "{note}");
}

/// Fails when the code of the server does not decide between a refusal and a failure, or when
/// a picture that cannot travel counts as a failure.
#[test]
fn a_refused_picture_is_told_apart_from_a_failed_one() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let cancel = AtomicBool::new(false);
    let request = |peer: &LanePeer, state| {
        run_final_image_request(
            peer.peer.worker(),
            state,
            4,
            ColorSpace::Srgb,
            &cancel,
            None,
            |_, _, _| {},
        )
    };

    for (code, expected) in [
        (
            error_codes::VALIDATION_FAILED,
            FinalPictureOutcome::Refused("no".to_owned()),
        ),
        (
            error_codes::TRACE_PANIC,
            FinalPictureOutcome::Failed("no".to_owned()),
        ),
    ] {
        let peer = LanePeer::start(Backend::Cpu { threads: 1 }, move |_| Answer::Refuse(code));
        assert_eq!(request(&peer, state.clone()), expected, "code {code}");
    }

    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| Answer::Whole);
    let mut huge = state;
    huge.width = 8192;
    huge.height = 8192;
    let outcome = request(&peer, huge);
    let FinalPictureOutcome::Refused(text) = outcome else {
        panic!("a refusal, got {outcome:?}");
    };
    assert!(text.contains("8192x8192"), "{text}");
    assert_eq!(peer.peer.connections(), 0);
}

#[test]
fn a_greeting_of_another_kind_sends_nothing_and_is_handed_back() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| Answer::Whole);
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let accumulator = remote_accumulator(8, 8).expect("the picture fits a message");
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));

    let outcome = run_remote_batch(
        &peer.capability(true),
        state,
        (0, 4),
        (8, 8),
        &accumulator,
        LaneStop {
            cancel: &cancel,
            abandoned: &abandoned,
        },
        &|_| {},
    );

    let BatchEnd::BackendChanged(found) = outcome.end else {
        panic!("a changed backend, got {:?}", outcome.end);
    };
    assert!(!found.coordinator);
    assert_eq!(found.max_pixels, 1 << 20);
    assert_eq!(&found.worker, peer.peer.worker());
    assert_eq!(outcome.accepted, 0);
    assert_eq!(peer.seen(), [] as [Seen; 0]);
}

#[test]
fn one_accumulator_serves_all_chunks_of_a_lane() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| Answer::Whole);

    let ran = run(&peer, false, 200, false);

    assert_eq!(ran.outcome.fatal, None);
    let seen = peer.seen();
    let mut next = 0;
    for request in &seen {
        assert_eq!(request.first_sample, next, "{seen:?}");
        next += request.samples;
    }
    assert_eq!(next, 200);
    assert_eq!(ran.progress.committed_samples(), 200);
    // Every frame holds the sum 1 in every pixel.
    let requests = seen.len() as f32;
    assert_eq!(ran.progress.into_buffer(), vec![Vec3::splat(requests); 64]);
}

#[test]
fn a_request_that_was_never_sent_keeps_nothing_of_the_one_before() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| Answer::Whole);
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let accumulator = remote_accumulator(8, 8).expect("the picture fits a message");
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
    let send = |capability: &RemoteCapability, range| {
        run_remote_batch(
            capability,
            state.clone(),
            range,
            (8, 8),
            &accumulator,
            LaneStop {
                cancel: &cancel,
                abandoned: &abandoned,
            },
            &|_| {},
        )
    };

    let first = send(&peer.capability(false), (0, 4));
    assert_eq!(first.end, BatchEnd::Complete);
    assert_eq!(first.accepted, 4);

    let mut unreachable = peer.capability(false);
    unreachable.worker.address = "127.0.0.1:1".to_owned();
    let second = send(&unreachable, (4, 8));
    assert!(
        matches!(second.end, BatchEnd::Failed(_)),
        "{:?}",
        second.end
    );
    assert_eq!(second.accepted, 0);
    assert_eq!(
        accumulator
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .samples_done(),
        0
    );
}

#[test]
fn a_cancelled_final_picture_ends_with_the_answer_of_the_coordinator() {
    let (started_tx, started) = mpsc::channel();
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, move |_| {
        started_tx.send(()).expect("the test listens");
        Answer::UntilCancelled
    });
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let cancel = AtomicBool::new(false);

    let outcome = thread::scope(|s| {
        let picture = s.spawn(|| {
            run_final_image_request(
                peer.peer.worker(),
                state,
                4,
                ColorSpace::Srgb,
                &cancel,
                None,
                |_, _, _| {},
            )
        });
        started
            .recv_timeout(Duration::from_secs(60))
            .expect("the request arrives");
        cancel.store(true, Ordering::Relaxed);
        picture.join().expect("the request ends")
    });

    assert_eq!(outcome, FinalPictureOutcome::Cancelled);
    assert_eq!(peer.cancels.load(Ordering::SeqCst), 1);
}

/// Chunks share a parked connection, so their ids differ; every final picture opens a
/// connection of its own, so all of them use one id.
#[test]
fn chunks_have_ids_of_their_own_and_a_final_picture_a_connection_of_its_own() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |_| Answer::Whole);
    run(&peer, false, 96, false);
    let chunks = peer.seen();
    assert!(chunks.len() > 1, "{chunks:?}");
    let ids: HashSet<u32> = chunks.iter().map(|chunk| chunk.request_id).collect();
    assert_eq!(ids.len(), chunks.len(), "{chunks:?}");

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    let state = scene_state_from_snapshot(&scene, 8, 8, scene.yaw, scene.pitch);
    let cancel = AtomicBool::new(false);
    for _ in 0..2 {
        run_final_image_request(
            peer.peer.worker(),
            state.clone(),
            4,
            ColorSpace::Srgb,
            &cancel,
            None,
            |_, _, _| {},
        );
    }

    let seen = peer.seen();
    let finals = &seen[chunks.len()..];
    let final_ids: Vec<u32> = finals.iter().map(|request| request.request_id).collect();
    assert_eq!(final_ids, [1, 1], "{seen:?}");
    assert_ne!(finals[0].connection, finals[1].connection);
    for chunk in &chunks {
        assert!(
            finals
                .iter()
                .all(|request| request.connection != chunk.connection),
            "{seen:?}"
        );
    }
}

#[test]
fn a_refused_request_goes_back_and_the_lane_goes_on() {
    let peer = LanePeer::start(Backend::Cpu { threads: 1 }, |number| {
        if number == 0 {
            Answer::Refuse(9)
        } else {
            Answer::Whole
        }
    });

    let ran = run(&peer, false, 64, true);

    assert_eq!(ran.outcome.fatal, None);
    assert_eq!(ran.progress.committed_samples(), 32);
    assert_eq!(ran.cursor.claim_local_bounded(64), SampleRange::new(0, 32));
    assert_eq!(ran.cursor.claim_local_bounded(64), None);
}
