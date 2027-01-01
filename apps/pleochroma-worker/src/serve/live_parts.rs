//! The parts of [`super::live_access::LiveAccess`] that are not the enrollment listeners: the
//! worker port, the network announcement and what the certificate switch ends.

use super::tls::{Auth, TrustAny};
use crate::{
    certs::{Announcement, AnnouncerFactory, AnnouncerSlot},
    control::table::ConnectionTable,
};
use pleochroma_net::{
    messages::PeerRole,
    tls::{Allowlist, Fingerprint},
};
use std::{path::PathBuf, sync::MutexGuard, time::Duration};

#[cfg(feature = "worker")]
use crate::coordinator::{self, Registry, WorkerListener, WorkerListenerConfig};
#[cfg(feature = "worker")]
use std::{net::SocketAddr, sync::Arc, time::Instant};

/// How long closing one listener waits for its accept thread (and a closing port for its
/// handshakes) before it reports the port as not closed.
pub(super) const STOP_WAIT: Duration = Duration::from_secs(5);

/// The worker port, closable and openable again on the port it had.
#[cfg(feature = "worker")]
pub(super) struct PortPart {
    pub config: WorkerListenerConfig,
    pub registry: Arc<Registry>,
    pub table: ConnectionTable,
    pub running: Option<WorkerListener>,
    pub port: Option<SocketAddr>,
}

#[cfg(feature = "worker")]
impl PortPart {
    pub(super) fn open(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return Ok(());
        }
        let mut config = self.config.clone();
        config.bind_addr = self.port.unwrap_or(config.bind_addr);
        let listener = coordinator::spawn_worker_listener(config)?;
        self.port = Some(listener.addr);
        self.running = Some(listener);
        Ok(())
    }

    /// Stops the listener, closes the connections still in their handshake, disconnects every
    /// joined computer and returns when the port is free.
    pub(super) fn close(&mut self) -> Result<(), String> {
        let Some(listener) = self.running.take() else {
            return Ok(());
        };
        let end = Instant::now() + STOP_WAIT;
        listener.stop.stop();
        let ended = listener.exited.wait_until(end);
        listener.connections.close_all();
        // Their threads have ended when the set is empty, so no computer joins after the
        // removal below.
        let drained = listener.connections.wait_empty(end);
        for (info, _idle) in self.registry.workers() {
            self.registry
                .remove(info.worker_id, "Accept render computers was switched off");
        }
        // A computer a job holds right now is not idle in the registry: close its socket too.
        let _ = self.table.kill_where(|c| c.role == PeerRole::Worker);
        if ended && drained {
            Ok(())
        } else {
            Err(format!(
                "The worker port {} did not close in time.",
                listener.addr
            ))
        }
    }
}

/// The network announcement: where it lives and what it needs to start again.
#[derive(Clone)]
pub(super) struct AnnouncePart {
    pub slot: AnnouncerSlot,
    /// The CA file the announcement carries the fingerprint of.
    pub ca: Option<PathBuf>,
    /// The viewer port.
    pub port: u16,
    /// The viewer listener is bound to loopback: nobody on the network could connect.
    pub loopback: bool,
    /// Starts the announcement: the real mDNS one, or a test's own.
    pub factory: AnnouncerFactory,
}

impl AnnouncePart {
    fn lock(&self) -> MutexGuard<'_, Option<Box<dyn Announcement>>> {
        crate::blocks::lock::lock(&self.slot)
    }

    pub(super) fn running(&self) -> bool {
        self.lock().is_some()
    }

    pub(super) fn start(&self) -> Result<(), String> {
        if self.running() {
            return Ok(());
        }
        if self.loopback {
            return Err("This coordinator listens on this computer only, so there is nobody on the network to announce to.".to_owned());
        }
        let announcer = (self.factory)(self.ca.as_deref(), self.port)
            .ok_or_else(|| "The announcement could not start; the log says why.".to_owned())?;
        *self.lock() = Some(announcer);
        Ok(())
    }

    /// Ends the announcement (its goodbye goes out as the announcer drops).
    pub(super) fn stop(&self) {
        let announcer = self.lock().take();
        drop(announcer);
    }
}

/// What the certificate switch needs to end the connections it refuses.
pub(super) struct TrustPart {
    pub viewer: Auth,
    pub worker: Option<Auth>,
    /// Default allowlists that may not exist yet (a coordinator that started with the switch
    /// on): created empty before the switch turns off, which trusts nobody until a pairing.
    pub create_missing: Vec<PathBuf>,
    pub table: ConnectionTable,
    #[cfg(feature = "worker")]
    pub registry: Option<Arc<Registry>>,
}

/// The list of `auth` read now; `None` when it cannot be read (it then trusts nobody).
fn read_list(auth: &Auth) -> Option<Allowlist> {
    auth.allowlist
        .as_deref()
        .and_then(|path| Allowlist::load(path).ok())
}

fn listed(list: Option<&Allowlist>, fingerprint: &Fingerprint) -> bool {
    list.is_some_and(|list| list.contains(fingerprint))
}

impl TrustPart {
    pub(super) const fn switch(&self) -> &TrustAny {
        self.viewer.trust_switch()
    }

    /// Turns the switch off and ends every connection whose certificate is not on its list.
    pub(super) fn turn_off(&self, errors: &mut Vec<String>) {
        for path in &self.create_missing {
            if let Err(error) = super::tls::create_missing_default_allowlist(path) {
                errors.push(error);
            }
        }
        // Off first: a handshake from now on is judged by the lists. What is connected already is
        // ended below; a connection that races this is caught by its own check after listing.
        self.switch().set(false);
        let viewers = read_list(&self.viewer);
        let workers = self.worker.as_ref().map(read_list);
        #[cfg(feature = "worker")]
        self.end_joined_workers(workers.as_ref());
        let ended = self.table.kill_where(|c| match c.role {
            PeerRole::Viewer => !listed(viewers.as_ref(), &c.fingerprint),
            PeerRole::Worker => workers
                .as_ref()
                .is_none_or(|list| !listed(list.as_ref(), &c.fingerprint)),
            // Their own lists are enforced with or without the switch.
            PeerRole::Monitor | PeerRole::Admin => false,
        });
        tracing::info!(
            "pleochroma-worker serve: Accept any certificate switched off, {ended} connection(s) ended"
        );
    }

    /// Removes the joined computers whose certificate is not on the worker list.
    #[cfg(feature = "worker")]
    fn end_joined_workers(&self, workers: Option<&Option<Allowlist>>) {
        let Some(registry) = &self.registry else {
            return;
        };
        let refused: Vec<SocketAddr> = self
            .table
            .list()
            .into_iter()
            .filter(|c| c.role == PeerRole::Worker)
            .filter(|c| workers.is_none_or(|list| !listed(list.as_ref(), &c.fingerprint)))
            .filter_map(|c| c.peer)
            .collect();
        for (info, _idle) in registry.workers() {
            if info.peer.is_some_and(|peer| refused.contains(&peer)) {
                registry.remove(
                    info.worker_id,
                    "its certificate is no longer trusted (Accept any certificate was switched off)",
                );
            }
        }
    }
}
