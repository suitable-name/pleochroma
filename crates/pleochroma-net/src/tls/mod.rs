//! Mutual-TLS configuration for `pleochroma-net`'s transport.
//!
//! Loading certs/keys from PEM, building `rustls` configs against a private CA, and the
//! client-certificate fingerprint allowlist that stands in for revocation. Pinned to
//! TLS 1.3 -- `rustls`'s `tls12` feature is left disabled entirely, not merely
//! unconfigured at runtime. The crypto provider is aws-lc-rs ([`crypto_provider`]), chosen for
//! the post-quantum hybrid key exchange X25519MLKEM768.
//!
//! **Socket-free**: every function here takes bytes/paths in and returns a
//! `rustls::ServerConfig`/`rustls::ClientConfig`/fingerprint out, none of it touching a
//! `TcpStream`. Wrapping an actual socket in `rustls::StreamOwned` happens at the call
//! site. The files it touches are the PEM bundle, the allowlist and (through
//! [`write_private_key_pem`]) a private key it writes; on Windows that writer starts
//! `whoami` and `icacls`. Certificate *generation* (the CA and leaf certs) is
//! deliberately NOT here -- that's `apps/pleochroma-worker`'s `pki` module; this module is
//! what loads an already-issued bundle, shared by worker and viewer alike.
//!
//! # Trust model
//!
//! [`server_config`] and [`client_config`] both verify the peer's certificate chain
//! against a private CA using `rustls`'s own built-in `webpki`-based verifiers. The two
//! hand-written `ServerCertVerifier`s in this crate (`tls::fixed_name`'s verifier behind
//! `client_config_fixed_name`, and the pinned-CA verifier of [`crate::enroll`]) delegate the
//! chain and signature checks to that same `webpki` verifier and change only which
//! server name is checked or which CA is trusted. There is no verifier that skips
//! verification: for local testing use `pleochroma-worker serve --insecure-no-tls`, which is
//! loopback-only and warns on every accepted connection.
//!
//! [`server_config`] also REQUIRES a client certificate -- no anonymous-client path --
//! since that mutual check is what replaces a password in this design.
//!
//! CA-chain validity is necessary but not sufficient: anyone with a CA-signed
//! certificate can complete the handshake. The actual authorization decision is the
//! [`Allowlist`] of client-certificate SHA-256 fingerprints, checked by the caller after
//! the handshake against `rustls::ServerConnection::peer_certificates()`. Revoking a
//! client means deleting its line from the allowlist file; there is no CRL or OCSP.

use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

mod allowlist;
#[cfg(test)]
mod config_tests;
#[cfg(feature = "pairing")]
mod fixed_name;
mod key_file;
mod system_tools;
#[cfg(any(test, feature = "test-support"))]
pub mod test_pki;

pub use allowlist::{
    Allowlist, AllowlistEntry, MAX_LABEL_BYTES, append_to_allowlist, append_to_allowlist_until,
    sanitize_allowlist_label,
};
pub use key_file::write_private_key_pem;

/// The one `rustls` crypto provider of this workspace: aws-lc-rs, with the post-quantum
/// hybrid key exchange X25519MLKEM768 first (`prefer-post-quantum`).
///
/// Every config builder passes it explicitly. The workspace's `ureq` pulls in `rustls`'s
/// `ring` feature too, and with both providers compiled in `rustls` cannot pick a process
/// default by itself.
#[must_use]
pub fn crypto_provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// The fixed DNS name every coordinator certificate carries, whatever addresses it has.
///
/// A client built with `client_config_fixed_name` (the `pairing` feature) verifies the server against this name
/// instead of the dialed address, so a coordinator whose address changes keeps working. The
/// `.invalid` top-level domain is reserved (RFC 2606) and never resolves; the name is only
/// ever compared against the certificate, never looked up. Trust still rests on the CA pin.
pub const COORDINATOR_TLS_NAME: &str = "coordinator.pleochroma.invalid";

/// A SHA-256 client-certificate fingerprint, as stored in an [`Allowlist`].
pub type Fingerprint = [u8; 32];

/// The host part of a `host:port` address, as `rustls::pki_types::ServerName` accepts it.
///
/// Everything before the last `:`, with the square brackets of an IPv6 literal
/// (`[::1]:7879`) removed; `None` if `addr` has no `:`. Every dialer (enrollment, join,
/// desktop viewer) uses this one rule. Full validation still happens in
/// `ServerName::try_from`.
#[must_use]
pub fn host_for_server_name(addr: &str) -> Option<&str> {
    let (host, _port) = addr.rsplit_once(':')?;
    Some(
        host.strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host),
    )
}

/// Everything that can go wrong loading certs/keys from disk or building a `rustls`
/// config from them.
///
/// Carries the offending path (and, for a `rustls` failure, the inner error's own
/// `Display` text) rather than collapsing to a generic "handshake failed", so an expired
/// certificate, a clock-skew rejection, and a CA mismatch stay distinguishable.
#[derive(Debug)]
#[non_exhaustive]
pub enum TlsError {
    /// `path` couldn't be opened or read.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// `path` was read but contained no PEM-encoded certificate.
    NoCertificates { path: PathBuf },
    /// `path` was read but contained no recognizable private key block.
    NoPrivateKey { path: PathBuf },
    /// `rustls` itself refused a certificate, key, or handshake (expired, clock skew,
    /// wrong CA, no matching SAN, or a malformed config) -- its own `Display` names which.
    Rustls(rustls::Error),
    /// A malformed line in an [`Allowlist`] file: not blank, not a `#` comment, and not
    /// 64 hex characters.
    MalformedAllowlistLine {
        path: PathBuf,
        line_number: usize,
        line: String,
    },
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::NoCertificates { path } => {
                write!(f, "{}: no PEM-encoded certificate found", path.display())
            }
            Self::NoPrivateKey { path } => {
                write!(f, "{}: no PEM-encoded private key found", path.display())
            }
            // e.g. "invalid peer certificate: Expired" / "NotValidYet" / "UnknownIssuer".
            Self::Rustls(e) => write!(f, "TLS error: {e}"),
            Self::MalformedAllowlistLine {
                path,
                line_number,
                line,
            } => {
                write!(
                    f,
                    "{}:{line_number}: not a 64-character hex fingerprint: {line:?}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for TlsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Rustls(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rustls::Error> for TlsError {
    fn from(e: rustls::Error) -> Self {
        Self::Rustls(e)
    }
}

fn io_err(path: &Path, source: std::io::Error) -> TlsError {
    TlsError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Loads every PEM-encoded certificate in `path`, in file order (a leaf certificate
/// followed by any intermediates, for a full chain).
///
/// # Errors
///
/// [`TlsError::Io`] if `path` can't be opened or read, [`TlsError::NoCertificates`] if
/// it contains no PEM `CERTIFICATE` block at all.
pub fn load_certs(path: &Path) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let file = std::fs::File::open(path).map_err(|e| io_err(path, e))?;
    let mut reader = BufReader::new(file);
    let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut reader)
        .collect::<Result<_, _>>()
        .map_err(|e| io_err(path, e))?;
    if certs.is_empty() {
        return Err(TlsError::NoCertificates {
            path: path.to_path_buf(),
        });
    }
    Ok(certs)
}

/// Loads the first PEM-encoded private key found in `path` (PKCS#8, PKCS#1, or SEC1).
///
/// # Errors
///
/// [`TlsError::Io`] if `path` can't be opened or read, [`TlsError::NoPrivateKey`] if it
/// contains no recognizable private key block.
pub fn load_private_key(path: &Path) -> Result<PrivateKeyDer<'static>, TlsError> {
    let file = std::fs::File::open(path).map_err(|e| io_err(path, e))?;
    let mut reader = BufReader::new(file);
    rustls_pemfile::private_key(&mut reader)
        .map_err(|e| io_err(path, e))?
        .ok_or_else(|| TlsError::NoPrivateKey {
            path: path.to_path_buf(),
        })
}

/// Loads a CA bundle from `path` into a `rustls::RootCertStore`.
///
/// Typically one self-signed certificate -- the trust anchor both [`server_config`]
/// (for verifying client certs) and [`client_config`] (for verifying the server cert)
/// are built with.
///
/// # Errors
///
/// Whatever [`load_certs`] returns, plus [`TlsError::Rustls`] if a loaded certificate
/// isn't a well-formed DER certificate `rustls` can add as a trust anchor.
pub fn load_ca(path: &Path) -> Result<rustls::RootCertStore, TlsError> {
    let certs = load_certs(path)?;
    let mut store = rustls::RootCertStore::empty();
    for cert in certs {
        store.add(cert)?;
    }
    Ok(store)
}

/// Builds a server-side mutual-TLS config, TLS 1.3 only.
///
/// Presents `cert_chain`/`key` to connecting peers, and REQUIRES each peer to present a
/// certificate signed by `ca` -- there is no anonymous-client path.
///
/// This is CA-chain validation only ("was this client certificate signed by a CA I
/// trust"), not "which specific signed client should be trusted" -- pair it with an
/// [`Allowlist`] check against the peer's certificate fingerprint after the handshake.
///
/// # Errors
///
/// [`TlsError::Rustls`] if `ca` is empty (nothing would ever verify) or `cert_chain`/
/// `key` don't form a valid, matching certificate and private key.
pub fn server_config(
    ca: rustls::RootCertStore,
    cert_chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ServerConfig>, TlsError> {
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(ca),
        crypto_provider(),
    )
    .build()
    .map_err(|e| TlsError::Rustls(rustls::Error::General(e.to_string())))?;

    let config = rustls::ServerConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(cert_chain, key)?;

    Ok(Arc::new(config))
}

/// Builds a client-side mutual-TLS config, TLS 1.3 only.
///
/// Presents `cert_chain`/`key` as its own client certificate, and verifies the server's
/// certificate against `ca` using `rustls`'s standard `webpki` server verifier (installed
/// by `with_root_certificates`, not a custom `ServerCertVerifier`).
///
/// # Errors
///
/// [`TlsError::Rustls`] if `cert_chain`/`key` don't form a valid, matching certificate
/// and private key.
pub fn client_config(
    ca: rustls::RootCertStore,
    cert_chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ClientConfig>, TlsError> {
    let config = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(ca)
        .with_client_auth_cert(cert_chain, key)?;

    Ok(Arc::new(config))
}

/// [`client_config`] for a pairing client: the server is verified against
/// [`COORDINATOR_TLS_NAME`] whatever address was dialed.
///
/// Everything else matches [`client_config`] (TLS 1.3 only, the same CA, the same client
/// certificate), and the chain is still checked by `rustls`'s own `webpki` verifier. A server
/// certificate that lacks the fixed name (a coordinator older than 0.12.0) is checked against
/// the dialed name instead, as [`client_config`] does. Older clients and builds without the
/// `pairing` feature keep using [`client_config`].
///
/// # Errors
///
/// [`TlsError::Rustls`] if `ca` is empty or `cert_chain`/`key` don't form a valid, matching
/// certificate and private key.
#[cfg(feature = "pairing")]
pub fn client_config_fixed_name(
    ca: rustls::RootCertStore,
    cert_chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ClientConfig>, TlsError> {
    let verifier = Arc::new(fixed_name::FixedNameVerifier::new(ca)?);
    let config = rustls::ClientConfig::builder_with_provider(crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(cert_chain, key)?;

    Ok(Arc::new(config))
}

/// The SHA-256 fingerprint of a DER-encoded certificate -- the identity an
/// [`Allowlist`] entry names.
///
/// Computed over the whole DER certificate (not just the public key), so reissuing a
/// certificate for the same key produces a different fingerprint and needs a fresh
/// allowlist entry.
#[must_use]
pub fn fingerprint(cert: &CertificateDer<'_>) -> Fingerprint {
    let mut hasher = Sha256::new();
    hasher.update(cert.as_ref());
    hasher.finalize().into()
}

/// Formats a fingerprint as 64 lowercase hex characters -- the [`Allowlist`] file's
/// on-disk format.
#[must_use]
pub fn fingerprint_to_hex(fp: &Fingerprint) -> String {
    crate::hex::encode(fp)
}

/// Parses a 64-character hex string (whitespace-trimmed, either case) back into a
/// [`Fingerprint`]. Returns `None` for anything else -- wrong length, a sign or any other
/// non-hex character.
#[must_use]
pub fn fingerprint_from_hex(s: &str) -> Option<Fingerprint> {
    crate::hex::decode_array(s.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fingerprint whose byte `i` is `i + shift`, so two shifts give distinct values.
    fn patterned_fingerprint(shift: u8) -> Fingerprint {
        std::array::from_fn(|i| {
            u8::try_from(i)
                .expect("a fingerprint has 32 bytes")
                .wrapping_add(shift)
        })
    }

    #[test]
    fn fingerprint_hex_round_trips() {
        let fp: Fingerprint = patterned_fingerprint(0);
        let hex = fingerprint_to_hex(&fp);
        assert_eq!(hex.len(), 64);
        assert_eq!(fingerprint_from_hex(&hex), Some(fp));
    }

    #[test]
    fn host_for_server_name_strips_ipv6_brackets() {
        assert_eq!(host_for_server_name("127.0.0.1:7879"), Some("127.0.0.1"));
        assert_eq!(host_for_server_name("worker.lan:7879"), Some("worker.lan"));
        assert_eq!(host_for_server_name("[::1]:7879"), Some("::1"));
        assert_eq!(host_for_server_name("worker.lan"), None);
    }

    #[test]
    fn fingerprint_from_hex_rejects_wrong_length_and_non_hex() {
        assert_eq!(fingerprint_from_hex("abcd"), None);
        assert_eq!(fingerprint_from_hex(&"zz".repeat(32)), None);
    }

    /// `u8::from_str_radix` accepts a leading `+`; a fingerprint must not.
    #[test]
    fn fingerprint_from_hex_rejects_a_sign_and_non_ascii_text() {
        assert_eq!(fingerprint_from_hex(&"+a".repeat(32)), None);
        assert_eq!(fingerprint_from_hex(&"-a".repeat(32)), None);
        assert_eq!(fingerprint_from_hex(&"\u{e9}".repeat(32)), None);
        assert_eq!(fingerprint_from_hex(&"A0".repeat(32)), Some([0xA0; 32]));
        assert_eq!(
            fingerprint_from_hex(&format!("  {}\n", "0b".repeat(32))),
            Some([0x0B; 32])
        );
    }
}
