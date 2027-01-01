//! What `serve` does to bring its access switches up (see [`super::live_access`]): the starting
//! switches, the enrollment listeners and the certificate switch's parts, the real network
//! announcement, and the accessors of [`ServeCore`] that report the switches as they are now.

use super::{Auth, ServeCore, WorkerSide, addresses, lifecycle::Lifecycle, live_access, tls};
use crate::{
    cli::ServeArgs,
    control::{status::ServeInfo, table::ConnectionTable},
    enroll,
};
use pleochroma_net::messages::PeerRole;
use std::{net::SocketAddr, sync::Arc};

impl ServeCore {
    /// The viewer enrollment listener's address now (`None` while pairing is off).
    #[must_use]
    pub fn current_viewer_enroll_addr(&self) -> Option<SocketAddr> {
        self.access.addrs().viewer_enroll
    }

    /// The worker port's address now (`None` while render computers are not accepted).
    #[must_use]
    pub fn current_worker_addr(&self) -> Option<SocketAddr> {
        self.access.addrs().worker
    }

    /// The worker enrollment listener's address now (`None` unless pairing and render
    /// computers are both on).
    #[must_use]
    pub fn current_worker_enroll_addr(&self) -> Option<SocketAddr> {
        self.access.addrs().worker_enroll
    }

    /// [`Self::info`] with the access switches as they are now: the facts `serve` started with,
    /// except what Allow pairing, Announce, Accept render computers and Accept any certificate
    /// changed since. The status and the settings comparison read this, never `info` itself.
    #[must_use]
    pub fn running_info(&self) -> ServeInfo {
        use live_access::Switch;
        let mut info = self.info.clone();
        let running = self.access.running();
        if info.access.encrypted {
            info.access.allow_pairing = running.is_on(Switch::Pairing);
            info.access.trust_any_certificate = running.is_on(Switch::AnyCertificate);
        }
        info.discovery = running.is_on(Switch::Announce);
        info.running.discovery_requested = self.access.wanted().is_on(Switch::Announce);
        if self.access.has_render_port() {
            info.running.accept_render_computers = running.is_on(Switch::RenderComputers);
        }
        info
    }

    /// Turns "Accept any certificate" on or off while the coordinator runs. Off ends every
    /// viewer and render computer connection whose certificate is not on its allowlist; the
    /// change is audited. The saved setting is the caller's to write.
    ///
    /// Returns whether it changed what runs.
    ///
    /// # Errors
    ///
    /// A plain sentence when it could not take effect (the coordinator is shutting down, a
    /// default allowlist could not be created).
    pub fn set_accept_any_certificate(&self, on: bool) -> Result<bool, String> {
        self.access.set_accept_any_certificate(on, "This computer")
    }
}

/// The factory of the real network announcement (mDNS), which every coordinator starts with.
fn mdns_factory() -> crate::certs::AnnouncerFactory {
    Arc::new(start_announcement)
}

/// How a coordinator makes its network announcement.
#[derive(Clone)]
pub(super) enum Discovery {
    /// The discovery setting decides, through mDNS; a loopback coordinator announces nothing.
    Setting,
    /// Announce through this factory, whatever the setting and the viewer address are.
    #[cfg(all(test, feature = "worker"))]
    Factory(crate::certs::AnnouncerFactory),
}

/// What [`Discovery::plan`] decided for one coordinator.
pub(super) struct AnnouncePlan {
    /// Makes the announcement.
    pub factory: crate::certs::AnnouncerFactory,
    /// Whether `start_parts` starts it once the viewer accept loop runs.
    pub wanted: bool,
    /// Whether the announcement part treats the viewer address as loopback (and stays silent).
    pub loopback: bool,
}

impl Discovery {
    /// The plan for a viewer address that is (`loopback`) or is not on the loopback interface.
    pub(super) fn plan(self, loopback: bool) -> AnnouncePlan {
        match self {
            Self::Setting => AnnouncePlan {
                factory: mdns_factory(),
                wanted: crate::control::status::discovery_setting() && !loopback,
                loopback,
            },
            #[cfg(all(test, feature = "worker"))]
            Self::Factory(factory) => AnnouncePlan {
                factory,
                wanted: true,
                loopback: false,
            },
        }
    }
}

/// Announces this coordinator on the network (mDNS) for the CA in `args.ca`, on the viewer
/// `port`, under this computer's display name. `None` (with a logged reason) when the CA
/// cannot be read or the announcement cannot start: discovery is a convenience, never a
/// reason to fail the start.
pub(super) fn start_announcement(
    ca: Option<&std::path::Path>,
    port: u16,
) -> Option<Box<dyn crate::certs::Announcement>> {
    let ca = ca?;
    let certificates = match pleochroma_net::tls::load_certs(ca) {
        Ok(certificates) => certificates,
        Err(error) => {
            tracing::warn!(
                "pleochroma-worker serve: not announcing on the network, the CA could not be read ({error})"
            );
            return None;
        }
    };
    let fingerprint = pleochroma_net::tls::fingerprint(certificates.first()?);
    let name = crate::control::status::configured_display_name();
    match pleochroma_net::discovery::announce(&name, port, &fingerprint) {
        Ok(announcer) => {
            tracing::info!(
                "pleochroma-worker serve: announcing {name:?} on the network (port {port})"
            );
            Some(Box::new(announcer))
        }
        Err(error) => {
            tracing::warn!("pleochroma-worker serve: could not announce on the network: {error}");
            None
        }
    }
}

/// The switches `serve` starts with: what the arguments ask for (pairing needs TLS) and, for
/// the announcement, the discovery setting.
pub(super) fn initial_switches(
    args: &ServeArgs,
    transport: &tls::Transport,
) -> live_access::Switches {
    use live_access::Switch;
    live_access::Switches::default()
        .with(
            Switch::Pairing,
            !args.no_enroll() && matches!(transport, tls::Transport::Tls { .. }),
        )
        .with(Switch::RenderComputers, !args.no_workers())
        .with(
            Switch::Announce,
            crate::control::status::discovery_setting(),
        )
}

/// Tells the access switches what "Accept any certificate" ends when it turns off: the
/// viewer and worker authorization, the connection table and the joined-worker registry.
pub(super) fn install_trust(
    args: &ServeArgs,
    transport: &tls::Transport,
    worker: &WorkerSide,
    table: &ConnectionTable,
    lifecycle: &Lifecycle,
) {
    let tls::Transport::Tls { auth, .. } = transport else {
        return;
    };
    #[cfg(feature = "worker")]
    let (worker_auth, registry) = (worker.auth.clone(), worker.registry.clone());
    #[cfg(not(feature = "worker"))]
    let worker_auth = {
        let _ = worker;
        None
    };
    // A coordinator that started with the switch on may have no default viewer list yet.
    let create_missing = match (&args.allowlist, &args.ca) {
        (None, Some(ca)) => vec![crate::pki::default_viewer_allowlist_path(ca)],
        _ => Vec::new(),
    };
    lifecycle.access().install_trust(live_access::TrustPart {
        viewer: auth.clone(),
        worker: worker_auth,
        create_missing,
        table: table.clone(),
        #[cfg(feature = "worker")]
        registry,
    });
}

/// Records the viewer enrollment listener with the access switches (it opens when Allow
/// pairing is on; see [`live_access`]). Returns its pairing-code registry; `None` without TLS.
pub(super) fn start_viewer_enrollment(
    args: &ServeArgs,
    bind_addr: SocketAddr,
    transport: &tls::Transport,
    lifecycle: &Lifecycle,
    on_accept: Option<enroll::AcceptHook>,
) -> Result<Option<Arc<enroll::EnrollRegistry>>, String> {
    let (auth, certificate) = match transport {
        tls::Transport::Tls {
            auth, certificate, ..
        } => (Some(auth), Some(certificate)),
        tls::Transport::Insecure => (None, None),
    };
    start_enrollment(
        args,
        args.enroll_bind(),
        bind_addr,
        1,
        (auth, certificate),
        lifecycle.access(),
        on_accept,
    )
}

/// What it takes to open one enrollment listener, from the `serve` arguments: the certificate
/// files, the remote-administration switch and the shared `--max-preauth-per-ip`. `None` without
/// the certificate paths.
pub(super) fn enroll_spec(
    args: &ServeArgs,
    bind: SocketAddr,
    auth: &Auth,
    certificate: &Arc<crate::certs::SwappableCert>,
) -> Option<live_access::EnrollSpec> {
    let (Some(ca), Some(_), Some(_)) = (&args.ca, &args.cert, &args.key) else {
        return None;
    };
    Some(live_access::EnrollSpec {
        ca: ca.clone(),
        bind,
        auth: auth.clone(),
        // The listener presents the coordinator's live certificate, so a swap after an address
        // change reaches the next pairing without a restart.
        certificate: Arc::clone(certificate),
        remote_admin: args.allow_remote_admin,
        max_preauth_per_ip: args.max_preauth_per_ip,
        on_accept: None,
    })
}

/// Records one token-enrollment listener (see [`crate::enroll`]) for `auth.role` with the access
/// switches, at `explicit`, else `base`'s host `offset` ports up. `None` (no listener at all)
/// under `--insecure-no-tls` (no `auth`).
///
/// The listener opens when Allow pairing is on (and, for the worker side, Accept render
/// computers); with pairing off it exists, closed, so the switch can open it later. Builds its
/// own pair of connection limiters rather than sharing the matching viewer or worker listener's
/// `--max-connections` limiter (see [`enroll::ENROLL_MAX_CONNECTIONS`]).
///
/// Returns the listener's [`enroll::EnrollRegistry`] (the control API issues pairing codes from
/// it; it refuses them while pairing is off).
pub(super) fn start_enrollment(
    args: &ServeArgs,
    explicit: Option<&str>,
    base: SocketAddr,
    offset: u16,
    (auth, certificate): (Option<&Auth>, Option<&Arc<crate::certs::SwappableCert>>),
    access: &live_access::LiveAccess,
    on_accept: Option<enroll::AcceptHook>,
) -> Result<Option<Arc<enroll::EnrollRegistry>>, String> {
    let (Some(auth), Some(certificate)) = (auth, certificate) else {
        return Ok(None);
    };
    let flag = match auth.role {
        PeerRole::Viewer => "--enroll-bind",
        PeerRole::Worker => "--worker-enroll-bind",
        // Remote administration shares the viewer port and the viewer enrollment listener.
        PeerRole::Monitor | PeerRole::Admin => return Ok(None),
    };
    let bind = addresses::derived_addr(explicit, base, offset, flag, args.allow_remote)?;
    let Some(mut spec) = enroll_spec(args, bind, auth, certificate) else {
        return Ok(None); // `tls::build_transport` already requires the certificate paths.
    };
    spec.on_accept = on_accept;
    let registry = match auth.role {
        PeerRole::Worker => access.install_worker_enroll(spec)?,
        _ => access.install_viewer(spec)?,
    };
    Ok(Some(registry))
}
