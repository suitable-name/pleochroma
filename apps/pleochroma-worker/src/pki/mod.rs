//! `cert init` / `cert issue-server` / `cert issue-client`.
//!
//! An in-process private CA for `pleochroma-worker`'s mutual TLS, with four client roles (viewer,
//! joining worker, and the remote-administration monitor and admin -- see [`role`]).
//!
//! Certificate generation: the CLI operations write PEM files to disk, and
//! [`issue_client_in_memory`] mints a bundle for token enrollment without touching the disk.
//! Files are written through [`crate::blocks::atomic_write`] (a synced temporary file and a
//! rename; a private key with owner-only rights). A client bundle is put into its folder as one
//! set through [`crate::enroll_client::put_bundle`]. Loading a bundle into `rustls` configs lives
//! in [`pleochroma_net::tls`], which `apps/pleochroma-cut` shares.
//!
//! # Why a private CA rather than a public one
//!
//! The worker is addressed by IP on a LAN or private host, which no public CA issues for.
//! The same operator runs both ends of the trust relationship, so a third party's vouching
//! adds nothing.
//!
//! # Layout
//!
//! ```text
//! <pki-dir>/
//!   ca.pem          CA certificate (public -- ships to every worker and every viewer)
//!   ca.key          CA private key (sensitive -- ACL-restricted, never leaves this dir)
//!   server.pem       the coordinator's (`serve`'s) certificate (public)
//!   server.key       the coordinator's private key (sensitive -- ACL-restricted)
//!   allowlist-viewers.txt  trusted VIEWER certificate fingerprints -- see `pleochroma_net::tls`
//!                          (a pre-role `allowlist.txt` keeps serving until this exists)
//!   allowlist-workers.txt  trusted WORKER certificate fingerprints (coordinator worker port)
//!   allowlist-monitors.txt trusted MONITOR certificate fingerprints (remote administration)
//!   allowlist-admins.txt   trusted ADMIN certificate fingerprints (remote administration)
//!   issue.secret     the operator secret `cert issue-token` presents (hex, owner-only)
//!
//! <bundle-dir>/        (from `issue-client --out`, copied to the viewer/worker machine)
//!   ca.pem
//!   client.pem
//!   client.key        (sensitive -- ACL-restricted)
//! ```
//!
//! A worker certificate's Common Name is `worker:<name>` (`--role worker`; `issue-client`
//! takes `viewer` or `worker`, the other two roles come from `cert issue-token --role`); see
//! [`role`] for how roles are recorded and checked.
//!
//! Every command that signs re-derives the CA's signing identity from the saved
//! `ca.pem`/`ca.key` in `<pki-dir>` (via [`rcgen::Issuer::from_ca_cert_pem`]), because the
//! key is not kept in memory between commands; the running coordinator only signs through
//! [`issue_client_in_memory`] and the address watch's reissue.
//!
//! # Certificate lifetimes and why they're long
//!
//! CA: 10 years. Server/client leaf certs: 5 years, never beyond the CA's own end. There is no
//! CRL or OCSP -- revocation is the fingerprint [`Allowlist`](pleochroma_net::tls::Allowlist),
//! edited by hand -- so expiry is a backstop, not the primary revocation path. The address
//! watch renews the server certificate [`crate::certs::watch::RENEW_BEFORE`] ahead of its end.
//! Long lifetimes trade a weaker backstop for not re-enrolling every LAN machine every few
//! months.
//!
//! Every `not_before` is backdated by [`NOT_BEFORE_SLACK_DAYS`] from issuance, so a
//! worker or viewer whose clock is a little behind doesn't reject a freshly issued
//! certificate as not-yet-valid.
//!
//! # Errors
//!
//! Fallible functions return [`PkiError`] so callers can match on the failure kind. Its
//! [`Display`](std::fmt::Display) text is the message printed to the user.
//! `crate::enroll::registry::EnrollIssueError` wraps it.

use crate::blocks::atomic_write::{write_atomic, write_private_key_atomic};
pub(crate) use files::ca_not_after;
use files::{ca_params, load_ca_key, write_server_pair};
use pleochroma_net::{messages::PeerRole, tls};
use rcgen::{CertificateParams, DnType, ExtendedKeyUsagePurpose, Issuer, KeyPair, KeyUsagePurpose};
use std::{
    fmt,
    net::IpAddr,
    path::{Path, PathBuf},
};
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

mod files;
pub mod role;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_halfway;

pub use role::{
    ADMIN_ALLOWLIST_FILE, ADMIN_CN_PREFIX, LEGACY_ALLOWLIST_FILE, MONITOR_ALLOWLIST_FILE,
    MONITOR_CN_PREFIX, VIEWER_ALLOWLIST_FILE, WORKER_ALLOWLIST_FILE, WORKER_CN_PREFIX,
    admin_allowlist_in, allowlist_in, monitor_allowlist_in, role_of_certificate,
    viewer_allowlist_in, worker_allowlist_in, worker_label_of_certificate,
};

/// File name of the CA certificate.
pub const CA_CERT_FILE: &str = "ca.pem";
/// File name of the CA private key.
pub const CA_KEY_FILE: &str = "ca.key";
/// File name of the server certificate.
pub const SERVER_CERT_FILE: &str = "server.pem";
/// File name of the server private key.
pub const SERVER_KEY_FILE: &str = "server.key";
/// File name of the client certificate.
pub const CLIENT_CERT_FILE: &str = "client.pem";
/// File name of the client private key.
pub const CLIENT_KEY_FILE: &str = "client.key";

const CA_LIFETIME_DAYS: i64 = 365 * 10;
const LEAF_LIFETIME_DAYS: i64 = 365 * 5;
/// How far back to backdate every certificate's `not_before`, to absorb clock skew
/// between the issuing machine and whichever machine checks validity later.
const NOT_BEFORE_SLACK_DAYS: i64 = 1;

/// Everything that can go wrong generating or loading this module's certificates and keys.
#[derive(Debug)]
pub enum PkiError {
    /// A plain filesystem operation on `path` failed. `verb` is "create", "write" or "read",
    /// and the message reads "could not {verb} {path}: {source}".
    Io {
        verb: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    /// [`init`] refuses to overwrite an existing CA at `dir`.
    CaAlreadyExists { dir: PathBuf },
    /// [`load_ca`] couldn't read `<dir>/ca.pem` or `<dir>/ca.key` back from disk --
    /// distinct from [`Self::Io`] because the message also points at `cert init`.
    CaFileUnreadable {
        path: PathBuf,
        dir: PathBuf,
        source: std::io::Error,
    },
    /// [`issue_server`] was given neither `--host` nor `--ip`.
    NoServerSan,
    /// [`sign_client_leaf`] was given an empty (or all-whitespace) `--name`.
    EmptyClientName,
    /// A VIEWER certificate was requested for a `--name` starting with
    /// [`WORKER_CN_PREFIX`], [`MONITOR_CN_PREFIX`] or [`ADMIN_CN_PREFIX`], which would
    /// make it look like that role's certificate.
    ReservedRolePrefix { name: String },
    /// An [`rcgen`] operation failed (key generation, building a SAN list, self-signing, or
    /// leaf-signing). `context` names the step.
    Rcgen {
        context: &'static str,
        source: rcgen::Error,
    },
    /// [`load_ca`] found `ca.key`/`ca.pem` on disk but [`rcgen`] couldn't parse it back
    /// into a signing identity.
    RcgenAtPath { path: PathBuf, source: rcgen::Error },
    /// A message already formatted by a helper outside this module, such as
    /// [`pleochroma_net::tls::write_private_key_pem`]. Printed verbatim.
    Message(String),
    /// [`pleochroma_net::tls::load_certs`] couldn't parse the certificate at `path`.
    Certificate {
        path: PathBuf,
        source: tls::TlsError,
    },
    /// [`issue_client`] issued the certificate and wrote the bundle to `out_dir`, but
    /// couldn't append its fingerprint to the allowlist at `path` -- the caller is
    /// told the exact line to add by hand.
    AllowlistUpdate {
        out_dir: PathBuf,
        path: PathBuf,
        fingerprint_hex: String,
        name: String,
        // Boxed to keep `PkiError` small.
        source: Box<tls::TlsError>,
    },
}

impl fmt::Display for PkiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { verb, path, source } => {
                write!(f, "could not {verb} {}: {source}", path.display())
            }
            Self::CaAlreadyExists { dir } => write!(
                f,
                "{} already contains a CA ({CA_CERT_FILE} and/or {CA_KEY_FILE}) -- refusing to overwrite it, since \
                 that would invalidate every certificate already issued from it. Remove those files yourself first \
                 if you really mean to start over.",
                dir.display()
            ),
            Self::CaFileUnreadable { path, dir, source } => write!(
                f,
                "could not read {}: {source} (run `pleochroma-worker cert init --dir {}` first)",
                path.display(),
                dir.display()
            ),
            Self::NoServerSan => write!(
                f,
                "issue-server requires at least one --host or --ip: rustls ignores Common Name entirely, so a \
                 certificate with no Subject Alternative Name can never be validated by a mutual-TLS client -- see \
                 --help"
            ),
            Self::EmptyClientName => write!(f, "--name must not be empty"),
            Self::ReservedRolePrefix { name } => write!(
                f,
                "--name {name:?} starts with {WORKER_CN_PREFIX:?}, {MONITOR_CN_PREFIX:?} or {ADMIN_CN_PREFIX:?}, which \
                 mark WORKER, MONITOR and ADMIN certificates and come only from the role the certificate is issued \
                 for -- pick another name, or pass --role worker for a worker certificate (monitor and admin \
                 certificates come from `cert issue-token --role monitor|admin`)"
            ),
            Self::Rcgen { context, source } => write!(f, "{context}: {source}"),
            Self::RcgenAtPath { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Message(msg) => f.write_str(msg),
            Self::Certificate { path, source } => write!(f, "{}: {source}", path.display()),
            Self::AllowlistUpdate {
                out_dir,
                path,
                fingerprint_hex,
                name,
                source,
            } => write!(
                f,
                "issued the certificate at {} but could not update {}: {source} -- add this line to it by hand: \
                 {fingerprint_hex}  # {name}",
                out_dir.display(),
                path.display()
            ),
        }
    }
}

impl std::error::Error for PkiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } | Self::CaFileUnreadable { source, .. } => Some(source),
            Self::Rcgen { source, .. } | Self::RcgenAtPath { source, .. } => Some(source),
            Self::Certificate { source, .. } => Some(source),
            Self::AllowlistUpdate { source, .. } => Some(source.as_ref()),
            Self::CaAlreadyExists { .. }
            | Self::NoServerSan
            | Self::EmptyClientName
            | Self::ReservedRolePrefix { .. }
            | Self::Message(_) => None,
        }
    }
}

/// Lets `?` convert the `String` error of [`pleochroma_net::tls::write_private_key_pem`].
impl From<String> for PkiError {
    fn from(msg: String) -> Self {
        Self::Message(msg)
    }
}

fn not_before_with_skew_slack() -> OffsetDateTime {
    OffsetDateTime::now_utc() - Duration::days(NOT_BEFORE_SLACK_DAYS)
}

fn not_after(lifetime_days: i64) -> OffsetDateTime {
    OffsetDateTime::now_utc() + Duration::days(lifetime_days)
}

/// `pleochroma-worker cert init --dir <pki-dir>`: generates a new private CA keypair and
/// self-signed certificate.
///
/// Refuses to run if `<pki-dir>` already contains a CA (`ca.pem` and `ca.key`), since
/// overwriting one would invalidate every certificate issued from it. There is no `--force`:
/// removing the old files is a deliberate step. Only one of the two files is the leftover of an
/// `init` that stopped half way and is finished: a lone `ca.key` gets its certificate, a lone
/// `ca.pem` (which can sign nothing) is replaced together with a new key.
///
/// The key is written first and the certificate second, each through a synced temporary file,
/// and a failure after the key removes the key this call wrote.
///
/// # Errors
///
/// A human-readable message if `dir` can't be created, already has a CA, key
/// generation/self-signing fails, or the CA files can't be written (including a Windows
/// ACL failure restricting `ca.key`; see [`pleochroma_net::tls::write_private_key_pem`]).
pub fn init(dir: &Path) -> Result<(), PkiError> {
    std::fs::create_dir_all(dir).map_err(|source| PkiError::Io {
        verb: "create",
        path: dir.to_path_buf(),
        source,
    })?;

    let ca_cert_path = dir.join(CA_CERT_FILE);
    let ca_key_path = dir.join(CA_KEY_FILE);
    let (cert_present, key_present) = (ca_cert_path.exists(), ca_key_path.exists());
    if cert_present && key_present {
        return Err(PkiError::CaAlreadyExists {
            dir: dir.to_path_buf(),
        });
    }

    // One file of the pair is the leftover of an `init` that stopped half way. A certificate
    // without its key can sign nothing, so a new CA replaces it; a key without its certificate
    // is kept and gets the certificate it never received.
    let key_pair = if key_present {
        tracing::warn!(
            "pleochroma-worker cert init: {} has no {CA_CERT_FILE} next to it (an earlier init stopped half way) -- finishing it with the existing key",
            ca_key_path.display()
        );
        load_ca_key(&ca_key_path)?
    } else {
        if cert_present {
            tracing::warn!(
                "pleochroma-worker cert init: {} has no {CA_KEY_FILE} next to it, so it cannot sign anything -- replacing it with a new CA",
                ca_cert_path.display()
            );
        }
        KeyPair::generate().map_err(|source| PkiError::Rcgen {
            context: "CA key generation failed",
            source,
        })?
    };
    let params = ca_params()?;
    let cert = params
        .self_signed(&key_pair)
        .map_err(|source| PkiError::Rcgen {
            context: "CA self-signing failed",
            source,
        })?;

    // The key first, the certificate second, each through a temporary file that is synced and
    // renamed. A failure after the key removes the key this call created, so no half pair stays.
    if !key_present {
        write_private_key_atomic(&ca_key_path, &Zeroizing::new(key_pair.serialize_pem()))?;
    }
    if let Err(source) = write_atomic(&ca_cert_path, cert.pem().as_bytes()) {
        if !key_present {
            let _ = std::fs::remove_file(&ca_key_path);
        }
        return Err(PkiError::Io {
            verb: "write",
            path: ca_cert_path,
            source,
        });
    }

    tracing::info!(
        "pleochroma-worker cert init: wrote {} and {} -- CA expires {} (UTC)",
        ca_cert_path.display(),
        ca_key_path.display(),
        params.not_after.date()
    );
    Ok(())
}

/// Reloads the CA's signing identity from `<dir>/ca.pem` and `<dir>/ca.key`, as saved
/// by [`init`]. Every signing reads the CA afresh: a `cert issue-*` command runs in a
/// process of its own, and a running coordinator calls this for each enrollment token and
/// each certificate reissue, so no CA key is kept in memory between two signings.
///
/// # Errors
///
/// A human-readable message (naming `dir` and suggesting `cert init`) if either file is
/// missing or unreadable, or can't be parsed back into a CA signing identity.
pub(crate) fn load_ca(dir: &Path) -> Result<Issuer<'static, KeyPair>, PkiError> {
    let ca_cert_path = dir.join(CA_CERT_FILE);
    let ca_key_path = dir.join(CA_KEY_FILE);

    let ca_pem =
        std::fs::read_to_string(&ca_cert_path).map_err(|source| PkiError::CaFileUnreadable {
            path: ca_cert_path.clone(),
            dir: dir.to_path_buf(),
            source,
        })?;
    // The CA key text is wiped when it goes out of scope.
    let ca_key_pem = Zeroizing::new(std::fs::read_to_string(&ca_key_path).map_err(|source| {
        PkiError::CaFileUnreadable {
            path: ca_key_path.clone(),
            dir: dir.to_path_buf(),
            source,
        }
    })?);

    let ca_key = KeyPair::from_pem(&ca_key_pem).map_err(|source| PkiError::RcgenAtPath {
        path: ca_key_path.clone(),
        source,
    })?;
    // `Issuer` pairs the stored CA certificate with its key; issuing a leaf reads only that
    // certificate.
    let issuer =
        Issuer::from_ca_cert_pem(&ca_pem, ca_key).map_err(|source| PkiError::RcgenAtPath {
            path: ca_cert_path.clone(),
            source,
        })?;

    Ok(issuer)
}

/// `pleochroma-worker cert issue-server --dir <pki-dir> --host <name> --ip <addr>`: issues
/// this worker's server certificate, signed by the CA in `<pki-dir>`.
///
/// `hosts` and `ips` become the certificate's DNS and IP Subject Alternative Names --
/// at least one is required. `rustls` ignores Common Name entirely for hostname/IP
/// verification, so a server certificate with no SAN can never be validated. The
/// coordinator's fixed TLS name ([`tls::COORDINATOR_TLS_NAME`]) is always added as one more
/// DNS name; it does not count toward the "at least one" rule.
///
/// # Errors
///
/// A human-readable message if both `hosts` and `ips` are empty, the CA can't be loaded
/// (see [`load_ca`]), signing fails, or the output files can't be written.
pub fn issue_server(dir: &Path, hosts: &[String], ips: &[IpAddr]) -> Result<(), PkiError> {
    issue_server_to(
        dir,
        &dir.join(SERVER_CERT_FILE),
        &dir.join(SERVER_KEY_FILE),
        hosts,
        ips,
    )
}

/// [`issue_server`] with the output files chosen.
///
/// Signs with the CA in `dir` and writes the certificate to `cert_path` and its key to `key_path`
/// (a coordinator started with custom `--cert` and `--key` keeps using those files).
///
/// Everything that can fail is done before the first target file changes: the certificate and
/// the key are each written to a staging file next to their target (synced, the key with its
/// restricted rights), and only then do two renames follow back to back, the certificate first.
/// A failure of the second rename puts the old certificate back, so an error leaves the old
/// pair in place. Only a crash exactly between the two renames can leave the new certificate
/// beside the old key; the next start (`crate::certs::migrate_server_certificate`) and the
/// address watch reissue such a pair that does not load.
///
/// # Errors
///
/// As [`issue_server`].
pub fn issue_server_to(
    dir: &Path,
    cert_path: &Path,
    key_path: &Path,
    hosts: &[String],
    ips: &[IpAddr],
) -> Result<(), PkiError> {
    if hosts.is_empty() && ips.is_empty() {
        return Err(PkiError::NoServerSan);
    }

    let ca_issuer = load_ca(dir)?;

    // Every server certificate carries the coordinator's fixed TLS name, so a pairing client
    // verifies it whatever address it dialed (see `pleochroma_net::tls::COORDINATOR_TLS_NAME`).
    let mut all_hosts: Vec<String> = hosts.to_vec();
    if !all_hosts
        .iter()
        .any(|h| h.eq_ignore_ascii_case(tls::COORDINATOR_TLS_NAME))
    {
        all_hosts.push(tls::COORDINATOR_TLS_NAME.to_string());
    }
    let mut sans: Vec<String> = all_hosts.clone();
    sans.extend(ips.iter().map(IpAddr::to_string));
    // `CertificateParams::new` classifies each string as IP or DNS by parsing it as an
    // `IpAddr` first, so passing them combined is equivalent to building SANs by hand.
    let mut params = CertificateParams::new(sans).map_err(|source| PkiError::Rcgen {
        context: "invalid --host/--ip value",
        source,
    })?;

    let common_name = hosts.first().cloned().unwrap_or_else(|| ips[0].to_string());
    params
        .distinguished_name
        .push(DnType::CommonName, common_name);
    params.not_before = not_before_with_skew_slack();
    params.not_after = files::leaf_not_after(dir);
    params.use_authority_key_identifier_extension = true;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::KeyEncipherment,
    ];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];

    let key_pair = KeyPair::generate().map_err(|source| PkiError::Rcgen {
        context: "server key generation failed",
        source,
    })?;
    let cert = params
        .signed_by(&key_pair, &ca_issuer)
        .map_err(|source| PkiError::Rcgen {
            context: "failed to sign the server certificate",
            source,
        })?;

    write_server_pair(
        cert_path,
        key_path,
        &cert.pem(),
        &Zeroizing::new(key_pair.serialize_pem()),
    )?;

    tracing::info!(
        "pleochroma-worker cert issue-server: wrote {} and {} (SANs: {}{}{}) -- expires {} (UTC)",
        cert_path.display(),
        key_path.display(),
        all_hosts.join(", "),
        if ips.is_empty() { "" } else { ", " },
        ips.iter()
            .map(IpAddr::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        params.not_after.date()
    );
    Ok(())
}

/// `pleochroma-worker cert issue-client --dir <pki-dir> --name <name> --out <bundle-dir>`
/// for a VIEWER -- [`issue_client_with_role`] with [`PeerRole::Viewer`].
///
/// # Errors
///
/// See [`issue_client_with_role`].
#[cfg(test)]
pub fn issue_client(dir: &Path, name: &str, out: &Path) -> Result<(), PkiError> {
    issue_client_with_role(dir, name, out, PeerRole::Viewer)
}

/// `pleochroma-worker cert issue-client --dir <pki-dir> --name <name> --out <bundle-dir>
/// [--role viewer|worker]`.
///
/// Issues a client certificate for `role` signed by the CA in `<pki-dir>`, writes a
/// self-contained bundle (`ca.pem`, `client.pem`, `client.key`) to `<bundle-dir>`, and
/// appends the new certificate's fingerprint to that role's allowlist in `<pki-dir>`
/// ([`allowlist_in`]: `allowlist-viewers.txt` or `allowlist-workers.txt`), so the
/// matching listener trusts it immediately -- no separate enrollment step.
///
/// The Common Name is `name` for a viewer and `worker:<name>` for a worker (see
/// [`role`]); unlike `issue-server`, no SAN is set since a client cert is never
/// validated by hostname.
///
/// # Errors
///
/// A human-readable message if `name` is empty (or a viewer name carrying the worker
/// prefix), the CA can't be loaded, signing fails, `bundle-dir` or its files can't be
/// written, or the fingerprint can't be appended to the allowlist (in which case the
/// printed message includes the line to add by hand).
pub fn issue_client_with_role(
    dir: &Path,
    name: &str,
    out: &Path,
    role: PeerRole,
) -> Result<(), PkiError> {
    let ca_issuer = load_ca(dir)?;
    let (cert, key_pair, not_after, common_name) =
        sign_client_leaf(&ca_issuer, name, role, files::leaf_not_after(dir))?;

    let ca_source_path = dir.join(CA_CERT_FILE);
    let ca_pem = std::fs::read_to_string(&ca_source_path).map_err(|source| PkiError::Io {
        verb: "read",
        path: ca_source_path.clone(),
        source,
    })?;
    let bundle = pleochroma_net::enroll::ClaimedBundle {
        ca_pem,
        client_cert_pem: cert.pem(),
        client_key_pem: Zeroizing::new(key_pair.serialize_pem()),
    };
    crate::enroll_client::put_bundle(out, &bundle).map_err(|source| PkiError::Io {
        verb: "write",
        path: out.to_path_buf(),
        source,
    })?;

    let fingerprint = tls::fingerprint(cert.der());
    let fingerprint_hex = tls::fingerprint_to_hex(&fingerprint);
    let allowlist_path = allowlist_in(dir, role);
    // The line records when the certificate ends, so the status can warn before it does.
    tls::append_to_allowlist_until(
        &allowlist_path,
        &fingerprint,
        &common_name,
        Some(not_after.unix_timestamp()),
    )
    .map_err(|source| PkiError::AllowlistUpdate {
        out_dir: out.to_path_buf(),
        path: allowlist_path.clone(),
        fingerprint_hex: fingerprint_hex.clone(),
        name: common_name.clone(),
        source: Box::new(source),
    })?;

    tracing::info!(
        "pleochroma-worker cert issue-client: wrote {} bundle {common_name:?} to {} ({CA_CERT_FILE}, {CLIENT_CERT_FILE}, \
         {CLIENT_KEY_FILE}) -- fingerprint {fingerprint_hex} added to {} -- expires {} (UTC)",
        role::role_name(role),
        out.display(),
        allowlist_path.display(),
        not_after.date()
    );
    Ok(())
}

/// The signing logic shared by [`issue_client_with_role`] and [`issue_client_in_memory`].
/// Returns the certificate, its key, its expiry and the Common Name it was issued under
/// ([`role::common_name_for`]).
///
/// # Errors
///
/// A human-readable message if `name` is empty, a viewer `name` carries the worker
/// prefix, or signing fails.
fn sign_client_leaf(
    ca_issuer: &Issuer<'static, KeyPair>,
    name: &str,
    role: PeerRole,
    leaf_end: OffsetDateTime,
) -> Result<(rcgen::Certificate, KeyPair, OffsetDateTime, String), PkiError> {
    // The name rule of every certificate and allowlist label (length limit, no control
    // characters), applied here so no issue path can leave it out.
    let name = tls::sanitize_allowlist_label(name);
    let name = name.as_str();
    let label = [WORKER_CN_PREFIX, MONITOR_CN_PREFIX, ADMIN_CN_PREFIX]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    if label.trim().is_empty() {
        return Err(PkiError::EmptyClientName);
    }
    let common_name =
        role::common_name_for(role, name).ok_or_else(|| PkiError::ReservedRolePrefix {
            name: name.to_string(),
        })?;

    let mut params =
        CertificateParams::new(Vec::<String>::new()).map_err(|source| PkiError::Rcgen {
            context: "unexpected error building an empty SAN list",
            source,
        })?;
    params
        .distinguished_name
        .push(DnType::CommonName, common_name.as_str());
    params.not_before = not_before_with_skew_slack();
    params.not_after = leaf_end;
    params.use_authority_key_identifier_extension = true;
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];

    let key_pair = KeyPair::generate().map_err(|source| PkiError::Rcgen {
        context: "client key generation failed",
        source,
    })?;
    let cert = params
        .signed_by(&key_pair, ca_issuer)
        .map_err(|source| PkiError::Rcgen {
            context: "failed to sign the client certificate",
            source,
        })?;

    Ok((cert, key_pair, params.not_after, common_name))
}

/// A freshly issued client certificate bundle, held entirely in memory.
///
/// The counterpart to the three files [`issue_client_with_role`] writes to
/// `<bundle-dir>`, for callers (`crate::enroll`) that must not write secret key material
/// to disk while an enrollment token is unclaimed.
pub struct InMemoryClientBundle {
    /// PEM text of the CA certificate at `<pki-dir>/ca.pem` -- included so the claiming
    /// side gets the same self-contained three-file bundle `issue_client` would write.
    pub ca_pem: String,
    /// The CA certificate's SHA-256 fingerprint -- what an enrollment token commits to,
    /// so a claiming client can verify this worker's identity before sending its bearer
    /// secret. See `pleochroma_net::token`'s doc comment.
    pub ca_fingerprint: tls::Fingerprint,
    /// PEM text of the issued client certificate.
    pub client_cert_pem: String,
    /// PEM text of the issued client certificate's private key.
    pub client_key_pem: Zeroizing<String>,
    /// The issued client certificate's SHA-256 fingerprint, appended to the role's
    /// allowlist only once the enrollment token is actually claimed (never at issue
    /// time -- see `crate::enroll`).
    pub client_fingerprint: tls::Fingerprint,
    /// The Common Name the certificate was issued under (`worker:<name>` for a worker).
    pub common_name: String,
    /// When the certificate ends: recorded on the allowlist line when the token is claimed.
    pub not_after: OffsetDateTime,
}

/// Mints a client certificate for `role` exactly like [`issue_client_with_role`] does,
/// but in memory only.
///
/// Same CA, lifetime, and `ClientAuth` leaf, returned as PEM strings instead of written
/// to `<bundle-dir>`, and never touches an allowlist. This is what makes token-based
/// enrollment possible -- `crate::enroll` holds the bundle in an
/// [`crate::enroll::EnrollRegistry`] entry until claimed or expired.
///
/// # Errors
///
/// Same as [`issue_client_with_role`]: a human-readable message if `name` is empty (or
/// a viewer name carrying the worker prefix), the CA can't be loaded, or signing fails.
pub fn issue_client_in_memory(
    dir: &Path,
    name: &str,
    role: PeerRole,
) -> Result<InMemoryClientBundle, PkiError> {
    let ca_issuer = load_ca(dir)?;
    let (cert, key_pair, not_after, common_name) =
        sign_client_leaf(&ca_issuer, name, role, files::leaf_not_after(dir))?;

    let ca_cert_path = dir.join(CA_CERT_FILE);
    let ca_pem = std::fs::read_to_string(&ca_cert_path).map_err(|source| PkiError::Io {
        verb: "read",
        path: ca_cert_path.clone(),
        source,
    })?;
    let ca_der = tls::load_certs(&ca_cert_path).map_err(|source| PkiError::Certificate {
        path: ca_cert_path.clone(),
        source,
    })?;
    let ca_fingerprint = tls::fingerprint(&ca_der[0]);
    let client_fingerprint = tls::fingerprint(cert.der());

    Ok(InMemoryClientBundle {
        ca_pem,
        ca_fingerprint,
        client_cert_pem: cert.pem(),
        client_key_pem: Zeroizing::new(key_pair.serialize_pem()),
        client_fingerprint,
        common_name,
        not_after,
    })
}

/// The default VIEWER allowlist of `serve --allowlist`, next to the `--ca` file.
///
/// See [`viewer_allowlist_in`]: `allowlist-viewers.txt`, or a legacy `allowlist.txt` while
/// only that exists.
#[must_use]
pub fn default_viewer_allowlist_path(ca_path: &Path) -> PathBuf {
    viewer_allowlist_in(&role::pki_dir_of(ca_path))
}

/// The default path `serve --worker-allowlist` uses when not given explicitly:
/// `allowlist-workers.txt` next to the `--ca` file.
#[must_use]
pub fn default_worker_allowlist_path(ca_path: &Path) -> PathBuf {
    worker_allowlist_in(&role::pki_dir_of(ca_path))
}
