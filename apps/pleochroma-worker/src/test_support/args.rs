//! The `serve` arguments and library file of a test coordinator.
//!
//! Status and settings tests use these helpers in every build. The fixtures in `server`
//! start a whole coordinator and require the `worker` feature.

use super::TempDir;
use crate::cli::{Command, ComputeMode, ServeArgs};
use std::path::{Path, PathBuf};

/// A fresh, empty library database file `name` in `dir`; returns its path. The asset cache of a
/// server started with it lives beside it.
///
/// # Panics
///
/// When the database cannot be created.
#[must_use]
pub fn empty_library(dir: &TempDir, name: &str) -> PathBuf {
    let path = dir.join(name);
    let text = path.to_str().expect("a temp path is UTF-8");
    drop(pleochroma_vault::db::sqlite::Database::new(Some(text)).expect("a fresh library opens"));
    path
}

/// `serve` args on ephemeral loopback ports without TLS, workers or enrollment, serving `db`:
/// the arguments of a bare `serve` line with the choices a test makes.
///
/// # Panics
///
/// When a bare `serve` line no longer parses to the serve command.
#[must_use]
pub fn insecure_args(db: PathBuf) -> ServeArgs {
    let Ok(Command::Serve(defaults)) = crate::cli::parse(&["serve".to_owned()]) else {
        panic!("`serve` must parse to the serve command");
    };
    ServeArgs {
        bind: "127.0.0.1:0".to_string(),
        threads: 2,
        transport: crate::cli::Transport::InsecureNoTls,
        compute_mode: ComputeMode::Hybrid,
        library: crate::cli::Library::Db(db),
        max_connections: 16,
        interactive_workers: 0,
        ..*defaults
    }
}

/// `serve` args for a coordinator on ephemeral loopback ports, TLS from `pki`, no own render lane,
/// serving `db`.
///
/// # Panics
///
/// When the empty viewer allowlist cannot be written.
#[must_use]
pub fn coordinator_args(pki: &Path, db: PathBuf) -> ServeArgs {
    // A viewer allowlist must exist for `serve` to start.
    let viewer_allowlist = crate::pki::viewer_allowlist_in(pki);
    if !viewer_allowlist.exists() {
        std::fs::write(&viewer_allowlist, "").expect("the allowlist is written");
    }
    ServeArgs {
        ca: Some(pki.join(crate::pki::CA_CERT_FILE)),
        cert: Some(pki.join(crate::pki::SERVER_CERT_FILE)),
        key: Some(pki.join(crate::pki::SERVER_KEY_FILE)),
        transport: ephemeral_tls(false),
        ..insecure_args(db)
    }
}

/// TLS with the pairing listener and the worker port open on ephemeral loopback ports;
/// `trust_any_client_cert` is the `--trust-any-client-cert` switch.
#[must_use]
pub fn ephemeral_tls(trust_any_client_cert: bool) -> crate::cli::Transport {
    let ephemeral = || Some("127.0.0.1:0".to_string());
    crate::cli::Transport::Tls(crate::cli::TlsServing {
        trust_any_client_cert,
        pairing: crate::cli::PairingPort {
            start: crate::cli::Start::On,
            bind: ephemeral(),
        },
        workers: crate::cli::WorkerPort {
            start: crate::cli::Start::On,
            bind: ephemeral(),
            enroll_bind: ephemeral(),
            allowlist: None,
        },
    })
}
