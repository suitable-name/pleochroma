//! The four access switches of a running coordinator: Allow pairing, Announce, Accept render
//! computers and Accept any certificate. Each takes effect at once; none waits for a restart.
//!
//! # What a switch does
//!
//! - **Allow pairing** off: the pairing codes that are pending are cancelled (the control layer
//!   reports each as cancelled), the registries of both enrollment listeners refuse every issue
//!   and every claim, the listeners stop accepting and their ports are free again when the call
//!   returns. On: the listeners open again on the ports they had.
//! - **Accept render computers** off: the worker port closes, the computers that are joining or
//!   joined are disconnected, and the worker enrollment listener (which only runs while both
//!   this and pairing are on) closes with it. On: the worker port opens again on its port.
//! - **Announce** off: the network announcement ends (with its goodbye); on: it starts for the
//!   viewer port. It is refused, in plain words, for a coordinator that listens on this computer
//!   only.
//! - **Accept any certificate** off: the shared switch the viewer and the worker listener read
//!   on every handshake turns off, so the allowlists decide again, and every connection whose
//!   certificate is not on its allowlist is ended (viewers and render computers). On: the next
//!   handshake is judged by the CA and the role alone.
//!
//! A change that reduces access is carried out before one that adds access, and never leaves the
//! old access open: the registry is closed before its listener stops, and a connection that
//! races the sweep of the certificate switch checks the switch again after it was listed.
//!
//! Every change that took effect is audited as an `AdminAction` event naming who made it.
//!
//! # Shutdown
//!
//! [`LiveAccess::stop_all`] ends every listener this module owns and forbids further changes, so
//! a switch cannot open a port behind a shutdown. The caller waits for what it returns.

use super::{live_parts::STOP_WAIT, tls::Auth};
use crate::{
    certs::SwappableCert,
    control::{
        api::ControlState,
        audit::AdminActionKind,
        shutdown::{ConnectionSet, Latch, ListenerStop},
    },
    enroll::{self, EnrollRegistry},
};
use pleochroma_net::{admin::status::SettingsPatch, messages::PeerRole};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

#[cfg(feature = "worker")]
pub(super) use super::live_parts::PortPart;
pub(super) use super::live_parts::{AnnouncePart, TrustPart};
#[cfg(feature = "worker")]
use crate::{
    control::table::ConnectionTable,
    coordinator::{Registry, WorkerListenerConfig},
};

/// What a change made after shutdown began is told.
const SHUTTING_DOWN: &str = "The coordinator is shutting down, so its switches cannot change.";

/// One of the four access switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// Allow pairing: the enrollment listeners.
    Pairing,
    /// Announce on the network.
    Announce,
    /// Accept render computers: the worker port.
    RenderComputers,
    /// Accept any certificate that chains to the CA.
    AnyCertificate,
}

impl Switch {
    /// Every switch.
    pub const ALL: [Self; 4] = [
        Self::Pairing,
        Self::Announce,
        Self::RenderComputers,
        Self::AnyCertificate,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::Pairing => 1,
            Self::Announce => 2,
            Self::RenderComputers => 4,
            Self::AnyCertificate => 8,
        }
    }

    /// The name the setting has in the window and in the activity feed.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pairing => "Allow pairing",
            Self::Announce => "Announce on the network",
            Self::RenderComputers => "Accept render computers",
            Self::AnyCertificate => "Accept any certificate",
        }
    }
}

/// Which switches are on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Switches(u8);

impl Switches {
    /// Whether `switch` is on.
    #[must_use]
    pub const fn is_on(self, switch: Switch) -> bool {
        self.0 & switch.bit() != 0
    }

    /// These switches with `switch` set to `on`.
    #[must_use]
    pub const fn with(self, switch: Switch, on: bool) -> Self {
        if on {
            Self(self.0 | switch.bit())
        } else {
            Self(self.0 & !switch.bit())
        }
    }
}

/// The addresses of the listeners that run right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccessAddrs {
    /// The viewer enrollment listener.
    pub viewer_enroll: Option<SocketAddr>,
    /// The worker port.
    pub worker: Option<SocketAddr>,
    /// The worker enrollment listener.
    pub worker_enroll: Option<SocketAddr>,
}

/// What it takes to open one enrollment listener (again).
pub(super) struct EnrollSpec {
    pub ca: PathBuf,
    /// The configured address; the port it really got is kept for later openings.
    pub bind: SocketAddr,
    pub auth: Auth,
    pub certificate: Arc<SwappableCert>,
    /// The viewer listener also enrolls monitors and administrators while remote administration
    /// is on.
    pub remote_admin: bool,
    /// `--max-preauth-per-ip`: the per-source cap of not-yet-authenticated connections, the same
    /// value as on the viewer and worker ports.
    pub max_preauth_per_ip: usize,
    /// What the accept thread runs for every accepted connection before it serves it (see
    /// [`enroll::AcceptHook`]). `serve` passes none; a test holds the accept thread with it.
    pub on_accept: Option<enroll::AcceptHook>,
}

/// A running enrollment listener.
struct RunningEnroll {
    stop: ListenerStop,
    exited: Latch,
    addr: SocketAddr,
}

/// One enrollment listener that can be closed and opened again. Its registry lives as long as
/// the coordinator, so the operator secret, the allowlists registered with it and the claim
/// subscriptions of the control layer survive a switch.
struct EnrollPart {
    spec: EnrollSpec,
    registry: Arc<EnrollRegistry>,
    running: Option<RunningEnroll>,
    /// The address of the last opening: the next one binds the same port.
    port: Option<SocketAddr>,
}

pub(super) fn enroll_config(
    spec: &EnrollSpec,
    bind: SocketAddr,
) -> Result<enroll::EnrollConfig, String> {
    enroll::EnrollConfig::build(
        bind,
        &spec.ca,
        Arc::clone(&spec.certificate),
        spec.auth.allowlist.clone(),
        spec.auth.role,
    )
    .map(|config| config.with_pre_auth_per_ip(spec.max_preauth_per_ip))
}

impl EnrollPart {
    /// A closed listener over `spec`.
    fn new(spec: EnrollSpec) -> Result<Self, String> {
        let config = enroll_config(&spec, spec.bind)?;
        let registry = Arc::clone(&config.registry);
        // Remote administration on: the viewer listener also enrolls monitors and
        // administrators, listing their certificates in their own allowlists. Without this
        // registration such a code is never issued.
        if spec.remote_admin && spec.auth.role == PeerRole::Viewer {
            registry.register_allowlist(
                PeerRole::Monitor,
                crate::pki::monitor_allowlist_in(&config.pki_dir),
            );
            registry.register_allowlist(
                PeerRole::Admin,
                crate::pki::admin_allowlist_in(&config.pki_dir),
            );
        }
        drop(config);
        registry.close();
        Ok(Self {
            spec,
            registry,
            running: None,
            port: None,
        })
    }

    fn open(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let mut config = enroll_config(&self.spec, self.port.unwrap_or(self.spec.bind))?;
        config.registry = Arc::clone(&self.registry);
        let bound = enroll::bind_enroll_listener(config)?;
        let addr = bound.local_addr();
        let stop = ListenerStop::new();
        let exited = bound
            .with_accept_hook(self.spec.on_accept.clone())
            .spawn_tracked(stop.clone())?;
        self.registry.reopen();
        self.port = Some(addr);
        self.running = Some(RunningEnroll { stop, exited, addr });
        Ok(())
    }

    /// Cancels the pending codes, refuses issues and claims from now on, and stops the listener;
    /// returns when its port is free.
    fn close(&mut self) -> Result<(), String> {
        // The registry first: from here on no claim succeeds, whatever the listener still does.
        self.registry.close();
        let Some(running) = self.running.take() else {
            return Ok(());
        };
        running.stop.stop();
        if running.exited.wait_until(Instant::now() + STOP_WAIT) {
            Ok(())
        } else {
            Err(format!(
                "The pairing port {} did not close in time.",
                running.addr
            ))
        }
    }
}

/// What the lifecycle waits for after [`LiveAccess::stop_all`].
#[derive(Default)]
pub(super) struct Stopped {
    /// The accept threads, by name.
    pub loops: Vec<(&'static str, Latch)>,
    /// The sockets still in a handshake, by name.
    pub connections: Vec<(&'static str, ConnectionSet)>,
}

#[derive(Default)]
struct Inner {
    /// Set by [`LiveAccess::stop_all`]: nothing opens any more.
    stopped: bool,
    /// What the switches ask for (pairing, render computers and announce; the certificate
    /// switch keeps its state itself).
    want: Switches,
    viewer: Option<EnrollPart>,
    worker_enroll: Option<EnrollPart>,
    #[cfg(feature = "worker")]
    port: Option<PortPart>,
    announce: Option<AnnouncePart>,
    trust: Option<TrustPart>,
    control: Option<ControlState>,
}

/// What status readers see, kept apart from the lock a change holds while it waits for a port.
#[derive(Default)]
struct View {
    running: Switches,
    wanted: Switches,
    addrs: AccessAddrs,
    has_render_port: bool,
}

/// The access switches of one running `serve`.
#[derive(Default)]
pub struct LiveAccess {
    inner: Mutex<Inner>,
    view: Mutex<View>,
}

/// The two enrollment sides.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Viewer,
    Worker,
}

const fn part_of(inner: &mut Inner, side: Side) -> Option<&mut EnrollPart> {
    match side {
        Side::Viewer => inner.viewer.as_mut(),
        Side::Worker => inner.worker_enroll.as_mut(),
    }
}

const fn part_ref(inner: &Inner, side: Side) -> Option<&EnrollPart> {
    match side {
        Side::Viewer => inner.viewer.as_ref(),
        Side::Worker => inner.worker_enroll.as_ref(),
    }
}

fn enroll_running(inner: &Inner, side: Side) -> bool {
    part_ref(inner, side).is_some_and(|part| part.running.is_some())
}

/// Whether the worker port listens. A build without `worker` has no port: always `false`.
#[cfg(feature = "worker")]
fn port_running(inner: &Inner) -> bool {
    inner
        .port
        .as_ref()
        .is_some_and(|port| port.running.is_some())
}

#[cfg(not(feature = "worker"))]
const fn port_running(_inner: &Inner) -> bool {
    false
}

fn running_switches(inner: &Inner) -> Switches {
    Switches::default()
        .with(Switch::Pairing, enroll_running(inner, Side::Viewer))
        .with(Switch::RenderComputers, port_running(inner))
        .with(
            Switch::Announce,
            inner.announce.as_ref().is_some_and(AnnouncePart::running),
        )
        .with(
            Switch::AnyCertificate,
            inner
                .trust
                .as_ref()
                .is_some_and(|trust| trust.switch().is_on()),
        )
}

/// Cancels the pending codes of `side` through the control layer, so each is reported as
/// cancelled and leaves the pending list.
fn cancel_codes(control: &ControlState, side: Side) {
    for token in control.pending_tokens() {
        if (token.role == PeerRole::Worker) == (side == Side::Worker) {
            control.cancel(token.id);
        }
    }
}

fn close_side(inner: &mut Inner, side: Side, errors: &mut Vec<String>) {
    let control = inner.control.clone();
    let Some(part) = part_of(inner, side) else {
        return;
    };
    if part.running.is_none() && part.registry.is_closed() {
        return;
    }
    // Before the registry closes: cancelling takes the code out of it.
    if let Some(control) = &control {
        cancel_codes(control, side);
    }
    if let Err(error) = part.close() {
        errors.push(error);
    }
}

fn open_side(inner: &mut Inner, side: Side, errors: &mut Vec<String>) {
    if let Some(part) = part_of(inner, side)
        && let Err(error) = part.open()
    {
        errors.push(error);
    }
}

/// Closes the worker port, if it exists, and records a failure in `errors`. A build without
/// `worker` has no port: nothing to do.
#[cfg(feature = "worker")]
fn close_port(inner: &mut Inner, errors: &mut Vec<String>) {
    if let Some(port) = inner.port.as_mut()
        && let Err(error) = port.close()
    {
        errors.push(error);
    }
}

#[cfg(not(feature = "worker"))]
const fn close_port(_inner: &mut Inner, _errors: &mut Vec<String>) {}

/// Opens the worker port, if it exists, and records a failure in `errors`. A build without
/// `worker` has no port: nothing to do.
#[cfg(feature = "worker")]
fn open_port(inner: &mut Inner, errors: &mut Vec<String>) {
    if let Some(port) = inner.port.as_mut()
        && let Err(error) = port.open()
    {
        errors.push(error);
    }
}

#[cfg(not(feature = "worker"))]
const fn open_port(_inner: &mut Inner, _errors: &mut Vec<String>) {}

/// Brings the enrollment listeners and the worker port to what `want` asks for: what reduces
/// access closes first, then what adds access opens. The worker enrollment listener runs only
/// while pairing and render computers are both on.
fn reconcile(inner: &mut Inner) -> Result<(), String> {
    let pairing = inner.want.is_on(Switch::Pairing);
    let workers = inner.want.is_on(Switch::RenderComputers);
    let mut errors = Vec::new();
    if !pairing {
        close_side(inner, Side::Viewer, &mut errors);
    }
    if !(pairing && workers) {
        close_side(inner, Side::Worker, &mut errors);
    }
    if !workers {
        close_port(inner, &mut errors);
    }
    if workers {
        open_port(inner, &mut errors);
    }
    if pairing {
        open_side(inner, Side::Viewer, &mut errors);
    }
    if pairing && workers && port_running(inner) {
        open_side(inner, Side::Worker, &mut errors);
    }
    if !errors.is_empty() {
        // What did not open is not wanted: later changes do not retry it behind the user's back.
        inner.want = inner
            .want
            .with(Switch::Pairing, enroll_running(inner, Side::Viewer))
            .with(Switch::RenderComputers, port_running(inner));
        return Err(errors.join(" "));
    }
    Ok(())
}

/// Starts or stops the announcement.
fn set_announce(inner: &mut Inner, on: bool, errors: &mut Vec<String>) {
    inner.want = inner.want.with(Switch::Announce, on);
    let Some(part) = inner.announce.clone() else {
        return; // no TLS, no address watch: nothing to announce
    };
    if on {
        if let Err(error) = part.start() {
            errors.push(error);
            inner.want = inner.want.with(Switch::Announce, false);
        }
    } else {
        part.stop();
    }
}

/// Turns the certificate switch.
fn set_trust(inner: &Inner, on: bool, errors: &mut Vec<String>) {
    let Some(trust) = &inner.trust else {
        return; // without TLS there is no certificate to accept
    };
    if on {
        trust.switch().set(true);
    } else {
        trust.turn_off(errors);
    }
}

impl LiveAccess {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        crate::blocks::lock::lock(&self.inner)
    }

    fn publish(&self, inner: &Inner) {
        let addr_of = |side: Side| {
            part_ref(inner, side).and_then(|part| part.running.as_ref().map(|running| running.addr))
        };
        #[cfg(feature = "worker")]
        let worker = inner
            .port
            .as_ref()
            .and_then(|port| port.running.as_ref().map(|listener| listener.addr));
        #[cfg(not(feature = "worker"))]
        let worker = None;
        #[cfg(feature = "worker")]
        let has_render_port = inner.port.is_some();
        #[cfg(not(feature = "worker"))]
        let has_render_port = false;
        *crate::blocks::lock::lock(&self.view) = View {
            running: running_switches(inner),
            wanted: inner.want,
            addrs: AccessAddrs {
                viewer_enroll: addr_of(Side::Viewer),
                worker,
                worker_enroll: addr_of(Side::Worker),
            },
            has_render_port,
        };
    }

    fn view(&self) -> MutexGuard<'_, View> {
        crate::blocks::lock::lock(&self.view)
    }

    /// The switches that are on right now.
    #[must_use]
    pub fn running(&self) -> Switches {
        self.view().running
    }

    /// What pairing, render computers and announce were asked for (the announcement can be
    /// asked for and still not run, on a coordinator that listens on this computer only).
    #[must_use]
    pub fn wanted(&self) -> Switches {
        self.view().wanted
    }

    /// The addresses of the listeners that run right now.
    #[must_use]
    pub fn addrs(&self) -> AccessAddrs {
        self.view().addrs
    }

    /// Whether this coordinator has a worker port that Accept render computers can open and
    /// close.
    #[must_use]
    pub fn has_render_port(&self) -> bool {
        self.view().has_render_port
    }

    /// Records the viewer enrollment listener (closed); returns its registry.
    ///
    /// # Errors
    ///
    /// A message when the listener's TLS configuration cannot be built.
    pub(super) fn install_viewer(&self, spec: EnrollSpec) -> Result<Arc<EnrollRegistry>, String> {
        let part = EnrollPart::new(spec)?;
        let registry = Arc::clone(&part.registry);
        self.lock().viewer = Some(part);
        Ok(registry)
    }

    /// Records the worker enrollment listener (closed); returns its registry.
    ///
    /// # Errors
    ///
    /// A message when the listener's TLS configuration cannot be built.
    pub(super) fn install_worker_enroll(
        &self,
        spec: EnrollSpec,
    ) -> Result<Arc<EnrollRegistry>, String> {
        let part = EnrollPart::new(spec)?;
        let registry = Arc::clone(&part.registry);
        self.lock().worker_enroll = Some(part);
        Ok(registry)
    }

    /// Records the worker port (closed).
    #[cfg(feature = "worker")]
    pub(super) fn install_port(
        &self,
        config: WorkerListenerConfig,
        registry: Arc<Registry>,
        table: ConnectionTable,
    ) {
        self.lock().port = Some(PortPart {
            config,
            registry,
            table,
            running: None,
            port: None,
        });
    }

    /// Records the network announcement.
    pub(super) fn install_announce(&self, part: AnnouncePart) {
        self.lock().announce = Some(part);
    }

    /// Records what the certificate switch ends.
    pub(super) fn install_trust(&self, part: TrustPart) {
        self.lock().trust = Some(part);
    }

    /// The shared certificate switch itself, for a test that flips it at an exact moment (the
    /// serve tests, which need the `worker` feature).
    #[cfg(all(test, feature = "worker"))]
    pub(super) fn trust_switch(&self) -> Option<super::tls::TrustAny> {
        self.lock()
            .trust
            .as_ref()
            .map(|trust| trust.switch().clone())
    }

    /// Gives the switches the control layer: pending codes are cancelled through it and the
    /// activity feed is its hub.
    pub(super) fn attach_control(&self, control: ControlState) {
        self.lock().control = Some(control);
    }

    /// Starts the network announcement the discovery setting asks for. Called once by
    /// `start_parts`, after the viewer accept loop runs: an announced port always has someone
    /// serving it. A failure is logged and leaves the announcement off.
    pub(super) fn start_announcement(&self) {
        let mut guard = self.lock();
        let mut errors = Vec::new();
        set_announce(&mut guard, true, &mut errors);
        for error in &errors {
            tracing::warn!("pleochroma-worker serve: could not announce on the network: {error}");
        }
        let inner = &mut *guard;
        self.publish(inner);
        drop(guard);
    }

    /// Opens what `want` asks for. Called once by `start`, after every part is installed.
    ///
    /// # Errors
    ///
    /// A message when a listener cannot bind; the start fails then.
    pub(super) fn start(&self, want: Switches) -> Result<(), String> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.want = want;
        let result = reconcile(inner);
        self.publish(inner);
        drop(guard);
        result
    }

    /// Applies the access switches of `patch` (`allow_pairing`, `accept_render_computers`,
    /// `discovery`) to the running coordinator. `who` is named in the activity feed.
    ///
    /// Returns whether a switch changed what runs. Switches that cannot change here (no TLS,
    /// no worker port) are left alone without an error.
    ///
    /// # Errors
    ///
    /// A plain sentence when a switch could not take effect (a port could not be bound, the
    /// announcement could not start, the coordinator is shutting down). The other switches of
    /// the patch are applied nevertheless.
    pub fn apply(&self, patch: &SettingsPatch, who: &str) -> Result<bool, String> {
        let requested: Vec<(Switch, bool)> = [
            (Switch::Pairing, patch.allow_pairing),
            (Switch::RenderComputers, patch.accept_render_computers),
            (Switch::Announce, patch.discovery),
        ]
        .into_iter()
        .filter_map(|(switch, value)| value.map(|value| (switch, value)))
        .collect();
        self.change(&requested, who)
    }

    /// Turns "Accept any certificate" on or off in the running coordinator (see the module
    /// documentation). The saved setting is the window's to write.
    ///
    /// # Errors
    ///
    /// As [`Self::apply`].
    pub fn set_accept_any_certificate(&self, on: bool, who: &str) -> Result<bool, String> {
        self.change(&[(Switch::AnyCertificate, on)], who)
    }

    fn change(&self, requested: &[(Switch, bool)], who: &str) -> Result<bool, String> {
        if requested.is_empty() {
            return Ok(false);
        }
        let mut guard = self.lock();
        let inner = &mut *guard;
        if inner.stopped {
            return Err(SHUTTING_DOWN.to_owned());
        }
        let before = running_switches(inner);
        let mut errors = Vec::new();
        for &(switch, on) in requested {
            if matches!(switch, Switch::Pairing | Switch::RenderComputers) {
                inner.want = inner.want.with(switch, on);
            }
        }
        // Reducing first: a switch that turns off acts before one that turns on.
        for &(switch, on) in requested.iter().filter(|(_, on)| !on) {
            apply_single(inner, switch, on, &mut errors);
        }
        if requested
            .iter()
            .any(|(switch, _)| matches!(switch, Switch::Pairing | Switch::RenderComputers))
            && let Err(error) = reconcile(inner)
        {
            errors.push(error);
        }
        for &(switch, on) in requested.iter().filter(|(_, on)| *on) {
            apply_single(inner, switch, on, &mut errors);
        }
        let after = running_switches(inner);
        audit(inner, before, after, who);
        self.publish(inner);
        drop(guard);
        if errors.is_empty() {
            Ok(before != after)
        } else {
            Err(errors.join(" "))
        }
    }

    /// Ends every listener this module owns and forbids further changes. Returns what the
    /// caller waits for: the accept threads and the connections still in a handshake.
    pub(super) fn stop_all(&self) -> Stopped {
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.stopped = true;
        let mut stopped = Stopped::default();
        let sides = [
            ("pairing listener", inner.viewer.as_mut()),
            ("worker pairing listener", inner.worker_enroll.as_mut()),
        ];
        for (name, part) in sides {
            let Some(part) = part else {
                continue;
            };
            part.registry.close();
            if let Some(running) = part.running.take() {
                running.stop.stop();
                stopped.loops.push((name, running.exited));
            }
        }
        #[cfg(feature = "worker")]
        if let Some(listener) = inner.port.as_mut().and_then(|port| port.running.take()) {
            listener.stop.stop();
            listener.connections.close_all();
            stopped.loops.push(("worker listener", listener.exited));
            stopped
                .connections
                .push(("worker connections", listener.connections));
        }
        if let Some(announce) = &inner.announce {
            announce.stop();
        }
        self.publish(inner);
        drop(guard);
        stopped
    }
}

/// Joins the outcome of the access switches with that of the other live settings: changed when
/// either changed, refused with every reason when either was refused (both were applied
/// nevertheless).
///
/// # Errors
///
/// The reasons of the outcomes that were errors, one after the other.
pub fn combine(access: Result<bool, String>, other: Result<bool, String>) -> Result<bool, String> {
    match (access, other) {
        (Ok(a), Ok(b)) => Ok(a || b),
        (Err(a), Err(b)) => Err(format!("{a} {b}")),
        (Err(reason), Ok(_)) | (Ok(_), Err(reason)) => Err(reason),
    }
}

/// One switch that is not part of the listener reconciliation.
fn apply_single(inner: &mut Inner, switch: Switch, on: bool, errors: &mut Vec<String>) {
    match switch {
        Switch::Announce => set_announce(inner, on, errors),
        Switch::AnyCertificate => set_trust(inner, on, errors),
        Switch::Pairing | Switch::RenderComputers => {}
    }
}

/// Publishes one `AdminAction` per switch whose running state changed.
fn audit(inner: &Inner, before: Switches, after: Switches, who: &str) {
    let Some(control) = &inner.control else {
        return;
    };
    for switch in Switch::ALL {
        if before.is_on(switch) == after.is_on(switch) {
            continue;
        }
        let kind = if after.is_on(switch) {
            AdminActionKind::SwitchedOn
        } else {
            AdminActionKind::SwitchedOff
        };
        crate::control::audit::audit(
            &control.hub(),
            who,
            kind,
            switch.label(),
            &Ok::<(), String>(()),
        );
    }
}
