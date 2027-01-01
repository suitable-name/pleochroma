//! The files of the private CA and of the server certificate: which parameters the CA gets and how
//! a certificate and its key reach the disk together.
//!
//! A server certificate and its key are one pair. [`write_server_pair`] stages both next to their
//! targets first (everything that can fail happens there, with the targets untouched) and only
//! then renames the two back to back.

use super::{CA_LIFETIME_DAYS, PkiError, not_after, not_before_with_skew_slack};
use crate::blocks::atomic_write::{sync_dir, write_atomic, write_private_key_atomic};
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair, KeyUsagePurpose};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The certificate parameters of the private CA.
pub(super) fn ca_params() -> Result<CertificateParams, PkiError> {
    let mut params =
        CertificateParams::new(Vec::<String>::new()).map_err(|source| PkiError::Rcgen {
            context: "unexpected error building an empty SAN list",
            source,
        })?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params
        .distinguished_name
        .push(DnType::CommonName, "pleochroma-worker private CA");
    params.not_before = not_before_with_skew_slack();
    params.not_after = not_after(CA_LIFETIME_DAYS);
    Ok(params)
}

/// When a leaf certificate issued now ends: [`super::LEAF_LIFETIME_DAYS`] from now, but never
/// after the CA in `dir` ends (a certificate must not outlive its authority). A CA certificate
/// whose end cannot be read leaves the full lifetime.
pub(super) fn leaf_not_after(dir: &Path) -> time::OffsetDateTime {
    let full = not_after(super::LEAF_LIFETIME_DAYS);
    ca_not_after(dir).map_or(full, |end| end.min(full))
}

/// When the CA certificate in `dir` ends; `None` when it cannot be read.
pub fn ca_not_after(dir: &Path) -> Option<time::OffsetDateTime> {
    let ca_path = dir.join(super::CA_CERT_FILE);
    pleochroma_net::tls::load_certs(&ca_path)
        .ok()
        .and_then(|chain| chain.first().map(|der| der.as_ref().to_vec()))
        .and_then(|der| super::role::certificate_not_after(&der).ok())
}

/// Reads the CA key left in `path` by an unfinished [`super::init`].
pub(super) fn load_ca_key(path: &Path) -> Result<KeyPair, PkiError> {
    let pem = Zeroizing::new(
        std::fs::read_to_string(path).map_err(|source| PkiError::Io {
            verb: "read",
            path: path.to_path_buf(),
            source,
        })?,
    );
    KeyPair::from_pem(&pem).map_err(|source| PkiError::RcgenAtPath {
        path: path.to_path_buf(),
        source,
    })
}

/// `<name>.new` next to `path`: where one file of a pair waits until both are ready.
fn staging_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
    PathBuf::from(name)
}

/// Moves the staged certificate and key over their targets, the certificate first. When the key
/// cannot be moved, the old certificate is put back (or the new one removed when there was none),
/// so the files stay a pair.
fn swap_in_pair(
    staged_cert: &Path,
    cert_path: &Path,
    staged_key: &Path,
    key_path: &Path,
) -> Result<(), PkiError> {
    let old_cert = std::fs::read(cert_path).ok();
    std::fs::rename(staged_cert, cert_path).map_err(|source| PkiError::Io {
        verb: "write",
        path: cert_path.to_path_buf(),
        source,
    })?;
    if let Err(source) = std::fs::rename(staged_key, key_path) {
        let restored = old_cert.as_ref().map_or_else(
            || std::fs::remove_file(cert_path),
            |bytes| write_atomic(cert_path, bytes),
        );
        if let Err(error) = restored {
            tracing::error!(
                "pleochroma-worker: could not put the old server certificate {} back after the key {} failed to move: {error}",
                cert_path.display(),
                key_path.display()
            );
        }
        return Err(PkiError::Io {
            verb: "write",
            path: key_path.to_path_buf(),
            source,
        });
    }
    for path in [cert_path, key_path] {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = sync_dir(parent);
        }
    }
    Ok(())
}

/// Writes a server certificate and its key as a pair: both are staged first, then
/// [`swap_in_pair`] moves them in. An error leaves the old pair as it was.
pub(super) fn write_server_pair(
    cert_path: &Path,
    key_path: &Path,
    cert_pem: &str,
    key_pem: &str,
) -> Result<(), PkiError> {
    for path in [cert_path, key_path] {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| PkiError::Io {
                verb: "create",
                path: parent.to_path_buf(),
                source,
            })?;
        }
    }
    let staged_cert = staging_path(cert_path);
    let staged_key = staging_path(key_path);
    let result = write_atomic(&staged_cert, cert_pem.as_bytes())
        .map_err(|source| PkiError::Io {
            verb: "write",
            path: staged_cert.clone(),
            source,
        })
        .and_then(|()| write_private_key_atomic(&staged_key, key_pem).map_err(PkiError::from))
        .and_then(|()| swap_in_pair(&staged_cert, cert_path, &staged_key, key_path));
    if result.is_err() {
        let _ = std::fs::remove_file(&staged_cert);
        let _ = std::fs::remove_file(&staged_key);
    }
    result
}
