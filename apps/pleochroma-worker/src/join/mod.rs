//! The `join` subcommand (`worker` builds).
//!
//! A render worker that dials OUT to a coordinator's worker port and serves its
//! requests -- no inbound port needed on this machine, so NAT and cloud VMs work.
//!
//! The worker is the TLS/TCP CLIENT but the PROTOCOL SERVER: after TLS and a worker
//! `HELLO` (carrying this machine's `RenderCapability`), the coordinator sends
//! `ClientMessage`s and this side answers `StreamEvent`s through the very same request
//! loop a viewer connection uses (`crate::serve::serve_requests`), `PING` → `PONG`
//! included. `--slots K` opens K such connections (one request stream each); every slot
//! reconnects forever with jittered exponential backoff (1 s doubling to 60 s, reset
//! only after a session that stayed up longer than 60 s, so a coordinator that registers a
//! worker and closes at once is not redialled every second).
//!
//! A `GW1-...` token given by `--token -` (standard input) or `--token-file <path>` first
//! claims a WORKER enrollment token over the coordinator's worker enrollment listener (default: worker port + 1, 7881) and stores the bundle in
//! `--cert-dir`. Every listed coordinator address is tried at once (the first to answer
//! with the pinned certificate wins), like the window's Connect.
//!
//! A slot thread that panics is logged and started again; the supervisor names the threads
//! `join-slot-N`.
//!
//! `JoinArgs::coordinator` may list up to three addresses separated by commas (a coordinator
//! with several network adapters): each slot starts at a different one and moves to the next
//! after a failed attempt.
//!
//! Two ways in: [`run`] blocks until Ctrl-C or SIGTERM (the headless command), and [`start`]
//! returns a [`JoinHandle`] the window starts and stops.

mod classify;
mod handle;
mod session;

pub use handle::{JoinHandle, JoinPhase, JoinStatus, SlotPhase};
pub use session::{
    IdleDeadlineStream, JOIN_IDLE_TIMEOUT, JoinError, JoinTarget, Session, WorkerSetup,
    bundle_role, join_once,
};

#[cfg(feature = "gui")]
pub(crate) use session::bundle_role_with;

use crate::{
    blocks::thread_start::spawn_named,
    cli::{ComputeMode, JoinArgs},
};
use handle::{FinishGuard, Shared};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::PeerRole;
use std::{
    io,
    net::{SocketAddr, ToSocketAddrs},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The first reconnect delay (before jitter).
pub const BACKOFF_MIN: Duration = Duration::from_secs(1);
/// The longest reconnect delay (before jitter).
pub const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// A session that stayed up longer than this was a working connection: only then does the
/// reconnect delay start over (see [`Backoff::after_session`]).
pub const SESSION_STABLE: Duration = BACKOFF_MAX;

/// How soon a slot thread that panicked or could not be started is started again.
const SLOT_RESTART_DELAY: Duration = Duration::from_secs(1);

/// How often the supervisor looks at its slot threads.
const SUPERVISE_POLL: Duration = Duration::from_millis(100);

/// How long a stop waits for the slot threads before giving up on them (a render in flight
/// ends when its socket write fails; the process may exit with the thread still running).
const STOP_GRACE: Duration = Duration::from_secs(10);

/// What a join needs once its certificate and engine are ready.
struct Prepared {
    targets: Vec<Arc<JoinTarget>>,
    setup: Arc<WorkerSetup>,
}

/// Runs the `join` subcommand.
///
/// Optional token claim, bundle and role check, then `args.slots` reconnecting slots until Ctrl-C
/// or SIGTERM, which end it cleanly (the process then exits with status 0).
///
/// If the signal handler cannot be installed, a warning is logged and the join runs until
/// the process is killed, as before.
///
/// # Errors
///
/// A human-readable message for anything that can't get better by retrying: a failed
/// token claim, an unreadable bundle, or a bundle that is not a WORKER certificate.
pub fn run(args: &JoinArgs) -> Result<(), String> {
    let shared = Arc::new(Shared::new(args.slots));
    let for_signal = Arc::clone(&shared);
    if let Err(e) = ctrlc::set_handler(move || {
        tracing::info!("pleochroma-worker join: stopping");
        for_signal.request_stop();
    }) {
        tracing::warn!("could not install the Ctrl-C / SIGTERM handler ({e}); stop with kill");
    }
    // Sets `finished` also when `run_shared` panics.
    let _finished = FinishGuard::new(Arc::clone(&shared));
    run_shared(args, &shared)
}

/// Starts a join in the background and returns the handle to watch and stop it.
///
/// The token claim, the certificate check and the engine start-up happen on the join's own
/// thread, so the call returns at once; a problem shows up in [`JoinHandle::status`] (phase
/// [`JoinPhase::Stopped`] with the error text). No signal handler is installed.
#[must_use]
pub fn start(args: &JoinArgs) -> JoinHandle {
    let shared = Arc::new(Shared::new(args.slots));
    let (args, for_thread) = (args.clone(), Arc::clone(&shared));
    let spawned = spawn_named("join", move || run_on_thread(&args, &for_thread));
    if let Err(e) = spawned {
        tracing::warn!("pleochroma-worker join: could not start its thread: {e}");
        shared.set_error(
            "This computer could not start the helper. Close other programs and try again.",
        );
        shared.finished.store(true, Ordering::Relaxed);
    }
    JoinHandle { shared }
}

/// The body of [`start`]'s thread: [`run_shared`], with a problem shown in the status and
/// `finished` set afterwards, also when the body panics.
fn run_on_thread(args: &JoinArgs, shared: &Arc<Shared>) {
    let _finished = FinishGuard::new(Arc::clone(shared));
    if let Err(e) = run_shared(args, shared) {
        tracing::warn!("pleochroma-worker join: {e}");
        shared.set_error(e);
    }
}

/// What is wrong with the certificate folder `cert_dir`, in plain words for the window, or
/// `None` when it holds a worker certificate.
#[must_use]
pub fn bundle_problem(cert_dir: &Path) -> Option<String> {
    match bundle_role(cert_dir) {
        Ok(PeerRole::Worker) => None,
        Ok(PeerRole::Viewer | PeerRole::Monitor | PeerRole::Admin) => Some(
            "The certificate in this folder is not for a render computer. Connect again with a new link from \"Add a render computer\" on the coordinator.".to_owned(),
        ),
        Err(_) => Some(
            "No certificate for this computer was found. Connect again with a new link from \"Add a render computer\" on the coordinator.".to_owned(),
        ),
    }
}

/// The body of [`run`] and of [`start`]'s thread: prepare, run the slots, wait for them.
fn run_shared(args: &JoinArgs, shared: &Arc<Shared>) -> Result<(), String> {
    let prepared = prepare(args)?;
    shared.set_adapter(prepared.setup.gpu.adapter_label());
    if shared.stopping() {
        return Ok(());
    }
    // Builds the kernels in the background (log lines only), so the first chunk does not wait for
    // a compile; its `PREPARING` tells the coordinator in the meantime.
    // This join's own warm-up state, given to its slot threads through a book: the emitter that
    // serves a chunk on a slot thread tells the coordinator `PREPARING` from it.
    let tracker = crate::serve::warmup::Tracker::new();
    let book = crate::control::renders::RenderBook::new(Arc::clone(&tracker));
    let warm = if args.compute_mode == ComputeMode::OnlyCpu {
        None
    } else {
        crate::serve::warmup::start_in(&tracker, Arc::clone(&prepared.setup.gpu), "join")
    };
    let start_slot = |index: usize| {
        let targets = prepared.targets.clone();
        let setup = Arc::clone(&prepared.setup);
        let shared = Arc::clone(shared);
        let book = Arc::clone(&book);
        spawn_named(&format!("join-slot-{index}"), move || {
            let _bound = book.bind_thread();
            run_slot(index, &targets, &setup, &shared);
        })
    };
    supervise_slots(
        shared.slots.len(),
        start_slot,
        shared,
        (SLOT_RESTART_DELAY, STOP_GRACE),
    );
    if let Some(warm) = warm {
        warm.cancel();
    }
    Ok(())
}

/// What the supervisor does with one slot thread at one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotStep {
    /// Still running: leave it.
    Wait,
    /// Ended and the join is stopping: collect it, do not start it again.
    Reap,
    /// Ended while the join runs on (a panic, or a thread that never started): collect it and
    /// start the slot again.
    Restart,
}

/// The one rule of the supervisor: a slot thread that ended is started again unless the join
/// is stopping.
const fn slot_step(running: bool, stopping: bool) -> SlotStep {
    match (running, stopping) {
        (true, _) => SlotStep::Wait,
        (false, true) => SlotStep::Reap,
        (false, false) => SlotStep::Restart,
    }
}

/// The supervisor: keeps `count` slot threads running, started by `start`, until a stop.
///
/// A slot thread that ends while the join runs on (it panicked) is logged, shown as waiting
/// in the window, and started again after `restart_delay`; a thread the system refused to
/// start is tried again the same way. After a stop it gives the threads `stop_grace`
/// ([`STOP_GRACE`] in the join) and then lets go. `timing` is `(restart_delay, stop_grace)`.
fn supervise_slots<S>(
    count: usize,
    start: S,
    shared: &Shared,
    (restart_delay, stop_grace): (Duration, Duration),
) where
    S: Fn(usize) -> io::Result<thread::JoinHandle<()>>,
{
    let mut threads: Vec<Option<thread::JoinHandle<()>>> = (0..count).map(|_| None).collect();
    // When each slot is to be (re)started; every slot starts at the first look.
    let mut start_at: Vec<Option<Instant>> = vec![Some(Instant::now()); count];
    let mut stop_seen: Option<Instant> = None;
    loop {
        let stopping = shared.stopping();
        let mut alive = false;
        for (index, (thread_slot, due)) in threads.iter_mut().zip(start_at.iter_mut()).enumerate() {
            if let Some(handle) = thread_slot.take() {
                match slot_step(!handle.is_finished(), stopping) {
                    SlotStep::Wait => *thread_slot = Some(handle),
                    SlotStep::Reap | SlotStep::Restart => {
                        if handle.join().is_err() {
                            tracing::error!(
                                "pleochroma-worker join: slot {index}: its thread panicked"
                            );
                            shared.slots[index].waiting();
                            shared.set_error("A connection of this computer stopped unexpectedly. It starts again.");
                        }
                        if !stopping {
                            *due = Some(Instant::now() + restart_delay);
                        }
                    }
                }
            }
            if stopping {
                *due = None;
            } else if thread_slot.is_none() && due.is_some_and(|at| Instant::now() >= at) {
                *due = None;
                match start(index) {
                    Ok(handle) => *thread_slot = Some(handle),
                    Err(e) => {
                        tracing::warn!(
                            "pleochroma-worker join: slot {index}: could not start its thread: {e}"
                        );
                        shared.slots[index].waiting();
                        *due = Some(Instant::now() + restart_delay);
                    }
                }
            }
            alive |= thread_slot.is_some() || due.is_some();
        }
        if !alive {
            return;
        }
        if stopping {
            let since = *stop_seen.get_or_insert_with(Instant::now);
            if since.elapsed() > stop_grace {
                tracing::warn!("pleochroma-worker join: a slot did not end in time; leaving it");
                return;
            }
        }
        thread::sleep(SUPERVISE_POLL);
    }
}

/// The token claim, the certificate check and the engine start-up.
fn prepare(args: &JoinArgs) -> Result<Prepared, String> {
    let addresses: Vec<&str> = args
        .coordinator
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect();
    if addresses.is_empty() {
        return Err(format!(
            "coordinator address {:?} must be host:port",
            args.coordinator
        ));
    }
    let claimed = if let Some(token) = &args.token {
        let enroll_addrs = enroll_addresses(&addresses, args.enroll_addr.as_deref())?;
        crate::enroll_client::check_bundle_folder(&args.cert_dir).map_err(|e| {
            format!(
                "--cert-dir {}: {e}. The token is not used.",
                args.cert_dir.display()
            )
        })?;
        Some(claim_at_any(token, &enroll_addrs)?)
    } else {
        None
    };
    let targets = session::prepare_targets(&args.cert_dir, &addresses, claimed.as_ref())?;

    // Acquired once; a device lost later is re-acquired by the backend itself (cool-down
    // and hourly attempt budget in `pleochroma::renderer::gpu_backend`), and every
    // reconnect advertises the backend's state at that moment
    // (`WorkerSetup::current_capability`).
    let gpu = Arc::new(if args.compute_mode == ComputeMode::OnlyCpu {
        GpuBackend::disabled()
    } else {
        GpuBackend::acquire()
    });
    // Decides the hybrid CPU/GPU split once, before the coordinator's first chunk, instead of
    // paying the 3-sample probe on whichever chunk arrives first. Only the hybrid mode with a
    // real adapter splits work; the other modes never calibrate.
    if args.compute_mode == ComputeMode::Hybrid && gpu.adapter_label().is_some() {
        crate::render_core::hybrid::calibrate_now(
            &gpu,
            &crate::render_core::hybrid::probe_scene(),
            args.threads,
            args.compute_mode,
        );
    }
    // HDR maps are cached next to the certificate bundle (or where
    // PLEOCHROMA_ASSET_CACHE_DIR says); without a cache this worker takes no HDR jobs.
    let assets = crate::assets::open_configured(None, &args.cert_dir);
    // The start-up baseline: the HELLO recomputes its backend from `gpu` per connection.
    let capability = pleochroma_net::messages::RenderCapability {
        hdr: assets.is_some(),
        ..crate::serve::local_render_capability(&gpu, args.threads)
    };
    tracing::info!(
        "pleochroma-worker join: protocol v{}, joining {} with {} slot(s) as {:?} (HDR maps: {})",
        pleochroma_net::messages::PROTOCOL_VERSION,
        args.coordinator,
        args.slots,
        capability.backend,
        if capability.hdr { "yes" } else { "no" }
    );
    // One batch setting for every slot: with a usable GPU, the one stream hub the forwarded
    // preview batches run on.
    let batch = crate::serve::stream_hub::BatchSetup::build(&gpu, args.compute_mode, true);
    let setup = Arc::new(WorkerSetup {
        gpu,
        threads: args.threads,
        compute_mode: args.compute_mode,
        batch,
        capability,
        assets,
        payload: args.payload_encoding,
    });
    Ok(Prepared { targets, setup })
}

/// The enrolment address of every coordinator address in `addresses`: the explicit
/// `--enroll-addr` alone when given, else each address's default ([`default_enroll_addr`]).
///
/// # Errors
///
/// A human-readable message if an address isn't `host:port`.
fn enroll_addresses(addresses: &[&str], explicit: Option<&str>) -> Result<Vec<String>, String> {
    if let Some(addr) = explicit {
        return Ok(vec![addr.to_owned()]);
    }
    let mut out: Vec<String> = Vec::new();
    for address in addresses {
        let enroll = default_enroll_addr(address)?;
        if !out.contains(&enroll) {
            out.push(enroll);
        }
    }
    Ok(out)
}

/// Every socket address the `host:port` texts in `enroll_addrs` resolve to, without repeats.
///
/// # Errors
///
/// A human-readable message when none of them resolves.
fn resolve_enroll_addrs(enroll_addrs: &[String]) -> Result<Vec<SocketAddr>, String> {
    let mut resolved: Vec<SocketAddr> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    for text in enroll_addrs {
        match text.to_socket_addrs() {
            Ok(found) => {
                for addr in found {
                    if !resolved.contains(&addr) {
                        resolved.push(addr);
                    }
                }
            }
            Err(e) => problems.push(format!("{text}: {e}")),
        }
    }
    if resolved.is_empty() {
        return Err(format!(
            "no enrollment address could be resolved ({})",
            problems.join("; ")
        ));
    }
    Ok(resolved)
}

/// Claims `token` at every enrolment address at once: the first to answer with the pinned
/// certificate wins, so an unreachable first address does not fail the enrolment (the same
/// call as the window's Connect).
fn claim_at_any(
    token: &str,
    enroll_addrs: &[String],
) -> Result<pleochroma_net::enroll::ClaimedBundle, String> {
    let sockets = resolve_enroll_addrs(enroll_addrs)?;
    pleochroma_net::enroll::claim_any(token, &sockets)
        .map(|outcome| outcome.bundle)
        .map_err(|e| {
            format!(
                "claiming the worker token at {}: {e}",
                enroll_addrs.join(", ")
            )
        })
}

/// The worker enrollment listener's default address: the coordinator host, one port
/// above its worker port (7881 for 7880).
///
/// # Errors
///
/// A human-readable message if `coordinator` isn't `host:port`.
pub fn default_enroll_addr(coordinator: &str) -> Result<String, String> {
    let (host, port) = coordinator
        .rsplit_once(':')
        .ok_or_else(|| format!("coordinator address {coordinator:?} must be host:port"))?;
    let port: u16 = port
        .parse()
        .map_err(|_| format!("coordinator address {coordinator:?}: bad port"))?;
    let enroll_port = port
        .checked_add(1)
        .ok_or_else(|| "pass --enroll-addr explicitly (the worker port is 65535)".to_string())?;
    Ok(format!("{host}:{enroll_port}"))
}

/// One slot: join, serve until the connection ends, back off, repeat -- until a stop. Slot
/// `index` starts at address `index` of `targets` and moves to the next after a failed attempt.
fn run_slot(index: usize, targets: &[Arc<JoinTarget>], setup: &WorkerSetup, shared: &Shared) {
    let slot_state = &shared.slots[index];
    let mut which = index % targets.len();
    let mut backoff = Backoff::new();
    while !shared.stopping() {
        let target = &targets[which];
        slot_state.connecting();
        let attempt_started = Instant::now();
        match session::join_once_observed(target, setup, Some(slot_state)) {
            Ok(session) => {
                // Only a session that stayed up counts as success: a coordinator that
                // registers the worker and closes at once keeps the delay growing.
                backoff.after_session(attempt_started.elapsed());
                match session.ended {
                    Ok(()) => {
                        tracing::info!(
                            "pleochroma-worker join: slot {index}: the coordinator closed worker #{}'s connection",
                            session.worker_id
                        );
                        shared.set_error("The coordinator closed the connection.");
                    }
                    Err(e) => {
                        tracing::warn!(
                            "pleochroma-worker join: slot {index}: worker #{}'s connection ended: {e}",
                            session.worker_id
                        );
                        shared.set_error("The connection to the coordinator was lost.");
                    }
                }
            }
            Err(e) => {
                tracing::warn!(
                    "pleochroma-worker join: slot {index}: {} -- {e}",
                    target.addr
                );
                shared.set_error(e.plain(&target.addr));
                which = (which + 1) % targets.len();
            }
        }
        slot_state.waiting();
        if shared.stopping() {
            break;
        }
        let delay = backoff.next_delay();
        tracing::info!("pleochroma-worker join: slot {index}: reconnecting in {delay:.1?}");
        sleep_unless_stopped(delay, &shared.stop);
    }
}

/// Sleeps `delay` in short steps, returning early once `stop` is set.
fn sleep_unless_stopped(delay: Duration, stop: &AtomicBool) {
    let slice = Duration::from_millis(200);
    let mut left = delay;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let nap = left.min(slice);
        thread::sleep(nap);
        left -= nap;
    }
}

/// Jittered exponential backoff: [`BACKOFF_MIN`] doubling to [`BACKOFF_MAX`].
///
/// Each delay is scaled by a random factor in `[0.5, 1.0)`, so workers reconnecting after a
/// coordinator restart do not arrive in lockstep.
#[derive(Debug)]
pub struct Backoff {
    next: Duration,
}

impl Backoff {
    /// Starts at [`BACKOFF_MIN`].
    #[must_use]
    pub const fn new() -> Self {
        Self { next: BACKOFF_MIN }
    }

    /// Back to [`BACKOFF_MIN`].
    pub const fn reset(&mut self) {
        self.next = BACKOFF_MIN;
    }

    /// Notes that a registered session lasted `lasted`: only one that stayed up longer than
    /// [`SESSION_STABLE`] starts the delay over, any shorter one leaves it growing.
    pub fn after_session(&mut self, lasted: Duration) {
        if lasted > SESSION_STABLE {
            self.reset();
        }
    }

    /// The next delay (jittered), doubling the base for the one after.
    pub fn next_delay(&mut self) -> Duration {
        let base = self.next;
        self.next = (self.next * 2).min(BACKOFF_MAX);
        base.mul_f64(random_unit().mul_add(0.5, 0.5))
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// A random number in `[0, 1)` from the system CSPRNG (`ring`, already this crate's
/// randomness source); `0.5` if it fails.
fn random_unit() -> f64 {
    use ring::rand::SecureRandom;
    let mut bytes = [0_u8; 4];
    if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
        return 0.5;
    }
    f64::from(u32::from_le_bytes(bytes)) / (f64::from(u32::MAX) + 1.0)
}

#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests {
    mod certificate;

    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn backoff_doubles_to_the_cap_with_jitter_and_resets() {
        let mut backoff = Backoff::new();
        let mut bases = Vec::new();
        for _ in 0..10 {
            let base = backoff.next;
            let delay = backoff.next_delay();
            assert!(
                delay >= base / 2 && delay <= base,
                "{delay:?} vs base {base:?}"
            );
            bases.push(base.as_secs());
        }
        assert_eq!(bases, [1, 2, 4, 8, 16, 32, 60, 60, 60, 60]);
        backoff.reset();
        assert_eq!(backoff.next, BACKOFF_MIN);
    }

    /// Only a session that stayed up longer than `SESSION_STABLE` starts the delay
    /// over; a coordinator that registers and closes at once keeps it growing.
    #[test]
    fn a_session_that_closed_at_once_does_not_reset_the_backoff() {
        let mut backoff = Backoff::new();
        for _ in 0..4 {
            let _ = backoff.next_delay();
        }
        let grown = backoff.next;
        assert!(grown > BACKOFF_MIN);
        backoff.after_session(Duration::from_millis(300));
        assert_eq!(
            backoff.next, grown,
            "a short session leaves the delay growing"
        );
        backoff.after_session(SESSION_STABLE);
        assert_eq!(
            backoff.next, grown,
            "exactly the threshold is not longer than it"
        );
        backoff.after_session(SESSION_STABLE + Duration::from_secs(1));
        assert_eq!(
            backoff.next, BACKOFF_MIN,
            "a session that stayed up resets it"
        );
    }

    #[test]
    fn a_folder_without_a_certificate_has_a_plain_problem() {
        let folder = TempDir::new("join-no-certificate");
        let problem = bundle_problem(&folder.join("missing")).expect("a problem");
        assert!(problem.contains("Add a render computer"), "{problem}");
        assert!(!problem.contains("--cert-dir"), "{problem}");
    }

    /// A token is claimed at the enrolment address of every listed coordinator
    /// address, not only the first; an explicit `--enroll-addr` stands alone.
    #[test]
    fn a_token_is_claimed_at_every_listed_coordinator_address() {
        assert_eq!(
            enroll_addresses(&["10.0.0.5:7880", "coord.lan:7880", "10.0.0.5:7880"], None).unwrap(),
            ["10.0.0.5:7881", "coord.lan:7881"],
            "one enrolment address per coordinator address, repeats dropped"
        );
        assert_eq!(
            enroll_addresses(&["10.0.0.5:7880", "coord.lan:7880"], Some("other:9000")).unwrap(),
            ["other:9000"]
        );
        assert!(enroll_addresses(&["10.0.0.5:7880", "no-port"], None).is_err());
    }

    /// An address that does not resolve does not fail the claim while another does.
    #[test]
    fn an_unresolvable_enrolment_address_is_skipped_while_another_resolves() {
        let resolved = resolve_enroll_addrs(&[
            "no-such-host.invalid:7881".to_owned(),
            "127.0.0.1:7881".to_owned(),
        ])
        .unwrap();
        assert_eq!(resolved, ["127.0.0.1:7881".parse::<SocketAddr>().unwrap()]);
        assert!(resolve_enroll_addrs(&["no-such-host.invalid:7881".to_owned()]).is_err());
    }

    /// The supervisor decides by one rule.
    #[test]
    fn a_slot_thread_that_ended_is_restarted_unless_the_join_is_stopping() {
        assert_eq!(slot_step(true, false), SlotStep::Wait);
        assert_eq!(slot_step(true, true), SlotStep::Wait);
        assert_eq!(slot_step(false, false), SlotStep::Restart);
        assert_eq!(slot_step(false, true), SlotStep::Reap);
    }

    /// A slot thread that panics is logged and started again, under its own name; the
    /// supervisor ends once a stop is requested and the threads ended.
    #[test]
    fn a_panicking_slot_thread_is_started_again() {
        let shared = Arc::new(Shared::new(1));
        let (started_tx, started_rx) = std::sync::mpsc::channel::<(usize, Option<String>)>();
        let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let for_start = (Arc::clone(&shared), Arc::clone(&starts));
        let start = move |index: usize| {
            let (shared, starts) = (Arc::clone(&for_start.0), Arc::clone(&for_start.1));
            let started_tx = started_tx.clone();
            spawn_named(&format!("join-slot-{index}"), move || {
                let attempt = starts.fetch_add(1, Ordering::SeqCst);
                let name = thread::current().name().map(str::to_owned);
                started_tx.send((attempt, name)).ok();
                if attempt == 0 {
                    std::panic::resume_unwind(Box::new("slot failed"));
                }
                while !shared.stopping() {
                    thread::yield_now();
                }
            })
        };
        let for_supervisor = Arc::clone(&shared);
        let supervisor = spawn_named("test-join-supervisor", move || {
            supervise_slots(1, start, &for_supervisor, (Duration::ZERO, STOP_GRACE));
        })
        .expect("the system starts the thread");
        let (first, first_name) = started_rx.recv().expect("the first start");
        let (second, second_name) = started_rx.recv().expect("the restart");
        assert_eq!((first, second), (0, 1));
        assert_eq!(first_name.as_deref(), Some("join-slot-0"));
        assert_eq!(second_name.as_deref(), Some("join-slot-0"));
        assert_ne!(
            shared.status().error,
            "",
            "the window is told about the stopped connection"
        );
        shared.request_stop();
        supervisor
            .join()
            .expect("the supervisor ends after the stop");
    }

    /// A thread the system refuses to start is tried again, not given up on.
    #[test]
    fn a_slot_thread_the_system_refused_is_tried_again() {
        use crate::blocks::thread_start::{RefusingThreads, ThreadStarter};
        let shared = Arc::new(Shared::new(1));
        let refusing = Arc::new(RefusingThreads::first(2));
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let start = {
            let (shared, refusing) = (Arc::clone(&shared), Arc::clone(&refusing));
            move |index: usize| {
                let (shared, tx) = (Arc::clone(&shared), tx.clone());
                refusing.start(&format!("join-slot-{index}"), move || {
                    tx.send(()).ok();
                    while !shared.stopping() {
                        thread::yield_now();
                    }
                })
            }
        };
        let for_supervisor = Arc::clone(&shared);
        let supervisor = spawn_named("test-join-supervisor", move || {
            supervise_slots(1, start, &for_supervisor, (Duration::ZERO, STOP_GRACE));
        })
        .expect("the system starts the thread");
        rx.recv().expect("the third start runs the slot");
        shared.request_stop();
        supervisor
            .join()
            .expect("the supervisor ends after the stop");
    }

    #[test]
    fn a_start_with_an_unreadable_folder_ends_with_the_problem_in_the_status() {
        let folder = TempDir::new("join-unreadable");
        let args = JoinArgs {
            coordinator: "127.0.0.1:7880".to_owned(),
            cert_dir: folder.join("missing"),
            slots: 2,
            threads: 0,
            compute_mode: ComputeMode::OnlyCpu,
            token: None,
            enroll_addr: None,
            payload_encoding: pleochroma_net::messages::adaptive::PayloadChoice::Auto,
        };
        // The thread body of `start`, run here to its end: no waiting on a clock.
        let shared = Arc::new(Shared::new(args.slots));
        run_on_thread(&args, &shared);
        let handle = JoinHandle { shared };
        let status = handle.status();
        assert!(handle.is_finished());
        assert_eq!(status.phase, JoinPhase::Stopped);
        assert_ne!(status.error, "");
    }

    #[test]
    fn the_enroll_address_defaults_to_one_port_above_the_worker_port() {
        assert_eq!(
            default_enroll_addr("coord.lan:7880").unwrap(),
            "coord.lan:7881"
        );
        assert_eq!(default_enroll_addr("[::1]:7880").unwrap(), "[::1]:7881");
        assert!(default_enroll_addr("coord.lan").is_err());
        assert!(default_enroll_addr("coord.lan:65535").is_err());
    }
}
