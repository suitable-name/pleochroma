//! One design's RI range on a remote worker: the request built from a resolved design and the
//! blocking round trip with its deadline and Cancel. `engine.rs` keeps the resolve and the store,
//! `remote_lane.rs` the dispatchers and their failure policy.
//!
//! It follows the tilt batch's `TILT_CURVES` dispatch: a fresh one-shot connection per request,
//! the stone and the design's material carried in a [`SceneState`] (planes, tools and frosted
//! planes as the tilt request carries them), one reply. It differs in two ways. The reply is
//! awaited under a deadline ([`REPLY_DEADLINE`]), since a wedged worker must not hold a dispatcher
//! (and so the batch) for ever. And a Cancel does not wait for the reply: the socket is shut
//! down, the worker sees the hang-up and stops tracing, and the dispatcher ends at once.
//!
//! A build from before the request was added to this protocol version is refused at the handshake
//! by the build-hash check, so it shows up here as a failed connection; the design then goes back
//! to the local lanes (see `remote_lane`). Nothing here can break the batch.

use super::engine::ResolvedDesign;
use crate::{
    bridge::{
        preview_render::{BATCH_TILT_LIGHTING_PRESET, PREVIEW_LIGHT_PITCH, PREVIEW_LIGHT_YAW},
        remote::remote_render,
    },
    settings::WorkerSettings,
};
use pleochroma::optics::{fluorescence::Fluorescence, raytracer::DEFAULT_MAX_BOUNCES};
use pleochroma_editor::ri_range::THRESHOLD_VERSION;
use pleochroma_net::{
    SceneState,
    messages::{
        ErrorMsg, RiRangeRequest, RiRangeResponse, RiRangeResult, error_codes,
        ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
    },
};
use std::{
    io::Read,
    net::{Shutdown, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

/// A fixed request id for every dispatch: each one opens its OWN fresh one-shot connection, so
/// nothing is ever pipelined behind an unrelated request on the same socket (as for tilt curves).
const RI_RANGE_REQUEST_ID: u32 = 1;

/// How long a dispatcher waits for the worker's reply before it gives up and hands the design to
/// the local lanes. A trace is about 350 poses, seconds to a minute on a worker; this is the
/// backstop for a worker that stopped answering.
///
/// It is longer than everything a coordinator in between can take before it answers: its wait for
/// an idle worker plus its own trace timeout. A lost joined worker is then reported by the
/// coordinator (`ALL_WORKERS_LOST`) before this deadline passes, not cut off by it.
const REPLY_DEADLINE: Duration = COORDINATOR_TRACE_TIMEOUT
    .saturating_add(COORDINATOR_WORKER_WAIT)
    .saturating_add(Duration::from_secs(30));

// The client waits longer than a coordinator can: its wait for an idle worker plus its trace
// timeout, so a lost joined worker is answered rather than cut off.
const _: () = assert!(
    REPLY_DEADLINE.as_secs()
        > COORDINATOR_TRACE_TIMEOUT.as_secs() + COORDINATOR_WORKER_WAIT.as_secs()
);

/// How often a waiting dispatcher looks at the batch's Cancel flag.
const CANCEL_WATCH_SLICE: Duration = Duration::from_millis(100);

/// What one remote request came to.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum RemoteReply {
    /// The worker traced the range.
    Range(RiRangeResult),
    /// The batch was cancelled while the request was out.
    Cancelled,
    /// The remote itself fell short: a connection or handshake failure (a build the build-hash
    /// check refuses, so one from before the request existed), a worker without render capacity at
    /// the handshake, a bad or unexpected reply, a lost worker (`ALL_WORKERS_LOST`) or a timeout.
    /// Holds the reason. This is what the failure policy counts.
    Failed(String),
    /// The remote answered with a per-design refusal (see [`is_per_design_refusal`]): it is
    /// reachable and answering, it just did not trace this design. Holds the reason. The design goes
    /// to the local lanes, but the refusal is no sign of a failing remote and is never counted.
    Refused(String),
}

/// Whether an `RI_RANGE` error reply's `code` refuses this one design, without saying anything
/// about the health of the remote.
///
/// These are `NO_RENDER_CAPACITY` (a coordinator with no idle joined worker just now: try again
/// later), `VALIDATION_FAILED` (the request is invalid: a scene the worker's validation refused),
/// `TRACE_PANIC` (the trace panicked on this stone) and `UNSUPPORTED_REQUEST` (the worker
/// traces under other thresholds). Every other code (a lost worker, say) is the remote failing.
pub(super) const fn is_per_design_refusal(code: u32) -> bool {
    matches!(
        code,
        error_codes::NO_RENDER_CAPACITY
            | error_codes::VALIDATION_FAILED
            | error_codes::TRACE_PANIC
            | error_codes::UNSUPPORTED_REQUEST
    )
}

/// The sentence for an error reply: the two codes that refuse one design for different reasons
/// say so, because the first is over as soon as a worker is idle and the second is not.
fn refusal_reason(error: &ErrorMsg) -> String {
    match error.code {
        error_codes::NO_RENDER_CAPACITY => format!(
            "the coordinator has no idle worker just now, so try again later ({})",
            error.message
        ),
        error_codes::VALIDATION_FAILED => format!(
            "the worker found the request invalid (code {}): {}",
            error.code, error.message
        ),
        _ => format!(
            "the worker refused the request (code {}): {}",
            error.code, error.message
        ),
    }
}

/// The `RI_RANGE` request for `design`: its stone (planes, tools, frosted planes) and its
/// material, whose index is the design's own, and the thresholds the range will be stored under.
///
/// Only those fields count on the worker; every other field of the scene is a placeholder, the
/// same legal one the tilt request uses (they are still validated there).
pub(super) fn ri_range_request(request_id: u32, design: &ResolvedDesign) -> RiRangeRequest {
    let scene = SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        // Ignored by the `RI_RANGE` handler; `1` is a legal placeholder, not a render target.
        width: 1,
        height: 1,
        yaw: 0.0,
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        // The range is a property of the stone as designed: never the Stone Pose.
        stone_pose: [0.0, 0.0, 0.0],
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::default_estimator(),
        pitch: 0.0,
        distance: 1.0,
        light_yaw: PREVIEW_LIGHT_YAW,
        light_pitch: PREVIEW_LIGHT_PITCH,
        exposure: 1.0,
        max_bounces: DEFAULT_MAX_BOUNCES,
        lighting_preset: BATCH_TILT_LIGHTING_PRESET,
        // The worker reads the design's index from it (`dispersion.n_d()`).
        material: design.material.clone(),
        planes: design.planes.clone(),
        // The girdle toggle is a live-view setting no catalogue design stores; the design's own
        // frosting is `frosted_planes`.
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: design.tools.clone(),
        fluorescence: Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: design.frosted.clone(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
    };
    RiRangeRequest {
        request_id,
        scene,
        threshold_version: THRESHOLD_VERSION,
    }
}

/// Reads a worker's reply as a [`RemoteReply`].
///
/// A range answers only the request that was sent and only under the thresholds it carried: any
/// other is a failure, so a range of other limits is never stored. A `Cancelled` reply is
/// reported as such; the caller decides whether it was asked for. An error reply is a
/// [`RemoteReply::Refused`] for the codes of [`is_per_design_refusal`] and a
/// [`RemoteReply::Failed`] otherwise.
pub(super) fn reply_from(response: RiRangeResponse, request: &RiRangeRequest) -> RemoteReply {
    match response {
        RiRangeResponse::Range(result)
            if result.request_id == request.request_id
                && result.threshold_version == request.threshold_version =>
        {
            // A range that cannot be a range is never stored.
            match result.validate() {
                Ok(()) => RemoteReply::Range(result),
                Err(reason) => {
                    RemoteReply::Failed(format!("the worker's range is not usable: {reason}"))
                }
            }
        }
        RiRangeResponse::Range(result) => RemoteReply::Failed(format!(
            "the worker answered request {} under thresholds version {}, not request {} under {}",
            result.request_id,
            result.threshold_version,
            request.request_id,
            request.threshold_version
        )),
        RiRangeResponse::Cancelled { .. } => RemoteReply::Cancelled,
        RiRangeResponse::Error(error) => {
            let why = refusal_reason(&error);
            if is_per_design_refusal(error.code) {
                RemoteReply::Refused(why)
            } else {
                RemoteReply::Failed(why)
            }
        }
    }
}

/// Waits for the reply on `reader`, and shuts `socket` (the same connection) down as soon as
/// `cancel` is raised, which ends the blocking read at once.
///
/// The worker sees the hang-up, stops tracing and sends nothing. A reader that was given a read
/// timeout reports it as an error here, after [`REPLY_DEADLINE`].
fn read_reply<R: Read>(
    reader: &mut R,
    socket: &TcpStream,
    cancel: &AtomicBool,
) -> Result<RiRangeResponse, pleochroma_net::client::ClientError> {
    let finished = AtomicBool::new(false);
    thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !finished.load(Ordering::Relaxed) {
                if cancel.load(Ordering::Relaxed) {
                    let _ = socket.shutdown(Shutdown::Both);
                    return;
                }
                thread::park_timeout(CANCEL_WATCH_SLICE);
            }
        });
        let reply = pleochroma_net::client::recv_ri_range_response(reader);
        finished.store(true, Ordering::Relaxed);
        watcher.thread().unpark();
        reply
    })
}

/// Asks `worker` to trace `design`'s range and waits for the answer.
///
/// It blocks until the worker answers, the reply deadline passes, or `cancel` is raised. `cancel`
/// is also checked up front. Every shortfall (no connection, a refused handshake, a worker
/// without render capacity, a bad reply, a timeout) is a [`RemoteReply::Failed`] carrying the
/// reason, and an error reply a [`RemoteReply::Refused`] or a `Failed` by its code; the dispatcher
/// decides what to do with it.
pub(super) fn fetch_range_remote(
    worker: &WorkerSettings,
    design: &ResolvedDesign,
    cancel: &AtomicBool,
) -> RemoteReply {
    if cancel.load(Ordering::Relaxed) {
        return RemoteReply::Cancelled;
    }
    let (mut stream, welcome) = match remote_render::connect_and_handshake(worker) {
        Ok(connection) => connection,
        Err(error) => return RemoteReply::Failed(format!("could not connect: {error}")),
    };
    // `tilt_curves` tracks `render.is_some()`: the worker can take render-feature requests.
    if !welcome.tilt_curves {
        return RemoteReply::Failed("the worker has no render capacity".to_string());
    }
    let request = ri_range_request(RI_RANGE_REQUEST_ID, design);
    if let Err(error) = pleochroma_net::client::send_ri_range_request(&mut stream, &request) {
        return RemoteReply::Failed(format!("could not send the request: {error}"));
    }
    let socket = match stream.sock.try_clone() {
        Ok(socket) => socket,
        Err(error) => return RemoteReply::Failed(format!("could not watch the socket: {error}")),
    };
    if let Err(error) = stream.sock.set_read_timeout(Some(REPLY_DEADLINE)) {
        return RemoteReply::Failed(format!("could not set the reply deadline: {error}"));
    }
    let response = read_reply(&mut stream, &socket, cancel);
    if cancel.load(Ordering::Relaxed) {
        return RemoteReply::Cancelled;
    }
    match response {
        Ok(RiRangeResponse::Cancelled { .. }) => {
            RemoteReply::Failed("the worker cancelled the request".to_string())
        }
        Ok(response) => reply_from(response, &request),
        Err(error) => RemoteReply::Failed(format!("no usable reply: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::{geometry::cuts::StandardGemCuts, optics::materials::GemMaterial};
    use std::{net::TcpListener, time::Instant};

    fn design() -> ResolvedDesign {
        let material = GemMaterial::diamond();
        ResolvedDesign {
            title: "Round".to_string(),
            planes: StandardGemCuts::standard_round_brilliant(),
            tools: Vec::new(),
            frosted: vec![1, 4, 9],
            n0: f64::from(material.dispersion.n_d()),
            material,
            hash: 42,
            n0_e4: 24_170,
        }
    }

    /// The request carries everything the worker's `compute` needs: the stone, its frosting, the
    /// design's own index and the thresholds the range is stored under.
    #[test]
    fn the_request_is_built_from_the_resolved_design() {
        let design = design();
        let request = ri_range_request(7, &design);
        assert_eq!(request.request_id, 7);
        assert_eq!(request.threshold_version, THRESHOLD_VERSION);
        assert_eq!(request.scene.planes, design.planes);
        assert_eq!(request.scene.tools, design.tools);
        assert_eq!(request.scene.frosted_planes, vec![1, 4, 9]);
        assert!(!request.scene.girdle_frosted);
        // The worker takes the index from the material as `n_d`, exactly as the local trace does.
        assert!((f64::from(request.scene.material.dispersion.n_d()) - design.n0).abs() < 1e-12);
        assert_eq!(request.scene.stone_pose, [0.0, 0.0, 0.0]);
    }

    /// The request survives the wire.
    #[test]
    fn the_request_round_trips_on_the_wire() {
        let request = ri_range_request(3, &design());
        let mut buf = Vec::new();
        pleochroma_net::client::send_ri_range_request(&mut buf, &request).unwrap();
        let decoded: pleochroma_net::messages::ClientMessage =
            pleochroma_net::messages::read_control_message(&mut std::io::Cursor::new(buf)).unwrap();
        let pleochroma_net::messages::ClientMessage::RiRangeRequest(decoded) = decoded else {
            panic!("expected an RI range request");
        };
        assert_eq!(*decoded, request);
    }

    fn reply(request_id: u32, version: u32) -> RiRangeResponse {
        RiRangeResponse::Range(RiRangeResult {
            request_id,
            n_low: Some(1.63),
            n_high: None,
            threshold_version: version,
        })
    }

    /// A range is taken only for this request under these thresholds; an error reply, a stale
    /// version and a foreign request id fall short, a cancel reads as one.
    #[test]
    fn a_reply_is_a_range_only_for_this_request_and_thresholds() {
        let request = ri_range_request(5, &design());
        assert_eq!(
            reply_from(reply(5, THRESHOLD_VERSION), &request),
            RemoteReply::Range(RiRangeResult {
                request_id: 5,
                n_low: Some(1.63),
                n_high: None,
                threshold_version: THRESHOLD_VERSION,
            })
        );
        assert!(matches!(
            reply_from(reply(5, THRESHOLD_VERSION + 1), &request),
            RemoteReply::Failed(_)
        ));
        assert!(matches!(
            reply_from(reply(6, THRESHOLD_VERSION), &request),
            RemoteReply::Failed(_)
        ));
        assert_eq!(
            reply_from(RiRangeResponse::Cancelled { request_id: 5 }, &request),
            RemoteReply::Cancelled
        );
        let refused = reply_from(
            RiRangeResponse::Error(ErrorMsg {
                code: 5,
                message: "other thresholds".to_string(),
                request_id: Some(5),
            }),
            &request,
        );
        let RemoteReply::Refused(why) = refused else {
            panic!("an UNSUPPORTED_REQUEST reply is a per-design refusal");
        };
        assert!(
            why.contains("other thresholds") && why.contains('5'),
            "{why}"
        );
    }

    /// An error reply counts against the remote only when it says the remote is failing. A busy
    /// coordinator, a refused scene, a panic of the trace and other thresholds refuse this one
    /// design; a lost worker, a build mismatch and an unknown code are the remote failing.
    #[test]
    fn an_error_reply_is_a_refusal_only_for_the_per_design_codes() {
        let request = ri_range_request(5, &design());
        let answer = |code: u32| {
            reply_from(
                RiRangeResponse::Error(ErrorMsg {
                    code,
                    message: "x".to_string(),
                    request_id: Some(5),
                }),
                &request,
            )
        };
        for code in [
            error_codes::NO_RENDER_CAPACITY,
            error_codes::VALIDATION_FAILED,
            error_codes::TRACE_PANIC,
            error_codes::UNSUPPORTED_REQUEST,
        ] {
            assert!(
                matches!(answer(code), RemoteReply::Refused(_)),
                "code {code} refuses one design"
            );
        }
        for code in [
            error_codes::ALL_WORKERS_LOST,
            error_codes::BUILD_MISMATCH,
            error_codes::CONNECTION_LIMIT_REACHED,
            error_codes::PRODUCER_STALLED,
            9_999,
        ] {
            assert!(
                matches!(answer(code), RemoteReply::Failed(_)),
                "code {code} is the remote failing"
            );
        }
    }

    /// A loopback pair: the client end and the server end of one connection.
    fn loopback() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    /// The reply the worker sends is read back.
    #[test]
    fn read_reply_returns_what_the_worker_sends() {
        let (mut client, mut server) = loopback();
        let socket = client.try_clone().unwrap();
        pleochroma_net::messages::write_message(&mut server, &reply(1, THRESHOLD_VERSION)).unwrap();
        let cancel = AtomicBool::new(false);
        let response = read_reply(&mut client, &socket, &cancel).unwrap();
        assert_eq!(response, reply(1, THRESHOLD_VERSION));
    }

    /// A Cancel ends the wait at once, though the worker never answers: the read fails and the
    /// dispatcher is free.
    #[test]
    fn a_cancel_ends_a_wait_the_worker_never_answers() {
        let (mut client, _server) = loopback();
        let socket = client.try_clone().unwrap();
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let response = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(200));
                cancel.store(true, Ordering::Relaxed);
            });
            read_reply(&mut client, &socket, &cancel)
        });
        assert!(response.is_err(), "the shut-down socket ends the read");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the wait ended on the Cancel, not on a deadline"
        );
    }

    /// A read timeout (the reply deadline, set on the real stream) is an error, not a hang.
    #[test]
    fn a_reply_that_never_comes_times_out_as_an_error() {
        let (mut client, _server) = loopback();
        client
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        let socket = client.try_clone().unwrap();
        let cancel = AtomicBool::new(false);
        assert!(read_reply(&mut client, &socket, &cancel).is_err());
    }

    /// A raised Cancel is answered before any connection is tried.
    #[test]
    fn a_raised_cancel_is_answered_without_connecting() {
        let worker = WorkerSettings::default();
        let cancel = AtomicBool::new(true);
        assert_eq!(
            fetch_range_remote(&worker, &design(), &cancel),
            RemoteReply::Cancelled
        );
    }
}
