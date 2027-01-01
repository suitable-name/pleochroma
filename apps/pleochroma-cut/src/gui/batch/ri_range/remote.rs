//! One design's RI range on a remote worker: the request built from a resolved design and the
//! blocking round trip with its deadline and Cancel. `engine.rs` keeps the resolve and the store,
//! `remote_lane.rs` the dispatchers, and `gui::batch::remote_peer` what becomes of a design
//! without a range.
//!
//! It follows the tilt batch's `TILT_CURVES` dispatch: a fresh one-shot connection per request,
//! the stone and the design's material carried in a [`SceneState`] (planes, tools and frosted
//! planes as the tilt request carries them), one reply. It differs in two ways. The reply is
//! awaited under a deadline ([`REPLY_DEADLINE`]), since a wedged worker must not hold a dispatcher
//! (and so the batch) for ever. And a Cancel does not wait for the reply: the socket is shut
//! down, the worker sees the hang-up and stops tracing, and the dispatcher ends at once.
//!
//! A build from before the request was added to this protocol version is refused at the handshake
//! by the build-hash check, so it shows up here as a failed connection, which gives the remote up
//! for this batch (see `gui::batch::remote_peer`). Nothing here can break the batch.

use super::engine::ResolvedDesign;
use crate::{
    bridge::preview_render::{BATCH_TILT_LIGHTING_PRESET, PREVIEW_LIGHT_PITCH, PREVIEW_LIGHT_YAW},
    gui::batch::{
        remote_peer::{Shortfall, of_dial_error, of_error_reply},
        remote_phases::{Phases, connect, raised, watched},
    },
    gui::thread_start::refusal_sentence,
    settings::WorkerSettings,
};
use pleochroma::optics::{fluorescence::Fluorescence, raytracer::DEFAULT_MAX_BOUNCES};
use pleochroma_editor::ri_range::THRESHOLD_VERSION;
use pleochroma_net::{
    SceneState,
    client::ClientError,
    messages::{
        RiRangeRequest, RiRangeResponse, RiRangeResult,
        ri_range::{COORDINATOR_TRACE_TIMEOUT, COORDINATOR_WORKER_WAIT},
    },
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// A fixed request id for every dispatch: each one opens its OWN fresh one-shot connection, so
/// nothing is ever pipelined behind an unrelated request on the same socket (as for tilt curves).
const RI_RANGE_REQUEST_ID: u32 = 1;

/// How long a dispatcher waits for the worker's reply before it counts the request as lost. A
/// trace is about 350 poses, seconds to a minute on a worker; this is the backstop for a worker
/// that stopped answering.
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

/// What one remote request came to.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum RemoteReply {
    /// The worker traced the range.
    Range(RiRangeResult),
    /// The batch was cancelled while the request was out.
    Cancelled,
    /// No range came back; the [`Shortfall`] says why.
    Short(Shortfall),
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
/// reported as such; the caller decides whether it was asked for. An error reply is named by
/// [`of_error_reply`].
pub(super) fn reply_from(response: RiRangeResponse, request: &RiRangeRequest) -> RemoteReply {
    match response {
        RiRangeResponse::Range(result)
            if result.request_id == request.request_id
                && result.threshold_version == request.threshold_version =>
        {
            // A range that cannot be a range is never stored.
            match result.validate() {
                Ok(()) => RemoteReply::Range(result),
                Err(reason) => RemoteReply::Short(Shortfall::Lost(format!(
                    "the coordinator's range is not usable: {reason}"
                ))),
            }
        }
        RiRangeResponse::Range(result) => RemoteReply::Short(Shortfall::Lost(format!(
            "the coordinator answered request {} under thresholds version {}, not request {} \
             under {}",
            result.request_id,
            result.threshold_version,
            request.request_id,
            request.threshold_version
        ))),
        RiRangeResponse::Cancelled { .. } => RemoteReply::Cancelled,
        RiRangeResponse::Error(error) => RemoteReply::Short(of_error_reply(
            &error,
            request.scene.material.zoning.is_some(),
        )),
    }
}

/// Why a step of the request failed, once the watcher may have been what ended it: a Cancel, a
/// passed deadline or `short` (the step's own error).
fn shortfall(phases: &Phases<'_>, short: Shortfall) -> RemoteReply {
    phases
        .ended_by(short)
        .map_or(RemoteReply::Cancelled, RemoteReply::Short)
}

/// Asks `worker` to trace `design`'s range and waits for the answer.
///
/// It blocks until the worker answers, the one deadline of the whole request (connect, handshake,
/// send and reply) passes, or `cancel` is raised; `cancel` is also checked up front. A watcher
/// started before the connection is tried shuts the request's socket down on a Cancel or the
/// deadline in any phase (`gui::batch::remote_phases`); a TCP connect that has not produced a
/// socket yet ends within the connect timeout. Every shortfall (no connection, a refused
/// handshake, a worker without render capacity, a bad reply, an error reply, a timeout) is a
/// [`RemoteReply::Short`]; the dispatcher decides what to do with it.
pub(super) fn fetch_range_remote(
    worker: &WorkerSettings,
    design: &ResolvedDesign,
    cancel: &AtomicBool,
) -> RemoteReply {
    if cancel.load(Ordering::Relaxed) {
        return RemoteReply::Cancelled;
    }
    // One deadline for the whole request, started before the connection is tried.
    let deadline = Instant::now() + REPLY_DEADLINE;
    watched(&raised(cancel), deadline, |phases| {
        fetch_in_phases(worker, design, phases)
    })
    .unwrap_or_else(|error| {
        RemoteReply::Short(Shortfall::Unreachable(refusal_sentence(
            "The request could not be watched",
            &error,
        )))
    })
}

/// [`fetch_range_remote`]'s request, run under its watcher.
fn fetch_in_phases(
    worker: &WorkerSettings,
    design: &ResolvedDesign,
    phases: &Phases<'_>,
) -> RemoteReply {
    let (mut stream, welcome) = match connect(worker, phases) {
        Ok(connection) => connection,
        Err(error) => return shortfall(phases, of_dial_error(&error)),
    };
    // `tilt_curves` tracks `render.is_some()`: the worker can take render-feature requests.
    if !welcome.tilt_curves {
        return RemoteReply::Short(Shortfall::no_capacity());
    }
    let request = ri_range_request(RI_RANGE_REQUEST_ID, design);
    if let Err(error) = pleochroma_net::client::send_ri_range_request_for_peer(
        &mut stream,
        &request,
        welcome.zoning,
    ) {
        if matches!(error, ClientError::PeerLacksZoning) {
            return RemoteReply::Short(Shortfall::Refused(
                "the coordinator cannot take a material with color zones".to_owned(),
            ));
        }
        return shortfall(
            phases,
            Shortfall::Lost(format!("could not send the request: {error}")),
        );
    }
    // The per-read timeout is the backstop of a watcher that cannot run; the deadline is the rule.
    if let Err(error) = stream.sock.set_read_timeout(Some(REPLY_DEADLINE)) {
        return RemoteReply::Short(Shortfall::Lost(format!(
            "could not set the reply deadline: {error}"
        )));
    }
    let response = pleochroma_net::client::recv_ri_range_response(&mut stream);
    if phases.cancelled() {
        return RemoteReply::Cancelled;
    }
    match response {
        Ok(RiRangeResponse::Cancelled { .. }) => {
            RemoteReply::Short(Shortfall::Lost(
                "the coordinator cancelled the request".to_owned(),
            ))
        }
        Ok(response) => reply_from(response, &request),
        Err(error) => shortfall(
            phases,
            Shortfall::Lost(format!("no usable reply: {error}")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::remote_phases::tls_peer::TlsPeer;
    use pleochroma::{geometry::cuts::StandardGemCuts, optics::materials::GemMaterial};
    use pleochroma_net::messages::ErrorMsg;
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn ri_range_requires_a_watcher_before_connecting() {
        use crate::harness_support::{refuse_next_thread, take_thread_refusal};

        let worker = WorkerSettings::default();
        let design = design();
        let cancel = AtomicBool::new(false);
        let fault = refuse_next_thread("remote-watch");
        assert_eq!(
            fetch_range_remote(&worker, &design, &cancel),
            RemoteReply::Short(Shortfall::Unreachable(
                "The request could not be watched: the worker thread could not be created (refused by the UI harness).".to_owned(),
            ))
        );
        assert!(fault.reached());

        let fault = refuse_next_thread("remote-watch");
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(fetch_range_remote(&worker, &design, &cancel), RemoteReply::Cancelled);
        assert!(!fault.reached());
        assert!(take_thread_refusal("remote-watch"));
    }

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
            stamp: None,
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
        pleochroma_net::client::send_ri_range_request_for_peer(&mut buf, &request, true).unwrap();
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
            RemoteReply::Short(Shortfall::Lost(_))
        ));
        assert!(matches!(
            reply_from(reply(6, THRESHOLD_VERSION), &request),
            RemoteReply::Short(Shortfall::Lost(_))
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
        let RemoteReply::Short(Shortfall::Unfit(why)) = refused else {
            panic!("without color zones an UNSUPPORTED_REQUEST holds for every design");
        };
        assert!(
            why.contains("other thresholds") && why.contains('5'),
            "{why}"
        );
    }

    /// A range that cannot be a range (a non-finite bound, a bound out of 1..=10, `n_low`
    /// above `n_high`) is a failure, never a stored range. Removing the `validate()` call of
    /// `reply_from` turns each of these into `RemoteReply::Range`.
    #[test]
    fn a_reply_with_an_unusable_range_is_a_failure_and_a_usable_one_is_taken() {
        let request = ri_range_request(5, &design());
        let answer = |n_low: Option<f64>, n_high: Option<f64>| {
            reply_from(
                RiRangeResponse::Range(RiRangeResult {
                    request_id: 5,
                    n_low,
                    n_high,
                    threshold_version: THRESHOLD_VERSION,
                }),
                &request,
            )
        };
        for (n_low, n_high) in [
            (Some(f64::NAN), None),
            (Some(f64::INFINITY), None),
            (None, Some(f64::NEG_INFINITY)),
            (Some(0.5), None),
            (Some(1.9), Some(1.7)),
        ] {
            let RemoteReply::Short(Shortfall::Lost(why)) = answer(n_low, n_high) else {
                panic!("{n_low:?}..{n_high:?} must be refused");
            };
            assert!(why.contains("not usable"), "{why}");
        }
        assert!(matches!(
            answer(Some(1.6), Some(1.9)),
            RemoteReply::Range(_)
        ));
    }

    /// A coordinator that offers no render capacity is not asked.
    #[test]
    fn a_coordinator_without_render_capacity_is_unreachable() {
        let peer = TlsPeer::start_as(true, false);
        let cancel = AtomicBool::new(false);
        let reply = fetch_range_remote(peer.worker(), &design(), &cancel);
        assert_eq!(reply, RemoteReply::Short(Shortfall::no_capacity()));
        assert_eq!(peer.received(), Vec::<&str>::new());
    }

    /// A loopback pair: the client end and the server end of one connection.
    fn loopback() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        (client, server)
    }

    /// The reply wait of `fetch_in_phases`: the socket under the request's watcher, then the read.
    fn read_reply(
        client: &mut TcpStream,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<RiRangeResponse, pleochroma_net::client::ClientError> {
        watched(&raised(cancel), deadline, |phases| {
            phases.adopt(client);
            pleochroma_net::client::recv_ri_range_response(client)
        })
        .expect("the watcher starts")
    }

    /// The reply the worker sends is read back.
    #[test]
    fn read_reply_returns_what_the_worker_sends() {
        let (mut client, mut server) = loopback();
        pleochroma_net::messages::write_single_reply(&mut server, &reply(1, THRESHOLD_VERSION))
            .unwrap();
        let cancel = AtomicBool::new(false);
        let far = Instant::now() + Duration::from_secs(3600);
        let response = read_reply(&mut client, &cancel, far).unwrap();
        assert_eq!(response, reply(1, THRESHOLD_VERSION));
    }

    /// A raised Cancel ends the wait though the worker never answers: the watcher of `read_reply`
    /// shuts the socket down and the blocked read fails, so the dispatcher is free. The worker end
    /// stays open and silent and the client has no read timeout, so the only thing that can end
    /// the read is the watcher acting on the flag; the test needs no clock.
    #[test]
    fn a_cancel_ends_a_wait_the_worker_never_answers() {
        let (mut client, _server) = loopback();
        // A safety net only: a broken watcher then fails on the timeout below instead of hanging.
        client
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let cancel = AtomicBool::new(true);
        let far = Instant::now() + Duration::from_secs(3600);
        let response = read_reply(&mut client, &cancel, far);
        let error = response.expect_err("the shut-down socket ends the read");
        let timed_out = matches!(
            &error,
            pleochroma_net::client::ClientError::Net(pleochroma_net::messages::NetError::Framing(
                pleochroma_net::framing::FramingError::Io(io_error)
            )) if pleochroma_net::framing::is_read_timeout(io_error)
        );
        assert!(
            !timed_out,
            "the read ended on the read timeout, not on the cancel: {error}"
        );
    }

    /// A read timeout (the reply deadline, set on the real stream) is an error, not a hang.
    #[test]
    fn a_reply_that_never_comes_times_out_as_an_error() {
        let (mut client, _server) = loopback();
        client
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        let cancel = AtomicBool::new(false);
        let far = Instant::now() + Duration::from_secs(3600);
        assert!(read_reply(&mut client, &cancel, far).is_err());
    }

    /// The deadline is absolute. A deadline that has passed ends the
    /// wait on a silent worker through the watcher alone: the client has no read timeout (a stalled
    /// read is the only thing left) and Cancel is not raised, so only the deadline can end it.
    #[test]
    fn an_absolute_deadline_ends_a_wait_the_worker_never_answers() {
        let (mut client, _server) = loopback();
        let cancel = AtomicBool::new(false);
        let past = Instant::now();
        let error =
            read_reply(&mut client, &cancel, past).expect_err("the deadline shuts the socket down");
        let timed_out = matches!(
            &error,
            pleochroma_net::client::ClientError::Net(pleochroma_net::messages::NetError::Framing(
                pleochroma_net::framing::FramingError::Io(io_error)
            )) if pleochroma_net::framing::is_read_timeout(io_error)
        );
        assert!(!timed_out, "the read ended on the deadline: {error}");
    }

    /// A stopped request is reported by its cause: a Cancel as a
    /// cancel, a passed deadline as a failure naming the deadline, any other error as itself.
    #[test]
    fn a_step_that_failed_after_the_stop_is_reported_by_the_stop() {
        let far = Instant::now() + Duration::from_secs(3600);
        let cancel = AtomicBool::new(true);
        let io = || Shortfall::Unreachable("io".to_string());
        let cancelled = watched(&raised(&cancel), far, |phases| shortfall(phases, io()))
            .expect("the watcher starts");
        assert_eq!(cancelled, RemoteReply::Cancelled);
        let quiet = AtomicBool::new(false);
        let late = watched(&raised(&quiet), Instant::now(), |phases| {
            shortfall(phases, io())
        })
        .expect("the watcher starts");
        assert_eq!(
            late,
            RemoteReply::Short(Shortfall::Lost(
                "the request ran past its deadline (io)".to_string()
            ))
        );
        let plain = watched(&raised(&quiet), far, |phases| shortfall(phases, io()))
            .expect("the watcher starts");
        assert_eq!(plain, RemoteReply::Short(io()));
    }

    /// The connect step hands the server's `WELCOME` zoning to the send: a zoned material goes
    /// with its zones to a server that offers them and is not sent at all to one that does not.
    /// Fails when a constant takes the place of `welcome.zoning`.
    #[test]
    fn the_servers_zoning_offer_decides_what_an_ri_request_puts_on_the_wire() {
        for (offers, expected) in [(true, vec!["zones", "ri range"]), (false, Vec::new())] {
            let peer = TlsPeer::start(offers);
            let mut zoned = design();
            zoned.material = crate::gui::batch::test_zoning::zoned_diamond();
            let cancel = AtomicBool::new(false);
            let reply = fetch_range_remote(peer.worker(), &zoned, &cancel);
            if offers {
                assert!(
                    matches!(reply, RemoteReply::Short(Shortfall::Lost(_))),
                    "{reply:?}"
                );
            } else {
                assert_eq!(
                    reply,
                    RemoteReply::Short(Shortfall::Refused(
                        "the coordinator cannot take a material with color zones".to_string()
                    ))
                );
            }
            assert_eq!(peer.received(), expected, "server offers zoning: {offers}");
        }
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
