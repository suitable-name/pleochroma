//! The `serve` subcommand -- the coordinator (renders itself only with `--render`;
//! viewers and joining workers on separate ports).
//!
//! Accepts `pleochroma_net` viewer connections over TCP and replies, and (on a `worker`
//! build) accepts joining render workers on a separate worker port.
//!
//! # What `serve` does
//!
//! - **Always** serves the read-only design-library protocol ([`library`], backed by
//!   [`pleochroma_vault`]) to viewers on `--bind` (default 7878).
//! - **With `--render`** (implied by `--only-gpu`/`--only-cpu`; `worker` builds only)
//!   renders viewers' `RenderRequest`s with its own CPU/GPU lane. Without it no GPU is
//!   acquired and no sample is traced here: **`serve` does not render by default.**
//! - **On `worker` builds** opens the worker port (`--worker-bind`, default 7880) where
//!   `pleochroma-worker join` workers dial in and register in the coordinator's
//!   `coordinator::Registry`; a viewer's request is then executed over them
//!   (and the own lane) by `coordinator::serve_render` and its siblings.
//!
//! `WELCOME.render` follows `coordinator::viewer_render_capability`: `None`
//! without `--render` and without joined workers (a library-only remote to the GUI),
//! the own lane's plain `Cpu`/`Gpu` backend with `--render` alone, and
//! `Backend::Coordinator{workers, threads, gpus}` as soon as a worker has joined.
//!
//! # Ports and trust
//!
//! Viewers use 7878 plus the viewer enrollment listener 7879; workers use 7880 plus the
//! worker enrollment listener 7881 ([`crate::enroll`]). Each TLS listener checks its own
//! client-certificate role and its own allowlist (`allowlist-viewers.txt`,
//! `allowlist-workers.txt`; see `crate::pki::role` and [`tls`]); the `HELLO` gate
//! ([`handshake`]) refuses a mismatched role with `ROLE_REFUSED`.
//!
//! **Remote administration** (off unless `--allow-remote-admin`) shares the viewer port: a
//! monitor or admin certificate, listed in `allowlist-monitors.txt` or `allowlist-admins.txt`,
//! whose `HELLO` role matches its certificate, gets an administration session
//! ([`crate::admin`]) instead of the viewer handler. Off, such a `HELLO` is refused with "remote administration is not available".
//!
//! **The library protocol sits behind the exact same mutual-TLS authentication as the
//! render protocol -- there is no separate check.** Both are message variants read off
//! the same already-authenticated stream.
//!
//! # TLS
//!
//! Connection handlers are generic over `Read + Write` and never name `TcpStream`
//! directly; only [`tls::accept_tls`] wraps an accepted socket in
//! `rustls::StreamOwned<ServerConnection, PreHelloSocket>`. Mutual TLS answers "may this peer
//! talk to me at all", a different question from
//! `pleochroma_net::handshake::verify_compatible`'s physics-compatibility check. TLS
//! validates the certificate chain only; the role and allowlist check in
//! [`tls::accept_tls`] is the actual authorization decision (no CRL/OCSP, just a
//! fingerprint list). `--trust-any-client-cert` skips the allowlists (never the role
//! check) and must be an explicit flag. `--insecure-no-tls` skips TLS entirely, is
//! refused on a non-loopback `--bind`, disables the worker port and enrollment, and
//! every such connection logs a warning.
//!
//! # Robustness
//!
//! - Every `RenderRequest`/`LibraryRequest` is validated defensively; failures get an
//!   `Error`/`NotFound` reply, not a dropped connection.
//! - Tracing runs inside `catch_unwind` (worker builds); the accept loop wraps the
//!   whole per-connection handler in a second `catch_unwind` as backstop.
//! - Every listener binds to loopback only unless `--allow-remote` is passed,
//!   independent of TLS.
//! - An authenticated client can still ask for an absurd render or search:
//!   `crate::validate`'s caps bound the former, and `SEARCH_RESULT_CAP` (1000 rows)
//!   bounds the latter.
//! - Every accepted connection gets `TCP_NODELAY` and TCP keepalive best-effort (see
//!   [`tune_accepted_socket`]), and ONE [`HANDSHAKE_TIMEOUT`] deadline for the TLS handshake
//!   and the first `HELLO` together (slowloris; it lives in the socket under the TLS stream,
//!   see `pre_hello_socket`), cleared by the connection handler once `HELLO` arrives.
//! - `--max-connections` (default 64, see [`ConnectionLimiter`]) bounds AUTHENTICATED
//!   connections, counted separately for viewers and joined workers. A connection over
//!   the cap is still accepted and given a definitive `<- ERROR` refusal
//!   ([`connection::refuse_for_capacity`]). For TLS the real slot is acquired only AFTER
//!   [`tls::accept_tls`] succeeds; a second, wider limiter (see
//!   [`limiter::PRE_AUTH_HANDSHAKE_MULTIPLIER`]) bounds bare, not-yet-authenticated
//!   connections in flight, refused silently, and never larger than a sixteenth of the
//!   process's descriptor limit. A per-source cap on those (`--max-preauth-per-ip`, default 8;
//!   an IPv6 source is its /64 prefix; checked first so one source cannot take the wider
//!   cap's slots) closes an over-cap connection at once with a logged reason. Both
//!   pre-authentication counts ([`pre_auth::PreAuthGate`], one per listener) are released as
//!   soon as [`tls::accept_tls`] succeeds, so an authenticated connection counts only
//!   against `--max-connections`. A certificate of the other port's role is refused
//!   (`ROLE_REFUSED`) before it takes a real slot. On the viewer port one certificate holds at
//!   most a quarter of `--max-connections` (never fewer than eight, the peak of one Cut plus a reconnect
//!   overlap, and never more than the cap), and an eighth of them
//!   are kept back for monitor and administrator sessions
//!   ([`limiter::ConnectionLimiter::try_acquire_for`]); a connection over its certificate's
//!   share is refused with the capacity code and a text that names the certificate.

use std::{
    net::{SocketAddr, TcpListener},
    sync::Arc,
    time::Duration,
};

#[cfg(feature = "worker")]
use crate::coordinator;
use crate::{
    cli::ServeArgs,
    control::{
        api::{ControlParts, ControlState},
        events::EventHub,
        shutdown::{ConnectionSet, Latch, ListenerStop},
        status::ServeInfo,
        table::ConnectionTable,
    },
    enroll,
};

mod accept;
mod access_glue;
mod addresses;
mod connection;
pub(crate) mod handshake;
pub mod library;
mod lifecycle;
mod limiter;
mod pre_auth;
mod pre_hello_socket;
mod refusal_log;
mod settings_sink;
pub use settings_sink::SettingsSink;
#[cfg(feature = "worker")]
mod analysis;
#[cfg(feature = "worker")]
mod no_thread;
pub(crate) mod live_access;
mod live_parts;
#[cfg(feature = "worker")]
pub(crate) mod live_render;
#[cfg(feature = "worker")]
mod pattern_score;
#[cfg(feature = "worker")]
mod ri_range;
mod socket;
mod start_watch;
mod timeouts;
// The process-wide streaming GPU hub of batched previews (see its own doc comment).
#[cfg(feature = "worker")]
pub(crate) mod stream_hub;
#[cfg(feature = "worker")]
mod tilt;
mod tls;
// The GPU shader warm-up of a render computer (see its own doc comment).
#[cfg(feature = "worker")]
pub(crate) mod warmup;
// Zones received over the wire (see its own doc comment).
#[cfg(feature = "worker")]
mod worker_side;
#[cfg(feature = "worker")]
pub(crate) mod zoning;
// These tests drive a real render round trip and need the `worker` feature.
// `library`'s own tests cover the library protocol unconditionally.
// `pub(crate)` so other test modules (the coordinator's) share its temp-dir helper.
#[cfg(all(test, feature = "worker"))]
mod reply_deadline_tests;
#[cfg(all(test, feature = "worker"))]
pub(crate) mod tests;

pub use lifecycle::{
    DEFAULT_SHUTDOWN_DEADLINE, ShutdownHandle, ShutdownReport, StartingServe, run_until,
    start_background,
};

// The window's tests hold a start in flight with it.
#[cfg(all(test, feature = "gui"))]
pub(crate) use lifecycle::spawn_start;

#[cfg(feature = "worker")]
pub(crate) use connection::refuse_for_capacity;
// For the stream emitter, which answers what arrives while a render streams and puts the
// connection's standing write bound back afterwards.
#[cfg(feature = "worker")]
pub(crate) use connection::{LibraryMode, answer_in_flight};
pub use limiter::{ConnectionLimiter, ConnectionSlot};
#[cfg(feature = "worker")]
pub(crate) use limiter::{SlotClass, SlotRefusal};
pub use timeouts::{ConnectionTimeouts, ReplyWrites};
// The default of each bound, for the listeners that keep a constant (`crate::enroll`, the job
// service) and for the tests that pin them.
pub(crate) use timeouts::HANDSHAKE_TIMEOUT;
#[cfg(all(test, feature = "worker"))]
pub(crate) use timeouts::STANDING_WRITE_TIMEOUT;
// Ungated (unlike the `worker`-only re-exports below): `crate::enroll`'s listener runs in every
// build, and puts the same pre-HELLO deadline under its own TLS stream.
use access_glue::{Discovery, initial_switches, install_trust, start_viewer_enrollment};
pub(crate) use pre_auth::PreAuthGate;
pub(crate) use pre_hello_socket::PreHelloSocket;
pub(crate) use refusal_log::pre_auth_refusals;
pub(crate) use socket::{DeadlineIo, bind_listener};
#[cfg(feature = "worker")]
pub(crate) use socket::{apply_handshake_timeout, tune_accepted_socket};
use start_watch::{prepare_transport, start_discovery};
pub(crate) use tls::Auth;
// For `certs`' tests, which run real handshakes through this config.
pub(crate) use tls::TlsStream;
#[cfg(feature = "worker")]
pub(crate) use tls::accept_tls;
#[cfg(test)]
pub(crate) use tls::server_config_with_resolver;

#[cfg(not(feature = "worker"))]
pub use connection::handle_connection;
#[cfg(feature = "worker")]
pub(crate) use connection::{
    LinkSettings, RequestContext, is_loopback_peer, local_render_capability,
    refuse_incompatible_handshake, serve_requests,
};
#[cfg(feature = "worker")]
pub use connection::{handle_connection, handle_connection_with_gpu};
// The batch session and its pipeline, for the coordinator's batch router (a plain worker's
// connections use them through `connection::requests`).
#[cfg(feature = "worker")]
pub(crate) use connection::{
    BatchPipeline, Outgoing, Pipeline, PipelineEnv, QueuedBatch, check_item, serve_batch_session,
};
#[cfg(feature = "worker")]
pub(crate) use handshake::{
    HelloCheck, read_and_check_hello, refuse_for_certificate_cap, refuse_wrong_certificate_role,
    send_refusal_to,
};
#[cfg(feature = "worker")]
pub(crate) use pattern_score::{
    handle_pattern_score_request, version_refusal as pattern_version_refusal,
};
// For the coordinator's test of a forwarded pattern score.
#[cfg(all(test, feature = "worker"))]
pub(crate) use pattern_score::measure_request;
#[cfg(feature = "worker")]
pub(crate) use ri_range::handle_ri_range_request;
#[cfg(feature = "worker")]
pub(crate) use socket::payload_preference_for;
#[cfg(feature = "worker")]
pub(crate) use tilt::{CancelPoll, handle_tilt_curves_request, poll_for_cancel};

/// Everything a running `serve` offers its control layer: the listening addresses, the joined
/// workers and jobs, the pairing and device API (see [`crate::control::api`]) and the status.
///
/// It is shared (`Arc`) between the [`ServeHandle`] and the viewer accept loop, so a remote
/// administration session ([`crate::admin`]) acts through exactly the methods the coordinator
/// window uses. A `ServeHandle` derefs to it, so `handle.viewer_addr` and `handle.revoke(..)`
/// reach these fields and methods directly.
pub struct ServeCore {
    /// The viewer listener (`--bind`).
    pub viewer_addr: SocketAddr,
    /// The viewer enrollment listener as it was when `serve` started (`None`: pairing was off).
    /// The Allow pairing switch closes and opens it while the coordinator runs: for the
    /// address that runs now use [`Self::current_viewer_enroll_addr`].
    pub viewer_enroll_addr: Option<SocketAddr>,
    /// The worker port as it was when `serve` started (`worker` builds with TLS and without
    /// `--no-workers`). See [`Self::current_worker_addr`].
    pub worker_addr: Option<SocketAddr>,
    /// The worker enrollment listener as it was when `serve` started. See
    /// [`Self::current_worker_enroll_addr`].
    pub worker_enroll_addr: Option<SocketAddr>,
    /// The joined-worker registry, present whenever the coordinator has TLS (a worker port that
    /// is switched off simply has no worker in it).
    #[cfg(feature = "worker")]
    pub registry: Option<Arc<coordinator::Registry>>,
    /// The access switches: Allow pairing, Announce, Accept render computers and Accept any
    /// certificate, which take effect while the coordinator runs.
    pub(crate) access: Arc<live_access::LiveAccess>,
    /// The coordinator's job execution state (always present on `worker` builds).
    #[cfg(feature = "worker")]
    pub coordinator: Option<Arc<coordinator::Coordinator>>,
    /// Pairing codes, device removal and renaming, and the event stream (see
    /// [`crate::control::api`]).
    pub(crate) control: ControlState,
    /// What this `serve` was started with that the status reports (see
    /// [`crate::control::status`]).
    pub(crate) info: ServeInfo,
    /// The job service, the stream hub and the warm-up of the own lane, made when the lane is
    /// first on. [`Self::job_admin`] reads every owner's jobs from it.
    #[cfg(feature = "worker")]
    pub(crate) live: Arc<live_render::LiveRender>,
    /// Where this coordinator's settings changes go (see [`SettingsSink`]): decided when it
    /// starts, asked by the remote administration session that applies a patch.
    settings_sink: std::sync::Mutex<SettingsSink>,
    /// The last status snapshot, built by the refresher thread (see
    /// [`crate::control::status::latest`]).
    status_board: crate::control::status::StatusBoard,
}

// The accessors of the access switches (`current_*_addr`, `running_info`,
// `set_accept_any_certificate`) are in `access_glue`.
impl ServeCore {
    /// The board of the last status snapshot.
    pub(crate) const fn status_board(&self) -> &crate::control::status::StatusBoard {
        &self.status_board
    }

    /// Every owner's jobs, for the coordinator window: `None` while the own lane has never been
    /// on (no job service exists then) or when the job folder cannot be opened.
    #[cfg(feature = "worker")]
    #[must_use]
    pub(crate) fn job_admin(&self) -> Option<Arc<crate::control::jobs::JobAdmin>> {
        self.live.admin()
    }
}

/// What [`start`] brought up.
///
/// Every listener's actual bound address (useful with port `0`) and, on `worker`
/// builds, the coordinator's joined-worker registry (both through [`ServeCore`], which this
/// derefs to). The listeners run on background threads; [`Self::wait`] blocks on the viewer
/// accept loop.
pub struct ServeHandle {
    /// What the control layer and the remote administration sessions share.
    core: Arc<ServeCore>,
    /// Raised when the viewer accept loop thread has ended.
    viewer_exit: Latch,
    lifecycle: Arc<lifecycle::Lifecycle>,
}

impl std::ops::Deref for ServeHandle {
    type Target = ServeCore;

    fn deref(&self) -> &ServeCore {
        &self.core
    }
}

impl Drop for ServeHandle {
    /// Shuts `serve` down when the handle goes away, so its ports are free again and no listener
    /// thread outlives its owner (a test that panics, a window that drops its coordinator).
    ///
    /// A shutdown that already ran returns at once with its report; one that is still running in
    /// another call is waited for, no longer than the deadline.
    fn drop(&mut self) {
        let _ = self
            .lifecycle
            .shutdown(lifecycle::DEFAULT_SHUTDOWN_DEADLINE);
    }
}

impl ServeHandle {
    /// The shared part of this `serve`, for threads that outlive a borrow of the handle.
    #[must_use]
    pub const fn core(&self) -> &Arc<ServeCore> {
        &self.core
    }

    /// Blocks until the viewer accept loop ends: forever, until [`Self::shutdown`] (or a
    /// [`ShutdownHandle`]) stops it.
    pub fn wait(self) {
        self.viewer_exit.wait();
    }

    /// A cloneable handle that can shut this `serve` down from another thread.
    #[must_use]
    pub fn shutdown_handle(&self) -> ShutdownHandle {
        ShutdownHandle::new(Arc::clone(&self.lifecycle))
    }

    /// Shuts `serve` down: stops every listener (so the ports are free again), closes the
    /// connections, stops the job service and waits up to `deadline` for the threads.
    ///
    /// See the `lifecycle` module doc comment for the order and for what survives a timeout.
    #[must_use]
    pub fn shutdown(&self, deadline: Duration) -> ShutdownReport {
        self.shutdown_handle().shutdown(deadline)
    }
}

/// Brings up every listener `args` asks for and returns without blocking.
///
/// Refuses a non-loopback bind address (viewer, worker or enrollment) unless
/// `args.allow_remote` is set, independent of TLS. Builds the mutual-TLS server config
/// from `args.ca`/`args.cert`/`args.key` (required unless `args.transport` is `InsecureNoTls`),
/// pre-loading the viewer allowlist to fail fast on a bad path (the per-connection check
/// re-reads it every time). Preflights the library database once; one that cannot be
/// opened is a warning, not an error: the coordinator then runs without a library and
/// answers library requests with a plain "no library" error. `worker` builds
/// acquire this process's `GpuBackend` only for `--render` without `--only-cpu`; open
/// the worker port with its own limiter, registry and liveness thread; and start the
/// worker enrollment listener.
///
/// # Errors
///
/// A human-readable message if an address doesn't parse or is non-loopback without
/// `--allow-remote`, if `--insecure-no-tls` is combined with a non-loopback bind, if TLS
/// is enabled but `--ca`/`--cert`/`--key` are missing or unloadable, if an allowlist
/// can't be loaded, or if a bind fails. A failed start stops whatever it had already
/// started.
pub fn start(args: &ServeArgs) -> Result<ServeHandle, String> {
    start_inner(
        args,
        #[cfg(feature = "worker")]
        coordinator::LivenessConfig::default(),
        ConnectionTimeouts::default(),
        SettingsSink::of_process(),
        Discovery::Setting,
        None,
    )
}

/// [`start`] for a headless coordinator whatever this process has loaded: its settings sink is
/// [`SettingsSink::LiveOnly`] from the first step on, so its start writes no settings file (the
/// test fixtures that run beside a test with a loaded store).
///
/// # Errors
///
/// See [`start`].
#[cfg(test)]
pub(crate) fn start_headless(args: &ServeArgs) -> Result<ServeHandle, String> {
    start_inner(
        args,
        #[cfg(feature = "worker")]
        coordinator::LivenessConfig::default(),
        ConnectionTimeouts::default(),
        SettingsSink::LiveOnly,
        Discovery::Setting,
        None,
    )
}

/// [`start_headless`] that announces through `announcer` whatever the discovery setting and the
/// viewer address are: the test of what is already served when the announcement starts.
///
/// # Errors
///
/// See [`start`].
#[cfg(all(test, feature = "worker"))]
pub(crate) fn start_with_announcer(
    args: &ServeArgs,
    announcer: crate::certs::AnnouncerFactory,
) -> Result<ServeHandle, String> {
    start_inner(
        args,
        coordinator::LivenessConfig::default(),
        ConnectionTimeouts::default(),
        SettingsSink::LiveOnly,
        Discovery::Factory(announcer),
        None,
    )
}

/// [`start`] with a custom joined-worker liveness schedule and short connection bounds -- for
/// the real-socket tests of the handshake, idle and write timeouts, which cannot wait the
/// production seconds, and of a silent worker dropped in milliseconds rather than 30 s.
///
/// # Errors
///
/// See [`start`].
#[cfg(all(any(test, feature = "test-support"), feature = "worker"))]
pub(crate) fn start_with_timeouts(
    args: &ServeArgs,
    liveness: coordinator::LivenessConfig,
    timeouts: ConnectionTimeouts,
) -> Result<ServeHandle, String> {
    start_inner(
        args,
        liveness,
        timeouts,
        SettingsSink::of_process(),
        Discovery::Setting,
        None,
    )
}

/// Starts a coordinator whose settings go to `sink`, decided once before anything else starts
/// (the certificate step of the start already follows it).
fn start_inner(
    args: &ServeArgs,
    #[cfg(feature = "worker")] liveness: coordinator::LivenessConfig,
    timeouts: ConnectionTimeouts,
    sink: SettingsSink,
    discovery: Discovery,
    on_pairing_accept: Option<enroll::AcceptHook>,
) -> Result<ServeHandle, String> {
    let mut lifecycle = lifecycle::Lifecycle::new();
    let started = start_parts(
        args,
        #[cfg(feature = "worker")]
        liveness,
        timeouts,
        sink,
        discovery,
        on_pairing_accept,
        &mut lifecycle,
    );
    match started {
        Ok(started) => Ok(ServeHandle {
            core: started.core,
            viewer_exit: started.viewer_exit,
            lifecycle: Arc::new(lifecycle),
        }),
        Err(message) => {
            // Whatever was already listening is stopped, so a retry finds the ports free.
            let _ = lifecycle.shutdown(Duration::from_secs(2));
            Err(message)
        }
    }
}

/// What [`start_parts`] brought up, before it becomes a [`ServeHandle`].
struct Started {
    core: Arc<ServeCore>,
    viewer_exit: Latch,
}

/// Bind the viewer listener and report the address selected for an ephemeral port.
fn bind_viewer(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    transport: &tls::Transport,
) -> Result<(TcpListener, SocketAddr), String> {
    let listener =
        socket::bind_listener(bind_addr).map_err(|e| format!("failed to bind {bind_addr}: {e}"))?;
    let viewer_addr = listener
        .local_addr()
        .map_err(|e| format!("viewer listener bound but local_addr() failed: {e}"))?;
    tracing::info!(
        "pleochroma-worker serve: protocol v{}, viewers on {viewer_addr} ({}; {})",
        pleochroma_net::messages::PROTOCOL_VERSION,
        addresses::transport_summary(transport),
        capability_summary(args),
    );
    Ok((listener, viewer_addr))
}

/// Connect the worker side to shutdown and the shared stream of coordinator events.
#[cfg(feature = "worker")]
fn register_worker(
    lifecycle: &mut lifecycle::Lifecycle,
    worker: &WorkerSide,
    render: &accept::RenderSetup,
    hub: &EventHub,
) {
    lifecycle.set_registry(worker.registry.clone());
    lifecycle.set_render(Arc::clone(&render.live));
    if let Some(registry) = &worker.registry {
        worker_side::publish_worker_events(registry, hub);
    }
}

fn start_parts(
    args: &ServeArgs,
    #[cfg(feature = "worker")] liveness: coordinator::LivenessConfig,
    timeouts: ConnectionTimeouts,
    sink: SettingsSink,
    discovery: Discovery,
    on_pairing_accept: Option<enroll::AcceptHook>,
    lifecycle: &mut lifecycle::Lifecycle,
) -> Result<Started, String> {
    let (bind_addr, _) = addresses::checked_listener_addrs(args)?;
    let (transport, watch_parts) = prepare_transport(args, bind_addr, sink)?;
    let db_path = socket::resolve_library_db_path(args);
    let library_opening = library_available(args, &db_path);
    let library_present = library_opening.is_ok();
    let limiter = ConnectionLimiter::new(args.max_connections);
    let pre_auth = PreAuthGate::from_args(args);

    let (listener, viewer_addr) = bind_viewer(args, bind_addr, &transport)?;

    // One hub and one table from here on, so the worker port registers its connections in
    // the same table as the viewer port and everything publishes into the same stream.
    let hub = EventHub::new();
    let table = ConnectionTable::new(hub.clone());
    // Without TLS there is no address watch, and so no announcement.
    let announce = watch_parts
        .is_some_and(|parts| start_discovery(parts, args, viewer_addr, discovery, &hub, lifecycle));

    let viewer_auth = match &transport {
        tls::Transport::Tls { auth, .. } => Some(auth.clone()),
        tls::Transport::Insecure => None,
    };
    let viewer_registry =
        start_viewer_enrollment(args, bind_addr, &transport, lifecycle, on_pairing_accept)?;

    #[cfg(feature = "worker")]
    let (worker, render) = worker_side::start_worker_side(
        args, bind_addr, &transport, liveness, &db_path, lifecycle, &table,
    )?;
    #[cfg(not(feature = "worker"))]
    let worker = WorkerSide::default();
    #[cfg(feature = "worker")]
    register_worker(lifecycle, &worker, &render, &hub);

    let connections = ConnectionSet::new();
    install_trust(args, &transport, &worker, &table, lifecycle);
    // A `worker` build still reads `worker` below; a library-only build is done with it here.
    #[cfg(feature = "worker")]
    let enroll_registry = worker.enroll_registry.clone();
    #[cfg(not(feature = "worker"))]
    let enroll_registry = worker.enroll_registry;
    let control = ControlState::with_table(
        ControlParts::from_args(args, viewer_auth.as_ref(), viewer_registry, enroll_registry),
        hub,
        table,
    )?;
    // Opens what the settings ask for (the enrollment listeners and the worker port), now that
    // the control layer can cancel codes and the activity feed exists.
    let access = Arc::clone(lifecycle.access());
    access.attach_control(control.clone());
    access.start(initial_switches(args, &transport))?;
    let addrs = access.addrs();
    #[cfg(feature = "worker")]
    render.live.attach_control(&control);
    let info = ServeInfo::new(args, db_path.clone(), library_present, announce)
        .with_library_problem(library_opening.err().flatten());
    #[cfg(feature = "worker")]
    let info = info.with_asset_cache(render.assets.as_deref());
    // What the control API and the remote administration sessions share with the handle.
    let core = Arc::new(ServeCore {
        viewer_addr,
        viewer_enroll_addr: addrs.viewer_enroll,
        worker_addr: addrs.worker,
        worker_enroll_addr: addrs.worker_enroll,
        access,
        #[cfg(feature = "worker")]
        registry: worker.registry.clone(),
        #[cfg(feature = "worker")]
        coordinator: worker.coordinator,
        control: control.clone(),
        info,
        #[cfg(feature = "worker")]
        live: Arc::clone(&render.live),
        settings_sink: std::sync::Mutex::new(sink),
        status_board: crate::control::status::StatusBoard::default(),
    });
    crate::control::status::start_refresher(&core)?;
    let shared = Arc::new(accept::ViewerListener {
        transport,
        limiter,
        pre_auth,
        db_path,
        library_present,
        max_connections: args.max_connections,
        connections: connections.clone(),
        table: control.table(),
        core: Arc::clone(&core),
        timeouts,
        #[cfg(feature = "worker")]
        render,
    });
    let viewer_exit = spawn_viewer_accept(listener, shared, lifecycle)?;
    lifecycle.add_connections("viewer connections", connections);
    // Only now, with the accept loop running, is the port announced on the network.
    if announce {
        lifecycle.access().start_announcement();
    }

    Ok(Started { core, viewer_exit })
}

/// Whether the design library can be served: `false` for "rendering only"
/// (`Library::None`), and `false` (with a logged reason) when the file cannot be opened.
///
/// A library that cannot be opened is not a failed start: the coordinator runs without one and
/// answers library requests with a plain "no library" error. `db_path` still anchors the asset
/// cache and the job directory. A library that opens now but breaks later is handled per
/// request by `LibraryHandle`.
///
/// The `Err` is why it did not open, in plain words, for the status. An opened library is
/// counted here, once: the status shows that count (see [`crate::control::library_count`]).
fn library_available(args: &ServeArgs, db_path: &std::path::Path) -> Result<(), Option<String>> {
    if args.no_library() {
        tracing::info!("pleochroma-worker serve: no design library (rendering only)");
        return Err(None);
    }
    match socket::open_library_database(db_path) {
        Ok(database) => {
            crate::control::library_count::record_start(
                db_path,
                crate::control::library_count::count_of(&database),
            );
            drop(database);
            Ok(())
        }
        Err(message) => {
            tracing::warn!(
                "pleochroma-worker serve: starting without a design library ({message})"
            );
            Err(Some(message))
        }
    }
}

/// Starts the viewer accept loop on its own thread and registers it with `lifecycle`. Returns
/// the latch raised when the loop has ended.
fn spawn_viewer_accept(
    listener: TcpListener,
    shared: Arc<accept::ViewerListener>,
    lifecycle: &mut lifecycle::Lifecycle,
) -> Result<Latch, String> {
    let viewer_stop = ListenerStop::new();
    let viewer_exit = Latch::new();
    let exit_guard = viewer_exit.exit_guard();
    let loop_stop = viewer_stop.clone();
    crate::blocks::thread_start::spawn_named("serve-viewer-accept", move || {
        let _exit = exit_guard;
        accept::run_accept_loop(&listener, &shared, &loop_stop);
        // Closed here, before `_exit` raises the latch: whoever waits for the loop's end
        // (shutdown) may reuse or probe the port at once.
        drop(listener);
    })
    .map_err(|e| format!("could not start the viewer accept thread: {e}"))?;
    lifecycle.add_loop("viewer listener", viewer_stop, viewer_exit.clone());
    Ok(viewer_exit)
}

/// The worker port's part of [`ServeHandle`].
#[derive(Default)]
struct WorkerSide {
    /// The worker enrollment listener's registry (pairing codes for render computers).
    enroll_registry: Option<Arc<enroll::EnrollRegistry>>,
    /// The worker port's authorization (the same certificate switch as the viewer port's).
    #[cfg(feature = "worker")]
    auth: Option<Auth>,
    #[cfg(feature = "worker")]
    registry: Option<Arc<coordinator::Registry>>,
    #[cfg(feature = "worker")]
    coordinator: Option<Arc<coordinator::Coordinator>>,
}

#[cfg(feature = "worker")]
use worker_side::capability_summary;

/// One-line capability summary for the startup log line, matching what `WELCOME`
/// advertises before any worker joins.
#[cfg(not(feature = "worker"))]
fn capability_summary(_args: &ServeArgs) -> String {
    "library only (no render capacity and no worker port -- build with --features worker to add them)"
        .to_string()
}
