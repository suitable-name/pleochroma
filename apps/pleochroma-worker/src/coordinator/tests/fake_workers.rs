//! Scripted fake workers: a TLS connection that registers like a joined worker, answers `PING`s
//! and lets the test decide what a request gets: death, a gate, a confused answer, or a real
//! picture traced in this process (so a fan-out can be proven without depending on which lane
//! the scheduler runs first).

use super::{batch_support::reference_pngs, support::ViewerStream};
use crate::{
    assets,
    blocks::thread_start::spawn_named,
    render_core::trace_samples,
    test_support::server::{tls_client, wait_for},
};
use glam::Vec3;
use pleochroma_net::{
    SceneState,
    client::handshake_with_hello,
    handshake,
    messages::{
        Backend, BatchDone, BatchItemDoneHeader, BatchRenderRequest, ClientMessage, Done, ErrorMsg,
        FrameHeader, LostLight, PayloadEncoding, Progress, RenderCapability, RenderRequest, Stats,
        StreamEvent, error_codes, read_asset_payload,
    },
    radiance::{self, PayloadEncoder},
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::{
    collections::HashMap,
    io::Write,
    net::{Shutdown, SocketAddr},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

/// How long a gated fake worker waits for the others before it goes on (a failed test, not a
/// hung one).
pub const GATE_TIMEOUT: Duration = Duration::from_secs(10);

/// What a fake worker does after a message.
pub enum Step {
    /// Keep serving the connection.
    Stay,
    /// Close the connection (a worker that died).
    HangUp,
}

/// A CPU worker capability for a fake worker.
pub const fn cpu_capability() -> RenderCapability {
    RenderCapability {
        backend: Backend::Cpu { threads: 2 },
        max_pixels: 1 << 20,
        min_cadence_ms: 100,
        hdr: false,
    }
}

/// Registers a fake worker with `capability` and `credits` batch credits on `worker_addr` and
/// serves its connection on a thread named `name`: a `PING` is answered with its `PONG`, every
/// other message goes to `on_message`. Returns a flag that is raised when the connection ended
/// (the test hung up, the coordinator closed it or the handshake failed).
pub fn spawn_fake(
    (worker_addr, bundle_dir): (SocketAddr, &Path),
    name: &str,
    (capability, credits): (RenderCapability, u16),
    mut on_message: impl FnMut(&mut ViewerStream, ClientMessage) -> Step + Send + 'static,
) -> Arc<AtomicBool> {
    let mut tls = tls_client(worker_addr, bundle_dir);
    let ended = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&ended);
    spawn_named(name, move || {
        serve_connection(&mut tls, (capability, credits), &mut on_message);
        signal.store(true, Ordering::SeqCst);
    })
    .expect("a fake worker thread starts");
    ended
}

fn serve_connection(
    tls: &mut ViewerStream,
    (capability, credits): (RenderCapability, u16),
    on_message: &mut impl FnMut(&mut ViewerStream, ClientMessage) -> Step,
) {
    if handshake_with_hello(tls, &handshake::local_worker_hello(capability, credits)).is_err() {
        return;
    }
    let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(300)));
    loop {
        match pleochroma_net::messages::read_message::<_, ClientMessage>(tls) {
            Ok(ClientMessage::Ping { nonce }) => {
                let _ = pleochroma_net::messages::write_stream_event(
                    tls,
                    &StreamEvent::Pong { nonce },
                    None,
                );
            }
            Ok(message) => {
                if matches!(on_message(tls, message), Step::HangUp) {
                    let _ = tls.sock.shutdown(Shutdown::Both);
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

/// A fake worker reporting `capability` that dies (closes its connection) on the first
/// `RenderRequest`, counting it in `renders`.
pub fn spawn_dying_worker(
    at: (SocketAddr, &Path),
    capability: RenderCapability,
    renders: &Arc<AtomicU32>,
) {
    let renders = Arc::clone(renders);
    spawn_fake(
        at,
        "fake-dying-worker",
        (capability, 0),
        move |_, message| {
            if matches!(message, ClientMessage::RenderRequest(_)) {
                renders.fetch_add(1, Ordering::SeqCst);
                Step::HangUp
            } else {
                Step::Stay
            }
        },
    );
}

/// A fake worker that reports `credits` batch credits and dies on the first
/// `BatchRenderRequest`, counting it in `renders`.
pub fn spawn_dying_batch_worker(
    at: (SocketAddr, &Path),
    capability: RenderCapability,
    credits: u16,
    renders: &Arc<AtomicU32>,
) {
    let renders = Arc::clone(renders);
    spawn_fake(
        at,
        "fake-dying-batch-worker",
        (capability, credits),
        move |_, message| {
            if matches!(message, ClientMessage::BatchRenderRequest(_)) {
                renders.fetch_add(1, Ordering::SeqCst);
                Step::HangUp
            } else {
                Step::Stay
            }
        },
    );
}

/// The item ids of every batch request a serving fake batch worker received.
pub type ItemsSeen = Arc<Mutex<Vec<u32>>>;

/// A fake worker with `credits` batch credits that answers every batch request with the pictures a
/// plain worker's pipeline makes of the same items (rendered in this process) and records the
/// ids of the items it was given in `seen`, so a test can tell which lane served which item.
pub fn spawn_serving_batch_worker(at: (SocketAddr, &Path), credits: u16, seen: &ItemsSeen) {
    let seen = Arc::clone(seen);
    spawn_fake(
        at,
        "fake-serving-batch-worker",
        (cpu_capability(), credits),
        move |tls, message| {
            let ClientMessage::BatchRenderRequest(request) = message else {
                return Step::Stay;
            };
            crate::blocks::lock::lock(&seen).extend(request.items.iter().map(|item| item.item_id));
            if answer_batch(tls, &request, LostLight::NONE) {
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
}

/// A fake batch worker like [`spawn_serving_batch_worker`] whose every picture says it lost
/// `lost`.
pub fn spawn_lossy_batch_worker(at: (SocketAddr, &Path), credits: u16, lost: LostLight) {
    spawn_fake(
        at,
        "fake-lossy-batch-worker",
        (cpu_capability(), credits),
        move |tls, message| {
            let ClientMessage::BatchRenderRequest(request) = message else {
                return Step::Stay;
            };
            if answer_batch(tls, &request, lost) {
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
}

/// Answers `request` with the pictures a plain worker's pipeline makes of its items, then its
/// `BATCH_DONE`; whether all of it could be written.
fn answer_batch(tls: &mut ViewerStream, request: &BatchRenderRequest, lost: LostLight) -> bool {
    write_answers(tls, request, &reference_pngs(request), lost)
}

/// The answers of `request` with the pictures `pngs`; whether all of it could be written.
fn write_answers(
    tls: &mut ViewerStream,
    request: &BatchRenderRequest,
    pngs: &HashMap<u32, Vec<u8>>,
    lost: LostLight,
) -> bool {
    request.items.iter().all(|item| {
        let png = &pngs[&item.item_id];
        let header = BatchItemDoneHeader {
            request_id: request.request_id,
            item_id: item.item_id,
            samples_done: item.samples,
            payload_len: u32::try_from(png.len()).unwrap_or(u32::MAX),
            lost,
        };
        pleochroma_net::messages::write_stream_event(
            tls,
            &StreamEvent::BatchItemDone(header),
            Some(png),
        )
        .is_ok()
    }) && pleochroma_net::messages::write_stream_event(
        tls,
        &StreamEvent::BatchDone(BatchDone {
            request_id: request.request_id,
            cancelled: false,
        }),
        None,
    )
    .is_ok()
}

/// The most `PROGRESS` beats [`spawn_beating_batch_worker`] sends before it answers anyway (a
/// failed test, not a hung one): one beat per 200 ms makes this a minute.
const MAX_BEATS: u32 = 300;

/// A fake worker with `credits` batch credits that holds the items of its first batch request and
/// meanwhile reports a growing `PROGRESS` total, until `released` reaches `needed`; then it
/// answers that request and every later one. The test decides when the items are done, so no
/// workload has to be sized to a clock.
pub fn spawn_beating_batch_worker(
    at: (SocketAddr, &Path),
    credits: u16,
    released: &Arc<AtomicU32>,
    needed: u32,
) {
    let released = Arc::clone(released);
    let mut total = 0_u32;
    spawn_fake(
        at,
        "fake-beating-batch-worker",
        (cpu_capability(), credits),
        move |tls, message| {
            let ClientMessage::BatchRenderRequest(request) = message else {
                return Step::Stay;
            };
            // The pictures are made beside the beats: a worker that renders in silence is
            // taken for dead on a busy machine.
            let items = request.clone();
            let render = spawn_named("fake-beating-batch-render", move || reference_pngs(&items))
                .expect("the render thread starts");
            let ready = || released.load(Ordering::SeqCst) >= needed && render.is_finished();
            for _ in 0..MAX_BEATS {
                if ready() {
                    break;
                }
                total += 10;
                let beat = StreamEvent::Progress(Progress {
                    request_id: request.request_id,
                    samples_done: total,
                    rows_done: 0,
                });
                if pleochroma_net::messages::write_stream_event(tls, &beat, None).is_err() {
                    return Step::HangUp;
                }
                wait_for(Duration::from_millis(200), ready);
            }
            let pngs = render.join().expect("the pictures render");
            if write_answers(tls, &request, &pngs, LostLight::NONE) {
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
}

/// The `first_sample` of every `RenderRequest` the gated fake workers received.
pub type Seen = Arc<Mutex<Vec<u32>>>;

/// A fake worker that, on its first `RenderRequest`, records the request's `first_sample` in
/// `seen`, counts itself in `arrivals`, waits (up to [`GATE_TIMEOUT`]) until `gate` workers have
/// counted themselves -- so it only goes on when that many requests are being served at the same
/// time -- and then closes its connection.
pub fn spawn_gated_worker(
    at: (SocketAddr, &Path),
    seen: &Seen,
    arrivals: &Arc<AtomicU32>,
    gate: u32,
) {
    let (seen, arrivals) = (Arc::clone(seen), Arc::clone(arrivals));
    spawn_fake(
        at,
        "fake-gated-worker",
        (cpu_capability(), 0),
        move |_, message| {
            let ClientMessage::RenderRequest(request) = message else {
                return Step::Stay;
            };
            crate::blocks::lock::lock(&seen).push(request.first_sample);
            arrivals.fetch_add(1, Ordering::SeqCst);
            wait_for(GATE_TIMEOUT, || arrivals.load(Ordering::SeqCst) >= gate);
            Step::HangUp
        },
    );
}

/// The radiance of `samples` samples from `first` of the HDR scene `scene`, traced in this process
/// from the map `bytes`. The map is registered under a key of its own (the scene's hash with its
/// first byte flipped), so the render does not share the coordinator's cache entry.
///
/// # Panics
///
/// When `scene` does not name an HDR environment or `bytes` is not a map.
pub fn trace_hdr_samples(
    scene: &SceneState,
    bytes: &[u8],
    (first, samples): (u32, u32),
) -> Vec<Vec3> {
    let SceneEnvironment::Hdr(named) = &scene.environment else {
        panic!("an HDR scene is needed");
    };
    let mut key = named.content_hash;
    key[0] ^= 0xFF;
    let local = HdrEnvironment {
        content_hash: key,
        width: named.width,
        height: named.height,
    };
    let _pin = assets::decode_and_register(&local, bytes).expect("the map decodes");
    let local_scene = SceneState {
        environment: SceneEnvironment::Hdr(local),
        ..scene.clone()
    };
    trace_samples(&local_scene, first, samples, 2)
}

/// What an HDR fake worker does and what the test can see of it.
pub struct HdrServing {
    /// Counted on every `RenderRequest` it receives; shared with other fakes to make a gate.
    pub arrivals: Arc<AtomicU32>,
    /// Before its first answer the worker waits (up to [`GATE_TIMEOUT`]) until the counter
    /// reaches the number, so no lane can finish before the others took a chunk.
    pub hold_until: Option<(Arc<AtomicU32>, u32)>,
    /// The map bytes the coordinator forwarded to it (verified against their hash on arrival).
    pub received: Arc<Mutex<Option<Vec<u8>>>>,
    /// Counted for every request it answered.
    pub answered: Arc<AtomicU32>,
    /// Before it asks for the map it reads until the coordinator's `CANCEL` of the request has
    /// arrived (a worker that asks just before it sees the cancel), then asks anyway.
    pub ask_after_cancel: bool,
}

impl HdrServing {
    /// A worker that answers at once and counts nothing shared.
    pub fn plain() -> Self {
        Self {
            arrivals: Arc::default(),
            hold_until: None,
            received: Arc::default(),
            answered: Arc::default(),
            ask_after_cancel: false,
        }
    }
}

/// A fake HDR worker like a joined one with an asset cache: its first `RenderRequest` is answered
/// with `NEED_ASSET` for the scene's map, the forwarded `ASSET` is read and verified and kept, and
/// the chunk is traced from those bytes ([`trace_hdr_samples`]); later requests find the map held
/// and ask nothing.
pub fn spawn_hdr_worker(at: (std::net::SocketAddr, &Path), serving: HdrServing) {
    let capability = RenderCapability {
        hdr: true,
        ..cpu_capability()
    };
    let mut held = serving.hold_until.is_none();
    spawn_fake(
        at,
        "fake-hdr-worker",
        (capability, 0),
        move |tls, message| {
            let ClientMessage::RenderRequest(request) = message else {
                return Step::Stay;
            };
            serving.arrivals.fetch_add(1, Ordering::SeqCst);
            let SceneEnvironment::Hdr(named) = &request.scene.environment else {
                return Step::HangUp;
            };
            if serving.ask_after_cancel && !await_cancel(tls, request.request_id) {
                return Step::HangUp;
            }
            if crate::blocks::lock::lock(&serving.received).is_none() {
                let ask = StreamEvent::NeedAsset {
                    content_hash: named.content_hash,
                };
                if pleochroma_net::messages::write_stream_event(tls, &ask, None).is_err() {
                    return Step::HangUp;
                }
                let Ok(ClientMessage::Asset(header)) =
                    pleochroma_net::messages::read_message::<_, ClientMessage>(tls)
                else {
                    return Step::HangUp;
                };
                let Ok(bytes) = read_asset_payload(tls, &header) else {
                    return Step::HangUp;
                };
                *crate::blocks::lock::lock(&serving.received) = Some(bytes);
            }
            if let (false, Some((counter, count))) = (held, &serving.hold_until) {
                wait_for(GATE_TIMEOUT, || counter.load(Ordering::SeqCst) >= *count);
                held = true;
            }
            let bytes = crate::blocks::lock::lock(&serving.received)
                .clone()
                .unwrap_or_default();
            let traced =
                |first, samples| trace_hdr_samples(&request.scene, &bytes, (first, samples));
            let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
            let fault = (Fault::None, LostLight::NONE);
            if answer_traced(tls, &request, (fault, &mut encoder), traced) {
                serving.answered.fetch_add(1, Ordering::SeqCst);
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
}

/// Reads messages until the `CANCEL` of `request_id`; `false` when the connection ends first.
fn await_cancel(tls: &mut ViewerStream, request_id: u32) -> bool {
    loop {
        match pleochroma_net::messages::read_message::<_, ClientMessage>(tls) {
            Ok(ClientMessage::Cancel(cancel)) if cancel.request_id == request_id => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// A fake HDR-capable worker that answers every `RenderRequest` with `NEED_ASSET` for a hash no
/// scene names. Returns the flag raised when its connection has ended.
pub fn spawn_confused_worker(at: (SocketAddr, &Path)) -> Arc<AtomicBool> {
    let capability = RenderCapability {
        hdr: true,
        ..cpu_capability()
    };
    spawn_fake(
        at,
        "fake-confused-worker",
        (capability, 0),
        |tls, message| {
            if !matches!(message, ClientMessage::RenderRequest(_)) {
                return Step::Stay;
            }
            let ask = StreamEvent::NeedAsset {
                content_hash: [0xAB; 32],
            };
            match pleochroma_net::messages::write_stream_event(tls, &ask, None) {
                Ok(()) => Step::Stay,
                Err(_) => Step::HangUp,
            }
        },
    )
}

/// A fake HDR-capable worker that refuses the job's map: every `RenderRequest` is counted in
/// `arrivals` and answered with `ERROR ASSET_FAILED`, and the connection stays up.
pub fn spawn_refusing_hdr_worker(at: (SocketAddr, &Path), arrivals: &Arc<AtomicU32>) {
    let capability = RenderCapability {
        hdr: true,
        ..cpu_capability()
    };
    let arrivals = Arc::clone(arrivals);
    spawn_fake(
        at,
        "fake-refusing-hdr-worker",
        (capability, 0),
        move |tls, message| {
            let ClientMessage::RenderRequest(request) = message else {
                return Step::Stay;
            };
            arrivals.fetch_add(1, Ordering::SeqCst);
            let refusal = StreamEvent::Error(ErrorMsg {
                code: error_codes::ASSET_FAILED,
                message: "test: the map is refused".to_string(),
                request_id: Some(request.request_id),
            });
            match pleochroma_net::messages::write_stream_event(tls, &refusal, None) {
                Ok(()) => Step::Stay,
                Err(_) => Step::HangUp,
            }
        },
    );
}

/// A fake worker that registers and then answers every `PING` with a `PONG` of the wrong nonce.
/// Returns the flag raised when its connection has ended (the coordinator dropped it).
pub fn spawn_wrong_pong_worker((worker_addr, bundle_dir): (SocketAddr, &Path)) -> Arc<AtomicBool> {
    let mut tls = tls_client(worker_addr, bundle_dir);
    let ended = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&ended);
    spawn_named("fake-wrong-pong-worker", move || {
        let hello = handshake::local_worker_hello(cpu_capability(), 0);
        if handshake_with_hello(&mut tls, &hello).is_ok() {
            let _ = tls.sock.set_read_timeout(Some(Duration::from_secs(300)));
            while let Ok(message) =
                pleochroma_net::messages::read_message::<_, ClientMessage>(&mut tls)
            {
                if let ClientMessage::Ping { nonce } = message {
                    let wrong = StreamEvent::Pong {
                        nonce: nonce.wrapping_add(1),
                    };
                    if pleochroma_net::messages::write_stream_event(&mut tls, &wrong, None).is_err()
                    {
                        break;
                    }
                }
            }
        }
        signal.store(true, Ordering::SeqCst);
    })
    .expect("a fake worker thread starts");
    ended
}

/// How a serving fake worker answers wrongly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// It does not: the chunk's frame and its `DONE`, as a real worker sends them.
    None,
    /// The frame names samples outside the chunk (the connection is dropped by the coordinator
    /// and nothing of the frame may be merged).
    OutsideChunk,
    /// The frame and the `DONE` cover only the first half of the chunk.
    ShortDone,
    /// The worker dies inside the frame: the header and half of the encoded payload are
    /// written, then the connection is closed (nothing of it may be merged and the chunk must
    /// be rendered by another lane).
    DieMidFrame,
    /// The frame carries seven bytes fewer than its picture needs (the coordinator cannot decode
    /// it: the connection is dropped and nothing of the frame may be merged).
    UndecodableFrame,
    /// A frame and a `DONE` of another request (a late answer of an earlier chunk on the same
    /// connection) come before the real answer: the strays are skipped, nothing of them is merged
    /// and the worker stays in the job.
    StrayRequestFirst,
    /// The frame covers the first half of the chunk, then an `ERROR` takes the place of the
    /// `DONE`: the half counts, the other lane renders the rest.
    ErrorMidChunk,
    /// The frame covers the first half of the chunk, then the worker goes silent: no `DONE`, no
    /// further byte, the connection stays open. The lane gives up at its liveness window and the
    /// other lane renders the rest.
    SilentMidChunk,
}

/// What a serving fake worker does and what the test can see of it.
pub struct Serving {
    /// Counted on every `RenderRequest` it receives; shared with other fakes to make a gate.
    pub arrivals: Arc<AtomicU32>,
    /// Before its first answer the worker waits (up to [`GATE_TIMEOUT`]) until the counter
    /// reaches the number, so the lane that asked for the gate cannot finish before it.
    pub hold_until: Option<(Arc<AtomicU32>, u32)>,
    /// Counted for every request it answered completely.
    pub answered: Arc<AtomicU32>,
    /// How it answers.
    pub fault: Fault,
    /// How its `FRAME` payloads are encoded, by the production `PayloadEncoder` (it falls back
    /// to raw per payload exactly as a real worker does).
    pub encoding: PayloadEncoding,
    /// What every frame says its samples lost.
    pub lost: LostLight,
}

impl Serving {
    /// A worker that answers correctly at once and counts nothing shared.
    pub fn plain() -> Self {
        Self {
            arrivals: Arc::default(),
            hold_until: None,
            answered: Arc::default(),
            fault: Fault::None,
            encoding: PayloadEncoding::Raw,
            lost: LostLight::NONE,
        }
    }
}

/// A fake worker that renders what it is asked in this process (`trace_samples`, the reference
/// every picture is compared with) and answers like a plain worker: one `FRAME`, one `DONE`.
pub fn spawn_serving_worker(at: (SocketAddr, &Path), mut serving: Serving) {
    let hold_until = serving.hold_until.take();
    start_serving_worker(at, serving, move |_, _| {
        if let Some((counter, count)) = hold_until {
            wait_for(GATE_TIMEOUT, || counter.load(Ordering::SeqCst) >= count);
        }
        true
    });
}

/// Starts the serving fake with a gate that can use the wire before its first answer.
pub(super) fn start_serving_worker(
    at: (SocketAddr, &Path),
    serving: Serving,
    first_gate: impl FnOnce(&mut ViewerStream, u32) -> bool + Send + 'static,
) {
    let mut first_gate = Some(first_gate);
    let mut encoder = PayloadEncoder::new(serving.encoding);
    spawn_fake(
        at,
        "fake-serving-worker",
        (cpu_capability(), 0),
        move |tls, message| {
            let ClientMessage::RenderRequest(request) = message else {
                return Step::Stay;
            };
            serving.arrivals.fetch_add(1, Ordering::SeqCst);
            if first_gate
                .take()
                .is_some_and(|release| !release(tls, request.request_id))
            {
                return Step::HangUp;
            }
            let traced = |first, samples| trace_samples(&request.scene, first, samples, 2);
            let fault = (serving.fault, serving.lost);
            if answer_traced(tls, &request, (fault, &mut encoder), traced) {
                serving.answered.fetch_add(1, Ordering::SeqCst);
                Step::Stay
            } else {
                Step::HangUp
            }
        },
    );
}

/// Writes the reply of `request` that `fault` describes, the frame encoded by `encoder`, the
/// radiance of `samples` samples from `first` given by `trace`; whether it could be written
/// (a worker that died mid-frame reports `false`).
fn answer_traced(
    tls: &mut ViewerStream,
    request: &RenderRequest,
    ((fault, lost), encoder): ((Fault, LostLight), &mut PayloadEncoder),
    trace: impl Fn(u32, u32) -> Vec<Vec3>,
) -> bool {
    let samples = match fault {
        Fault::ShortDone | Fault::ErrorMidChunk | Fault::SilentMidChunk => request.samples / 2,
        Fault::None
        | Fault::OutsideChunk
        | Fault::DieMidFrame
        | Fault::UndecodableFrame
        | Fault::StrayRequestFirst => request.samples,
    };
    let sum = trace(request.first_sample, samples);
    let raw = radiance::encode(&sum);
    let frame_body = encoder.encode(&raw);
    let first = match fault {
        Fault::OutsideChunk => request.first_sample + request.samples,
        Fault::None
        | Fault::ShortDone
        | Fault::DieMidFrame
        | Fault::UndecodableFrame
        | Fault::StrayRequestFirst
        | Fault::ErrorMidChunk
        | Fault::SilentMidChunk => request.first_sample,
    };
    let size = (request.scene.width, request.scene.height);
    let header =
        FrameHeader::for_encoded_sized(request.request_id, first, samples, size, &frame_body)
            .with_lost(lost);
    if fault == Fault::DieMidFrame {
        let mut whole = Vec::new();
        let event = StreamEvent::Frame(header);
        if pleochroma_net::messages::write_stream_event(&mut whole, &event, Some(frame_body.bytes))
            .is_ok()
        {
            let _ = tls.write_all(&whole[..whole.len() - frame_body.bytes.len() / 2]);
            let _ = tls.flush();
        }
        return false;
    }
    if fault == Fault::UndecodableFrame {
        let short = &raw[..raw.len() - 7];
        let broken =
            FrameHeader::for_payload_sized(request.request_id, first, samples, size, short);
        return pleochroma_net::messages::write_stream_event(
            tls,
            &StreamEvent::Frame(broken),
            Some(short),
        )
        .is_ok();
    }
    let bytes = frame_body.bytes;
    if fault == Fault::StrayRequestFirst {
        let stray = request.request_id.wrapping_add(1_000_000);
        let stray_header = FrameHeader::for_encoded_sized(stray, first, samples, size, &frame_body);
        let sent = pleochroma_net::messages::write_stream_event(
            tls,
            &StreamEvent::Frame(stray_header),
            Some(bytes),
        )
        .is_ok()
            && pleochroma_net::messages::write_stream_event(
                tls,
                &StreamEvent::Done(done_of(stray, samples)),
                None,
            )
            .is_ok();
        if !sent {
            return false;
        }
    }
    if fault == Fault::SilentMidChunk {
        return pleochroma_net::messages::write_stream_event(
            tls,
            &StreamEvent::Frame(header),
            Some(bytes),
        )
        .is_ok();
    }
    let end = if fault == Fault::ErrorMidChunk {
        StreamEvent::Error(ErrorMsg {
            code: error_codes::PRODUCER_STALLED,
            message: "the tracer stalled".to_owned(),
            request_id: Some(request.request_id),
        })
    } else {
        StreamEvent::Done(done_of(request.request_id, samples))
    };
    pleochroma_net::messages::write_stream_event(tls, &StreamEvent::Frame(header), Some(bytes))
        .is_ok()
        && pleochroma_net::messages::write_stream_event(tls, &end, None).is_ok()
}

/// The `DONE` of a request answered with `samples` samples.
const fn done_of(request_id: u32, samples: u32) -> Done {
    Done {
        request_id,
        cancelled: false,
        stats: Stats {
            samples_done: samples,
            requested_cadence_ms: 0,
            effective_cadence_ms: 0,
            reclaimed_samples: 0,
        },
    }
}
