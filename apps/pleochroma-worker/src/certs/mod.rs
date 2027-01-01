//! The coordinator's server certificate: names, hot swap and migration.
//!
//! Every server certificate carries the fixed name
//! [`COORDINATOR_TLS_NAME`](pleochroma_net::tls::COORDINATOR_TLS_NAME) as a DNS name, so
//! a pairing client verifies it whatever address it dialed. It also lists the current LAN
//! IPv4 addresses, `localhost`, `127.0.0.1` and any extra names (VPN or DNS) for older clients
//! and for `join`. [`certificate_names`] decides that list. The extra names have one source, the
//! settings ([`names`]); a certificate is never built from the one it replaces.
//!
//! - [`SwappableCert`] is the `rustls` certificate resolver of the server
//!   configs; a new certificate replaces the old one without restarting a listener.
//! - [`watch`] checks the LAN addresses every 10 seconds and, when they change, mints a new
//!   certificate with the same CA and swaps it in.
//! - [`migrate_server_certificate`] reissues, on the first start of 0.12.0, a server
//!   certificate that lacks the fixed name. The CA stays, so paired devices keep working, and
//!   the operator's names stay too: [`names::configured_extra_names`] takes them from the old
//!   certificate into the settings once, before the new certificate is built.
//!
//! Issuing itself is [`crate::pki::issue_server`]; this module only chooses the names and
//! moves the result into the running listeners.

use crate::{
    cli::ServeArgs,
    pki::{self, PkiError},
};
use pleochroma_net::{netinfo::LanAddress, tls};
use rustls::sign::CertifiedKey;
use std::{
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
};

pub mod names;
mod resolver;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_names;
#[cfg(test)]
mod tests_pair;
#[cfg(test)]
mod tests_refresh;
#[cfg(test)]
mod tests_watch;
pub mod watch;

pub use names::{configured_extra_names, operator_names_in, remember_issued_names};
pub use resolver::SwappableCert;
pub use watch::{
    AddressWatch, Announcement, AnnouncerFactory, AnnouncerSlot, CertificateRefresh,
    CertificateSwap, SwapHook, announcing_hook, announcing_slot_hook,
};

/// The LAN addresses a certificate lists: the physical adapters' addresses, in the order
/// [`pleochroma_net::netinfo::lan_ipv4`] gave them.
///
/// Virtual adapters (Hyper-V, WSL, Docker, VPN tunnels) are left out unless nothing else exists.
#[must_use]
pub fn certificate_lan_addresses(lan: &[LanAddress]) -> Vec<Ipv4Addr> {
    let mut physical: Vec<Ipv4Addr> = lan
        .iter()
        .filter(|a| !a.virtual_adapter)
        .map(|a| a.addr)
        .collect();
    if physical.is_empty() {
        physical = lan.iter().map(|a| a.addr).collect();
    }
    // Not `dedup`: it drops only neighbours, and an address that two adapters report need not
    // sit next to its twin.
    let mut unique: Vec<Ipv4Addr> = Vec::with_capacity(physical.len());
    for addr in physical {
        if !unique.contains(&addr) {
            unique.push(addr);
        }
    }
    unique
}

/// The DNS names and IP addresses of a server certificate.
///
/// DNS names: the fixed name, `localhost`, then `extra_names` (blank entries and
/// duplicates dropped; an entry that is an IP address moves to the IP list). IP
/// addresses: `127.0.0.1`, then [`certificate_lan_addresses`].
#[must_use]
pub fn certificate_names(lan: &[LanAddress], extra_names: &[String]) -> (Vec<String>, Vec<IpAddr>) {
    let mut hosts: Vec<String> = vec![tls::COORDINATOR_TLS_NAME.to_string(), "localhost".into()];
    let mut ips: Vec<IpAddr> = vec![IpAddr::V4(Ipv4Addr::LOCALHOST)];

    for name in extra_names {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        if let Ok(ip) = name.parse::<IpAddr>() {
            if !ips.contains(&ip) {
                ips.push(ip);
            }
        } else if !hosts.iter().any(|h| h.eq_ignore_ascii_case(name)) {
            hosts.push(name.to_string());
        }
    }
    for addr in certificate_lan_addresses(lan) {
        let ip = IpAddr::V4(addr);
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    (hosts, ips)
}

/// The files of a coordinator's server certificate.
///
/// A coordinator started with `--cert` and `--key` keeps using exactly those files when its
/// certificate is migrated or reissued; the CA that signs it is the one in the folder of
/// `--ca`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFiles {
    /// The folder holding the CA (`ca.pem` and `ca.key`) that signs the certificate.
    pub ca_dir: PathBuf,
    /// The certificate file.
    pub cert: PathBuf,
    /// The private key file.
    pub key: PathBuf,
}

impl ServerFiles {
    /// The default layout: `server.pem` and `server.key` next to the CA in `dir`.
    #[must_use]
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            ca_dir: dir.to_path_buf(),
            cert: dir.join(pki::SERVER_CERT_FILE),
            key: dir.join(pki::SERVER_KEY_FILE),
        }
    }

    /// The files a `serve` started with `args` uses: `--cert` and `--key` when given, else the
    /// defaults next to `--ca`. `None` without `--ca`.
    #[must_use]
    pub fn from_args(args: &ServeArgs) -> Option<Self> {
        let default = Self::in_dir(&pki::role::pki_dir_of(args.ca.as_deref()?));
        Some(Self {
            cert: args.cert.clone().unwrap_or(default.cert),
            key: args.key.clone().unwrap_or(default.key),
            ca_dir: default.ca_dir,
        })
    }
}

/// Issues the coordinator's server certificate into `files`, signed by the CA in `files.ca_dir`.
///
/// The certificate is derived from one source: the names of [`certificate_names`], which are
/// the fixed names, `extra_names` (the settings' extra names, see [`configured_extra_names`])
/// and the addresses the computer has now. Nothing is carried over from the certificate it
/// replaces, so a name removed from the settings is gone from the next certificate, and the
/// addresses of networks the computer has left do not pile up.
///
/// # Errors
///
/// Whatever [`crate::pki::issue_server_to`] returns: no CA in the folder, a signing failure or
/// an unwritable file.
pub fn issue_server_certificate(
    files: &ServerFiles,
    extra_names: &[String],
    lan: &[LanAddress],
) -> Result<(), PkiError> {
    let (hosts, ips) = certificate_names(lan, extra_names);
    pki::issue_server_to(&files.ca_dir, &files.cert, &files.key, &hosts, &ips)
}

/// Whether the DER certificate lists the fixed coordinator name in its alternative names.
///
/// The name must be a DNS name in the Subject Alternative Name extension (the name in the
/// subject does not count: a client verifies the extension). A certificate that cannot be parsed lists nothing.
#[must_use]
pub fn certificate_has_fixed_name(der: &[u8]) -> bool {
    pki::role::subject_alt_names(der).is_ok_and(|(names, _)| {
        names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(tls::COORDINATOR_TLS_NAME))
    })
}

/// Whether the DER certificate lists every address in `ips` as an IP address in its Subject
/// Alternative Name extension. A certificate that cannot be parsed lists nothing.
#[must_use]
pub fn certificate_lists_addresses(der: &[u8], ips: &[Ipv4Addr]) -> bool {
    pki::role::subject_alt_names(der)
        .is_ok_and(|(_, listed)| ips.iter().all(|ip| listed.contains(&IpAddr::V4(*ip))))
}

/// The first start of a version that knows the fixed name: reissues the server certificate in
/// `files` if it lacks that name.
///
/// The new certificate is signed by the same CA, so every paired device (which pins that
/// CA) keeps working; only the certificate and key files change. Every name the old
/// certificate listed as the operator's own stays in the new one: the caller passes the settings'
/// names ([`configured_extra_names`], which imports the old certificate's names once), so a
/// client that dials `--host` or `--ip` names, or joins over a VPN, still verifies the
/// certificate. A
/// missing certificate file is not a migration (the wizard or `cert issue-server` creates it)
/// and returns `false`. A certificate and key that do not load together (a mismatch, an empty
/// file) are reissued too whenever the CA key is in `files.ca_dir`. Returns `true` when it
/// reissued, after logging one plain line.
///
/// # Errors
///
/// [`PkiError::Certificate`] if the certificate exists but cannot be read, otherwise
/// whatever [`issue_server_certificate`] returns.
pub fn migrate_server_certificate(
    files: &ServerFiles,
    extra_names: &[String],
    lan: &[LanAddress],
) -> Result<bool, PkiError> {
    if !files.cert.exists() {
        return Ok(false);
    }
    // A certificate and key that do not load together (a reissue that stopped half way, an empty
    // file) would stop `serve` at its start: with the CA key at hand, a new pair is issued.
    if files.ca_dir.join(pki::CA_KEY_FILE).exists()
        && let Err(problem) = load_certified_key(&files.cert, &files.key)
    {
        tracing::warn!(
            "pleochroma-worker: the server certificate and key do not load together ({problem}) -- issuing a new pair with the same CA"
        );
        issue_server_certificate(files, extra_names, lan)?;
        return Ok(true);
    }
    let chain = tls::load_certs(&files.cert).map_err(|source| PkiError::Certificate {
        path: files.cert.clone(),
        source,
    })?;
    if chain.iter().any(|c| certificate_has_fixed_name(c.as_ref())) {
        return Ok(false);
    }
    issue_server_certificate(files, extra_names, lan)?;
    tracing::info!(
        "pleochroma-worker: reissued the server certificate {} with the fixed name {} (same CA, the old names stay, paired devices keep working)",
        files.cert.display(),
        tls::COORDINATOR_TLS_NAME
    );
    Ok(true)
}

/// Loads a certificate chain and its private key from PEM files into a `rustls`
/// [`CertifiedKey`], ready for [`SwappableCert`].
///
/// # Errors
///
/// A human-readable message if either file is unreadable or the key does not match
/// `rustls`'s signing requirements.
pub fn load_certified_key(cert_path: &Path, key_path: &Path) -> Result<CertifiedKey, String> {
    let chain = tls::load_certs(cert_path).map_err(|e| format!("{}: {e}", cert_path.display()))?;
    let key =
        tls::load_private_key(key_path).map_err(|e| format!("{}: {e}", key_path.display()))?;
    CertifiedKey::from_der(chain, key, &tls::crypto_provider())
        .map_err(|e| format!("{}: {e}", key_path.display()))
}
