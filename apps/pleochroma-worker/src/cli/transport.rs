//! How `serve` talks to its peers: mutual TLS, or plain TCP. Everything that needs TLS (trusting
//! any client certificate, the pairing listeners, the worker port) is a field of the TLS
//! variant, so a plain-TCP `serve` cannot carry a worker bind or a pairing address that nothing
//! would ever open.

use super::args::ServeArgs;
use std::path::{Path, PathBuf};

/// The state a live switch starts in. A switch that starts [`Start::Off`] can be turned on while
/// `serve` runs, which opens its listener at the configured address, so the address stays with
/// the switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Start {
    /// Open from the start (the default).
    #[default]
    On,
    /// Closed until it is turned on (`--no-enroll`, `--no-workers`).
    Off,
}

/// The viewer pairing listener: `--no-enroll` and `--enroll-bind`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PairingPort {
    /// `--no-enroll` is [`Start::Off`]; it closes the worker pairing listener as well.
    pub start: Start,
    /// `--enroll-bind`: the address. Defaults to the host of `--bind`, one port up (7879 for
    /// the default 7878).
    pub bind: Option<String>,
}

/// The port joining workers dial, with its pairing listener and allowlist: `--no-workers`,
/// `--worker-bind`, `--worker-enroll-bind` and `--worker-allowlist`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkerPort {
    /// `--no-workers` is [`Start::Off`]: the port (and its pairing listener) stays closed until
    /// Accept render computers is turned on.
    pub start: Start,
    /// `--worker-bind`: the address. Defaults to the host of `--bind`, two ports up (7880).
    pub bind: Option<String>,
    /// `--worker-enroll-bind`: the worker pairing listener. Defaults to the worker port's host,
    /// one port up (7881).
    pub enroll_bind: Option<String>,
    /// `--worker-allowlist`: fingerprints of trusted worker certificates. Defaults to
    /// `allowlist-workers.txt` next to `--ca`.
    pub allowlist: Option<PathBuf>,
}

/// What `serve` does with TLS on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TlsServing {
    /// `--trust-any-client-cert`: accept any client certificate that chains to the CA, skipping
    /// the allowlists.
    pub trust_any_client_cert: bool,
    /// The viewer pairing listener.
    pub pairing: PairingPort,
    /// The worker port.
    pub workers: WorkerPort,
}

/// How `serve` talks to its peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transport {
    /// Mutual TLS against `--ca` (the default).
    Tls(TlsServing),
    /// `--insecure-no-tls`: plain TCP, loopback only. It has no client certificates, no pairing
    /// and no worker port; the flags that set those are dropped.
    InsecureNoTls,
}

impl Default for Transport {
    fn default() -> Self {
        Self::Tls(TlsServing::default())
    }
}

impl ServeArgs {
    /// The TLS side of the transport; `None` for plain TCP.
    #[must_use]
    pub const fn tls(&self) -> Option<&TlsServing> {
        match &self.transport {
            Transport::Tls(tls) => Some(tls),
            Transport::InsecureNoTls => None,
        }
    }

    /// `--insecure-no-tls` was given.
    #[must_use]
    pub const fn insecure_no_tls(&self) -> bool {
        matches!(self.transport, Transport::InsecureNoTls)
    }

    /// TLS is on and `--trust-any-client-cert` was given.
    #[must_use]
    pub const fn trust_any_client_cert(&self) -> bool {
        match &self.transport {
            Transport::Tls(tls) => tls.trust_any_client_cert,
            Transport::InsecureNoTls => false,
        }
    }

    /// The pairing listeners start closed: `--no-enroll`, or plain TCP (it has none).
    #[must_use]
    pub const fn no_enroll(&self) -> bool {
        match &self.transport {
            Transport::Tls(tls) => matches!(tls.pairing.start, Start::Off),
            Transport::InsecureNoTls => true,
        }
    }

    /// The worker port starts closed: `--no-workers`, or plain TCP (it has none).
    #[must_use]
    pub const fn no_workers(&self) -> bool {
        match &self.transport {
            Transport::Tls(tls) => matches!(tls.workers.start, Start::Off),
            Transport::InsecureNoTls => true,
        }
    }

    /// `--enroll-bind`, with TLS.
    #[must_use]
    pub fn enroll_bind(&self) -> Option<&str> {
        self.tls()?.pairing.bind.as_deref()
    }

    /// `--worker-bind`, with TLS.
    #[must_use]
    pub fn worker_bind(&self) -> Option<&str> {
        self.tls()?.workers.bind.as_deref()
    }

    /// `--worker-enroll-bind`, with TLS.
    #[must_use]
    pub fn worker_enroll_bind(&self) -> Option<&str> {
        self.tls()?.workers.enroll_bind.as_deref()
    }

    /// `--worker-allowlist`, with TLS.
    #[must_use]
    pub fn worker_allowlist(&self) -> Option<&Path> {
        self.tls()?.workers.allowlist.as_deref()
    }
}
