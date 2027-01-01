//! The viewer side of a render-capable (`worker`) build.
//!
//! `HELLO`/`WELCOME` with the full build-compatibility gate and the coordinator's render
//! advertisement, then [`super::requests::serve_requests`].

use super::{
    BUILD_MISMATCH_CODE, NO_RENDER_CAPACITY_CODE, handle_non_render_message,
    link::LinkSettings,
    read_library_message,
    requests::{RequestContext, serve_requests},
};
use crate::{
    assets::AssetCache,
    cli::ComputeMode,
    coordinator::{Coordinator, Registry, ViewerSession, viewer_render_capability},
    jobs::JobService,
    render_core,
    serve::{ConnectionTimeouts, library::LibraryHandle},
    stream_emit::{self, TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    handshake,
    messages::{
        Backend, ErrorMsg, Hello, Inbound, LOOPBACK_SERVER_PREFERENCE, NetError, PayloadEncoding,
        PeerRole, RenderCapability, Welcome, adaptive::PeerLink, negotiate,
    },
};
use std::{
    io::{Read, Write},
    sync::Arc,
};

/// Everything one viewer connection needs besides its stream.
pub struct ViewerContext<'a> {
    /// CPU tracer threads for the own lane (`0` = all cores).
    pub threads: usize,
    /// The process's shared GPU backend ([`GpuBackend::disabled`] without an own lane).
    pub gpu: &'a Arc<GpuBackend>,
    /// This connection's read-only library, opened by its first library request (never
    /// by a render, tilt, final-image, ping or asset message).
    pub db: &'a LibraryHandle,
    /// `--only-gpu`/`--only-cpu`/hybrid for the own lane.
    pub compute_mode: ComputeMode,
    /// This server's payload-encoding preference for the connection: what `WELCOME`
    /// announces as the connection's encoding (each frame's own header says what it carries).
    pub encodings: &'a [PayloadEncoding],
    /// How the connection's frames are compressed (`--payload-encoding`, the peer's
    /// identity and whether it is loopback). `None` pins every frame to the negotiated
    /// encoding without measuring anything.
    pub link: Option<LinkSettings>,
    /// `serve --render`: this machine renders requests itself.
    pub own_lane: bool,
    /// The coordinator's joined-worker registry (`None` without a worker port).
    pub registry: Option<&'a Arc<Registry>>,
    /// The role of the peer's client certificate (`None` for `--insecure-no-tls`).
    pub cert_role: Option<PeerRole>,
    /// The peer's address, named in the log line of a refusal; `None` for a test double.
    pub peer_addr: Option<std::net::SocketAddr>,
    /// A coordinator's viewer connection: the coordinator executing its requests and the
    /// viewer's identity for the one-active-job-per-viewer FIFO. `None` serves requests
    /// like a plain worker (own lane only; no `DisplayOnly`/`FinalImageRequest`).
    pub coordinator: Option<(&'a Arc<Coordinator>, String)>,
    /// The HDR asset cache; `None` refuses HDR scenes and advertises
    /// `RenderCapability::hdr = false`. On a coordinator this is the same cache its
    /// [`Coordinator`] holds jobs' maps through (`Coordinator::with_assets`).
    pub assets: Option<&'a AssetCache>,
    /// The durable job service; `None` refuses job requests (no own render lane).
    pub jobs: Option<&'a Arc<JobService>>,
    /// Called once the peer's `HELLO` was accepted (its role is right): the coordinator lists
    /// the connection then and not before. `None` lists nothing.
    pub admitted: Option<&'a dyn Fn()>,
    /// How the process serves batched previews (`None`: the default setup, the stream pipeline
    /// without a hub).
    pub batch: Option<&'a crate::serve::stream_hub::BatchSetup>,
    /// The time bounds of this connection (see [`ConnectionTimeouts`]): the listener's, or the
    /// production defaults for a connection a test drives by hand.
    pub timeouts: ConnectionTimeouts,
}

/// Handles one connection end to end, always on the CPU.
///
/// A thin wrapper around [`handle_connection_with_gpu`] passing
/// [`GpuBackend::disabled`], so this crate's own tests stay deterministic (tracing on
/// the CPU reference path) regardless of `--features gpu`. Uses
/// [`LOOPBACK_SERVER_PREFERENCE`] (raw payloads), what `serve` uses for a loopback peer.
///
/// # Errors
///
/// See [`handle_connection_with_gpu`].
pub fn handle_connection<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: S,
    threads: usize,
    db: &LibraryHandle,
) -> Result<(), NetError> {
    // `ComputeMode` is moot here: the disabled backend below declines every dispatch
    // regardless, so calibration is never attempted.
    handle_connection_with_gpu(
        stream,
        threads,
        &Arc::new(GpuBackend::disabled()),
        db,
        ComputeMode::OnlyCpu,
        &LOOPBACK_SERVER_PREFERENCE,
    )
}

/// Handles one connection end to end as a plain single worker.
///
/// An own render lane, no joined-worker registry, and no certificate role to check
/// (the caller already authenticated the peer, or this is a test double). Behaves as
/// `serve --render` does without a coordinator; see [`handle_viewer_connection`].
///
/// # Errors
///
/// See [`handle_viewer_connection`].
pub fn handle_connection_with_gpu<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: S,
    threads: usize,
    gpu: &Arc<GpuBackend>,
    db: &LibraryHandle,
    compute_mode: ComputeMode,
    encodings: &[PayloadEncoding],
) -> Result<(), NetError> {
    handle_viewer_connection(
        stream,
        &ViewerContext {
            threads,
            gpu,
            db,
            compute_mode,
            encodings,
            link: None,
            own_lane: true,
            registry: None,
            cert_role: None,
            peer_addr: None,
            coordinator: None,
            assets: None,
            jobs: None,
            admitted: None,
            batch: None,
            timeouts: ConnectionTimeouts::default(),
        },
    )
}

/// Handles one viewer connection end to end.
///
/// First the `HELLO`/`WELCOME` handshake: the role gate (viewer `HELLO` and, over TLS,
/// a viewer certificate -- see `crate::serve::handshake`), then the build-hash /
/// source-hash / protocol check ([`handshake::verify_compatible`]). A peer whose `HELLO`
/// reports [`handshake::UNKNOWN_BUILD_HASH`] (a library-only client) is paired as
/// library-only instead (see [`pair_as_library_only_if_unknown_build`]). Then
/// [`serve_requests`] until the peer closes.
///
/// `WELCOME.render` follows [`viewer_render_capability`]: `None`
/// without an own lane and without joined workers; the own lane's plain `Cpu`/`Gpu`
/// backend with `--render` and no workers; `Backend::Coordinator{..}` once workers
/// have joined. `ctx.encodings` is negotiated against the viewer's
/// `HELLO.accept_encodings` into `WELCOME.payload_encoding`.
///
/// Generic over `Read + Write` rather than `TcpStream` (see `crate::serve`'s module
/// docs).
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure. A validation failure or caught
/// tracing panic is NOT an error return -- see [`serve_requests`].
pub fn handle_viewer_connection<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: S,
    ctx: &ViewerContext<'_>,
) -> Result<(), NetError> {
    serve_viewer(stream, ctx, &ctx.timeouts.standing_replies())
}

fn serve_viewer<S, C>(
    mut stream: S,
    ctx: &ViewerContext<'_>,
    replies: &crate::serve::ReplyWrites<C>,
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
{
    let check = crate::serve::handshake::read_and_check_hello_within(
        &mut stream,
        PeerRole::Viewer,
        ctx.cert_role,
        ctx.timeouts.handshake,
    )?;
    // HELLO has arrived -- the pre-protocol deadline the accept loop applied to the raw
    // socket (`ctx.timeouts.handshake`) has done its job. Reads now wait at most
    // `ctx.timeouts.idle_read` for a peer's next message (each request loop re-arms it);
    // writes are bounded by the standing write timeout, so a peer that stops reading cannot hold
    // this thread and its connection slot for ever. Best-effort -- a failed call just leaves the
    // previous deadline in place.
    let _ = stream.set_read_timeout(Some(ctx.timeouts.idle_read));
    ctx.timeouts.arm_standing_write(&mut stream);
    let remote_hello = match check {
        crate::serve::handshake::HelloCheck::Accepted(hello) => hello,
        crate::serve::handshake::HelloCheck::Refused(refusal) => {
            crate::serve::handshake::send_refusal_to(&mut stream, replies, ctx.peer_addr, &refusal);
            return Ok(());
        }
    };
    // The `HELLO` is in and its role is right: the connection counts as connected now.
    if let Some(admitted) = ctx.admitted {
        admitted();
    }
    let local_hello = handshake::local_hello();

    if let Some(result) = pair_as_library_only_if_unknown_build(
        &mut stream,
        (&local_hello, &remote_hello),
        ctx.db,
        ctx.timeouts.idle_read,
        replies,
    ) {
        return result;
    }

    if let Err(incompatible) = handshake::verify_compatible(&local_hello, &remote_hello) {
        refuse_incompatible_handshake(
            &mut stream,
            replies,
            &local_hello,
            &remote_hello,
            incompatible,
        );
        return Ok(());
    }

    serve_compatible(stream, ctx, replies, (&local_hello, &remote_hello))
}

fn serve_compatible<S, C>(
    mut stream: S,
    ctx: &ViewerContext<'_>,
    replies: &crate::serve::ReplyWrites<C>,
    (local_hello, remote_hello): (&Hello, &Hello),
) -> Result<(), NetError>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
{
    let payload_encoding = negotiate(ctx.encodings, &remote_hello.accept_encodings);
    // One adaptive link per connection: the viewer's `HELLO` bounds what it may be sent.
    let link = ctx.link.as_ref().map_or_else(
        || Arc::new(PeerLink::fixed(payload_encoding)),
        |settings| settings.open(&remote_hello.accept_encodings),
    );
    // The own lane renders HDR scenes exactly when it has an asset cache.
    // On a coordinator the lane is read here, so what `WELCOME` says and the generation the
    // viewer's capability watch starts from are the same lane (it can be switched while the
    // connection is being set up).
    let live_lane = ctx
        .coordinator
        .as_ref()
        .map(|(coordinator, _)| coordinator.own_slot().state());
    let generation = live_lane.as_ref().map_or(0, |lane| lane.generation);
    let own = own_render_capability(ctx, live_lane.as_ref());
    let render = viewer_render_capability(
        own.as_ref(),
        ctx.registry.map(|registry| registry.capacity()),
        ctx.assets.is_some(),
    );
    // The grant is held to the end of this function: the router counts the connection among the
    // holders of a share until it ends.
    let (granted_credits, _credit_grant) = granted_batch_credits(ctx);
    let welcome = viewer_welcome(
        ctx,
        (local_hello, remote_hello),
        render.as_ref(),
        (payload_encoding, granted_credits),
    );
    replies.welcome(&mut stream, &welcome)?;

    // Zones a peer stashes belong to this connection only.
    let _zoning_guard = crate::serve::zoning::ConnectionGuard::new();

    let session = ctx
        .coordinator
        .as_ref()
        .map(|(coordinator, viewer)| ViewerSession {
            coordinator: Arc::clone(coordinator),
            viewer: Arc::from(viewer.as_str()),
            payload_encoding,
            link: Some(Arc::clone(&link)),
            advertised: render,
            own_capability: own,
            own_generation: Some(generation),
            timeouts: ctx.timeouts,
        });
    serve_requests(
        &mut stream,
        &RequestContext {
            threads: ctx.threads,
            gpu: ctx.gpu,
            db: Some(ctx.db),
            compute_mode: ctx.compute_mode,
            payload_encoding,
            link: Some(&link),
            own_lane: ctx.own_lane,
            session: session.as_ref(),
            assets: ctx.assets,
            jobs: ctx.jobs,
            // A viewer's requests are listed as running renders; a plain connection has no
            // identity key and shows as "Viewer".
            viewer: Some(
                ctx.coordinator
                    .as_ref()
                    .map_or("", |(_, viewer)| viewer.as_str()),
            ),
            batch: ctx.batch,
            timeouts: ctx.timeouts,
            granted_credits,
            #[cfg(feature = "adaptive-sampling")]
            frames: crate::render_core::live::ConnectionFrames::default(),
        },
    )
}

/// The `WELCOME` a viewer connection is answered with: the render advertisement `render`, the
/// connection's payload encoding and the batch credits it was granted.
fn viewer_welcome(
    ctx: &ViewerContext<'_>,
    (local_hello, remote_hello): (&Hello, &Hello),
    render: Option<&RenderCapability>,
    (payload_encoding, batch_credits): (PayloadEncoding, u16),
) -> Welcome {
    let welcome = Welcome::new(
        local_hello.build_hash,
        local_hello.source_hash,
        render.cloned(),
        true,
        // Shares the render gate; kept an explicit field (see `Welcome::tilt_curves`).
        render.is_some(),
        // A viewer is never registered; only the worker port hands out registrations.
        None,
        payload_encoding,
    );
    // Zoned scenes are traced by this machine's own lane or, on a coordinator, by its own
    // lane and its joined workers, which get the zones ahead of every chunk. A plain
    // worker without an own lane renders nothing. The bit is only sent back to a viewer that
    // carried it in its own HELLO.
    Welcome {
        zoning: remote_hello.zoning && (ctx.own_lane || ctx.coordinator.is_some()),
        batch_credits,
        ..welcome
    }
}

/// The own lane's render capability for this connection, or `None` when the lane renders nothing.
///
/// On a coordinator the lane state read once by the caller decides; otherwise the context's own
/// lane flag does. The own lane renders HDR scenes exactly when it has an asset cache.
fn own_render_capability(
    ctx: &ViewerContext<'_>,
    live_lane: Option<&crate::coordinator::OwnLaneState>,
) -> Option<RenderCapability> {
    live_lane.map_or_else(
        || {
            ctx.own_lane.then(|| RenderCapability {
                hdr: ctx.assets.is_some(),
                ..local_render_capability(ctx.gpu, ctx.threads)
            })
        },
        |lane| {
            lane.enabled.then(|| RenderCapability {
                hdr: ctx.assets.is_some(),
                ..local_render_capability(&lane.setup.gpu, lane.setup.threads)
            })
        },
    )
}

/// The batch credits this connection's `WELCOME` grants; the request loop admits batches
/// against the same number.
///
/// On a coordinator's viewer connection: the router's share for a new connection
/// ([`crate::coordinator::Router::grant_credits`], held by the caller until the connection ends),
/// and `0` when the coordinator has
/// no router (it has neither an own lane nor a worker port, so it renders nothing).
/// Otherwise `0` without an own lane (batches are refused there anyway) and else the
/// connection's share of the stream hub's credits.
fn granted_batch_credits(
    ctx: &ViewerContext<'_>,
) -> (u16, Option<crate::coordinator::CreditGrant>) {
    if let Some((coordinator, _)) = &ctx.coordinator {
        let grant = coordinator
            .batches()
            .map(crate::coordinator::Router::grant_credits);
        return (
            grant
                .as_ref()
                .map_or(0, crate::coordinator::CreditGrant::credits),
            grant,
        );
    }
    if !ctx.own_lane {
        return (0, None);
    }
    let credits = ctx.batch.map_or_else(
        || crate::serve::stream_hub::BatchSetup::default().credits_for_new_connection(),
        crate::serve::stream_hub::BatchSetup::credits_for_new_connection,
    );
    (credits, None)
}

/// This machine's own render capability.
///
/// The backend `gpu` will actually trace on (`Gpu` iff an adapter was genuinely acquired, decided
/// once so a worker never claims GPU while silently tracing on CPU), this build's limits. What a
/// plain worker's `WELCOME` advertises and what a `join`ing worker reports in its `HELLO`. `hdr` is
/// `false` here; a caller with an asset cache sets it.
///
/// `--only-cpu` shows up here as a disabled `gpu` (hence `Cpu`); a later per-request
/// decline still falls back silently, as documented in `gpu_backend`.
///
/// Gives a lost device its chance to come back first ([`GpuBackend::try_recover`], which
/// honours the backend's cool-down and attempt budget), so a connection made after a
/// recovery advertises the GPU again instead of the stale CPU fallback.
#[must_use]
pub fn local_render_capability(gpu: &GpuBackend, threads: usize) -> RenderCapability {
    let _ = gpu.try_recover();
    let backend = gpu.adapter_label().map_or_else(
        || Backend::Cpu {
            threads: u32::try_from(render_core::effective_thread_count(threads))
                .expect("a thread count fits u32"),
        },
        |adapter| Backend::Gpu { adapter },
    );
    RenderCapability {
        backend,
        max_pixels: validate::MAX_PIXELS,
        min_cadence_ms: stream_emit::MIN_CADENCE_FLOOR_MS,
        hdr: false,
    }
}

/// Logs why [`handshake::verify_compatible`] refused `local_hello`/`remote_hello` and writes an
/// `ErrorMsg` in place of `WELCOME`.
///
/// Best-effort, like [`super::refuse_for_capacity`].
pub fn refuse_incompatible_handshake<S: Write + TimeoutWrite, C: crate::blocks::clock::Clock>(
    stream: &mut S,
    replies: &crate::serve::ReplyWrites<C>,
    local_hello: &Hello,
    remote_hello: &Hello,
    incompatible: handshake::Incompatible,
) {
    let message = format!(
        "refusing to pair: this side build_hash={:02x?} protocol_version={}, peer build_hash={:02x?} \
         protocol_version={} ({incompatible})",
        local_hello.build_hash,
        local_hello.protocol_version,
        remote_hello.build_hash,
        remote_hello.protocol_version
    );
    tracing::warn!("{message}");
    let _ = replies.message(
        stream,
        "connection refusal",
        &ErrorMsg {
            code: BUILD_MISMATCH_CODE,
            message,
            // Refused before WELCOME -- no request exists yet.
            request_id: None,
        },
    );
}

/// Pairs `stream` as library-only when `remote_hello` understands this server's
/// protocol version but declares no `pleochroma` build at all
/// (`build_hash == handshake::UNKNOWN_BUILD_HASH`, e.g. a library-only client).
///
/// `Some` means this connection is now fully handled and the caller should return the
/// inner `Result` immediately; `None` means this peer is NOT a library-only downgrade
/// case, and the caller should continue on to the normal [`handshake::verify_compatible`]
/// gate (whose "an unknown build is never compatible" rule would otherwise refuse it).
fn pair_as_library_only_if_unknown_build<
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
>(
    stream: &mut S,
    (local_hello, remote_hello): (&Hello, &Hello),
    db: &LibraryHandle,
    idle: std::time::Duration,
    replies: &crate::serve::ReplyWrites<C>,
) -> Option<Result<(), NetError>> {
    if remote_hello.protocol_version != local_hello.protocol_version
        || remote_hello.build_hash != handshake::UNKNOWN_BUILD_HASH
    {
        return None;
    }
    // No radiance ever flows on a library-only pairing.
    let welcome = Welcome::new(
        local_hello.build_hash,
        local_hello.source_hash,
        None,
        true,
        false,
        None,
        PayloadEncoding::Raw,
    );
    Some(
        replies
            .message(stream, "WELCOME", &welcome)
            .and_then(|()| serve_library_only_connection(stream, db, idle, replies)),
    )
}

/// The library-only refusal text for a request of kind `name`.
fn no_render_capacity(name: &str) -> String {
    format!(
        "this connection was paired as library-only (HELLO reported no pleochroma build) and cannot \
         serve a {name}"
    )
}

/// Serves a peer whose `HELLO` reported [`handshake::UNKNOWN_BUILD_HASH`] after this
/// server has already sent it a `WELCOME` advertising no render capacity. Dispatches
/// `Cancel`/`Library`/`Ping`; a render, tilt or final-image request is refused with
/// [`NO_RENDER_CAPACITY_CODE`] instead of ever reaching the tracer.
///
/// # Errors
///
/// Returns [`NetError`] for a transport-level failure (including a connection that ends
/// inside a frame). `Ok(())` (not an error) for a clean EOF between messages, and for a
/// connection that sent nothing for `idle`, which is closed with a logged
/// reason.
fn serve_library_only_connection<
    S: Read + Write + TimeoutRead + TimeoutWrite,
    C: crate::blocks::clock::Clock,
>(
    stream: &mut S,
    db: &LibraryHandle,
    idle: std::time::Duration,
    replies: &crate::serve::ReplyWrites<C>,
) -> Result<(), NetError> {
    loop {
        let _ = stream.set_read_timeout(Some(idle));
        let Some(msg) = read_library_message(stream, replies, "a library-only connection", idle)?
        else {
            return Ok(());
        };
        // A request of any kind is refused in its own reply family with its id (a job upload's
        // payload is consumed first); a `PING` is answered, a payload frame nobody asked for
        // is consumed, the library is served. Nothing is dropped and nothing renders here.
        if let Inbound::Request(kind) = msg.inbound() {
            replies.refuse(
                stream,
                &msg,
                (NO_RENDER_CAPACITY_CODE, &no_render_capacity(kind.name)),
            )?;
        } else {
            handle_non_render_message(stream, &msg, Some(db), replies)?;
        }
    }
}

#[cfg(test)]
mod library_loop_tests {
    use super::*;
    use crate::test_support::wire::EndingWire;
    use std::io::ErrorKind;

    fn serve(bytes: Vec<u8>, end: Option<ErrorKind>) -> Result<(), NetError> {
        let db = LibraryHandle::absent(None);
        serve_library_only_connection(
            &mut EndingWire::new(bytes, end),
            &db,
            ConnectionTimeouts::default().idle_read,
            &ConnectionTimeouts::default().standing_replies(),
        )
    }

    #[test]
    fn viewer_welcome_and_both_handshake_refusals_end_at_the_reply_deadline() {
        use crate::{
            blocks::clock::Clock,
            test_support::{clock::ManualClock, trickle::TricklePeer},
        };
        use std::time::Duration;
        let bound = Duration::from_secs(5);
        let db = LibraryHandle::absent(None);
        let gpu = Arc::new(GpuBackend::disabled());
        let ctx = ViewerContext {
            threads: 1,
            gpu: &gpu,
            db: &db,
            compute_mode: ComputeMode::OnlyCpu,
            encodings: &LOOPBACK_SERVER_PREFERENCE,
            link: None,
            own_lane: true,
            registry: None,
            cert_role: None,
            peer_addr: None,
            coordinator: None,
            assets: None,
            jobs: None,
            admitted: None,
            batch: None,
            timeouts: ConnectionTimeouts::all(bound),
        };
        let mut bad_version = handshake::local_hello();
        bad_version.protocol_version += 1;
        let mut bad_build = handshake::local_hello();
        bad_build.build_hash[0] ^= 1;
        if bad_build.build_hash == handshake::UNKNOWN_BUILD_HASH {
            bad_build.build_hash[1] = 1;
        }
        let mut library = handshake::local_hello();
        library.build_hash = handshake::UNKNOWN_BUILD_HASH;
        for (hello, refused) in [
            (handshake::local_hello(), false),
            (bad_version, true),
            (bad_build, true),
            (library, false),
        ] {
            let clock = ManualClock::new();
            let start = clock.now();
            let mut input = Vec::new();
            pleochroma_net::messages::write_hello_message(&mut input, &hello).unwrap();
            let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), input);
            let replies = ctx.timeouts.standing_replies().on_clock(&clock);
            let result = serve_viewer(&mut peer, &ctx, &replies);
            if refused {
                result.expect("a refused connection closes after its best-effort reply");
            } else {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("deadline exceeded")
                );
            }
            assert_eq!(peer.taken, 5);
            assert_eq!(clock.now() - start, bound);
            assert_eq!(peer.write_timeout, Some(bound));
        }
    }

    /// Idle before a frame begins is a clean close; so is the peer closing between messages.
    /// Fails if the idle deadline is turned into an error, or the close into one.
    #[test]
    fn a_library_only_connection_that_sends_nothing_or_closes_ends_cleanly() {
        assert!(serve(Vec::new(), Some(ErrorKind::TimedOut)).is_ok());
        assert!(serve(Vec::new(), Some(ErrorKind::WouldBlock)).is_ok());
        assert!(serve(Vec::new(), None).is_ok());
    }

    /// A timeout after a frame's first byte (inside the prefix, or inside the payload) is an
    /// error, never an idle close. Fails if the loop goes back to counting any timeout as idle.
    #[test]
    fn a_timeout_inside_a_frame_on_a_library_only_connection_is_an_error() {
        // Two of the four prefix bytes, then the peer stalls.
        let error = serve(vec![9, 0], Some(ErrorKind::TimedOut)).unwrap_err();
        assert!(matches!(error, NetError::Framing(_)), "{error:?}");
        // A whole prefix announcing ten bytes, three of them sent, then the peer stalls.
        let mut partial = 10_u32.to_le_bytes().to_vec();
        partial.extend_from_slice(&[1, 2, 3]);
        assert!(serve(partial, Some(ErrorKind::TimedOut)).is_err());
    }
}
