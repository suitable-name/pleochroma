//! The server verifier of an enrolling client: trust the CA a token commits to.

use rustls::{
    CertificateError, DigitallySignedStruct, Error as RustlsError, RootCertStore, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Verifies the enrollment listener's presented certificate chain against a CA whose
/// SHA-256 fingerprint matches `expected_ca_fingerprint` -- never against a CA
/// file on disk, since a claiming client has none yet.
///
/// This is certificate PINNING, a legitimate pattern `rustls` exposes
/// `ClientConfig::dangerous()` specifically to support -- distinct from disabling
/// verification. All cryptographic work (chain construction, signature verification) is
/// still delegated to `rustls`/`rustls-webpki`/`aws-lc-rs`; this type only selects which
/// presented certificate counts as "the CA", using the token's fingerprint.
#[derive(Debug)]
pub(super) struct PinnedCaVerifier {
    expected_ca_fingerprint: crate::tls::Fingerprint,
    provider: Arc<rustls::crypto::CryptoProvider>,
    /// Set when [`Self::verify_server_cert`] fails because no presented certificate
    /// matched the pinned fingerprint -- the attacker-in-the-middle-shaped failure,
    /// which [`super::claim`] reports distinctly from an ordinary handshake or connection
    /// failure. A flag, not a richer `rustls::Error` variant, because
    /// `verify_server_cert` must return a real `rustls::Error` with no generic
    /// `Other(Box<dyn Error>)` constructor; `Arc<AtomicBool>` because
    /// `ServerCertVerifier` requires `Send + Sync`.
    ca_mismatch: Arc<AtomicBool>,
}

impl PinnedCaVerifier {
    pub(super) fn new(
        expected_ca_fingerprint: crate::tls::Fingerprint,
        ca_mismatch: Arc<AtomicBool>,
    ) -> Self {
        Self {
            expected_ca_fingerprint,
            provider: crate::tls::crypto_provider(),
            ca_mismatch,
        }
    }
}

impl ServerCertVerifier for PinnedCaVerifier {
    /// Finds, among the certificates the server presented (`intermediates`), the one
    /// whose SHA-256 fingerprint matches the token's. If none matches, verification
    /// fails outright -- no fallback to "trust it anyway" -- and `ca_mismatch` is
    /// set so [`super::claim`] can report this distinctly. Once found, a one-off
    /// `RootCertStore` containing just that certificate is built and the rest of
    /// chain/signature verification is delegated to `rustls`'s own `WebPkiServerVerifier`
    /// against it -- see this type's doc comment for why that keeps this "pinning", not
    /// "skipping verification".
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let Some(pinned_ca) = intermediates
            .iter()
            .find(|c| crate::tls::fingerprint(c) == self.expected_ca_fingerprint)
        else {
            self.ca_mismatch.store(true, Ordering::SeqCst);
            return Err(RustlsError::General(
                "the server did not present a certificate chain containing the CA this \
                 enrollment token commits to -- refusing to trust it (this is either the \
                 wrong worker, or an attacker in the middle)"
                    .to_string(),
            ));
        };

        let mut roots = RootCertStore::empty();
        roots.add(pinned_ca.clone()).map_err(|e| {
            RustlsError::General(format!(
                "the pinned CA certificate is not usable as a trust anchor: {e}"
            ))
        })?;
        let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            Arc::clone(&self.provider),
        )
        .build()
        .map_err(|e| {
            RustlsError::General(format!("failed to build a verifier for the pinned CA: {e}"))
        })?;

        // The coordinator's fixed name first: a certificate that carries it keeps pairing
        // across an address change. A certificate without it is checked against the dialed
        // name.
        let fixed = ServerName::try_from(crate::tls::COORDINATOR_TLS_NAME)
            .map_err(|e| RustlsError::General(format!("invalid coordinator TLS name: {e}")))?
            .to_owned();
        match verifier.verify_server_cert(end_entity, intermediates, &fixed, ocsp_response, now) {
            Err(RustlsError::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => verifier.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ),
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Err(RustlsError::General(
            "TLS 1.2 is not supported by the enrollment listener".to_string(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::{
        COORDINATOR_TLS_NAME, fingerprint,
        test_pki::{TestCa, Validity},
    };
    use rcgen::ExtendedKeyUsagePurpose::ServerAuth;

    fn verify(
        verifier: &PinnedCaVerifier,
        chain: &[&CertificateDer<'static>],
        dialed: &str,
    ) -> Result<ServerCertVerified, RustlsError> {
        let (leaf, rest) = chain.split_first().expect("a chain has a leaf");
        let rest: Vec<CertificateDer<'static>> = rest.iter().map(|c| (*c).clone()).collect();
        verifier.verify_server_cert(
            leaf,
            &rest,
            &ServerName::try_from(dialed.to_string()).expect("a valid server name"),
            &[],
            UnixTime::now(),
        )
    }

    fn verifier_for(ca: &TestCa) -> (PinnedCaVerifier, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(false));
        (
            PinnedCaVerifier::new(fingerprint(&ca.der), Arc::clone(&flag)),
            flag,
        )
    }

    /// the in-crate tests of `PinnedCaVerifier` (right CA, wrong CA with the mismatch
    /// flag, a certificate without the fixed name, an expired leaf) start here.
    #[test]
    fn the_pinned_ca_and_the_fixed_name_verify_whatever_address_was_dialed() {
        let ca = TestCa::new("pinned ca");
        let leaf = ca.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Valid);
        let (verifier, flag) = verifier_for(&ca);
        assert!(verify(&verifier, &[&leaf.der, &ca.der], "192.168.1.9").is_ok());
        assert!(!flag.load(Ordering::SeqCst));
    }

    /// a certificate without the fixed name is checked against the dialed
    /// name.
    #[test]
    fn a_certificate_without_the_fixed_name_falls_back_to_the_dialed_name() {
        let ca = TestCa::new("pinned ca");
        let leaf = ca.leaf(&["worker.lan"], ServerAuth, Validity::Valid);
        let (verifier, flag) = verifier_for(&ca);
        assert!(verify(&verifier, &[&leaf.der, &ca.der], "worker.lan").is_ok());
        let err = verify(&verifier, &[&leaf.der, &ca.der], "other.lan").unwrap_err();
        assert!(
            matches!(
                err,
                RustlsError::InvalidCertificate(
                    CertificateError::NotValidForName
                        | CertificateError::NotValidForNameContext { .. }
                )
            ),
            "{err:?}"
        );
        assert!(
            !flag.load(Ordering::SeqCst),
            "a name problem is not a CA mismatch"
        );
    }

    /// a chain from another CA sets the mismatch flag and is refused.
    #[test]
    fn a_chain_without_the_pinned_ca_sets_the_mismatch_flag_and_is_refused() {
        let pinned = TestCa::new("pinned ca");
        let other = TestCa::new("someone else");
        let leaf = other.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Valid);
        let (verifier, flag) = verifier_for(&pinned);
        let err = verify(&verifier, &[&leaf.der, &other.der], "192.168.1.9").unwrap_err();
        assert!(matches!(err, RustlsError::General(_)), "{err:?}");
        assert!(flag.load(Ordering::SeqCst));

        // The pinned CA in the chain but a leaf another CA signed: not trusted either.
        let flag_two = Arc::new(AtomicBool::new(false));
        let verifier = PinnedCaVerifier::new(fingerprint(&pinned.der), Arc::clone(&flag_two));
        let err = verify(&verifier, &[&leaf.der, &pinned.der], "192.168.1.9").unwrap_err();
        assert!(
            matches!(
                err,
                RustlsError::InvalidCertificate(CertificateError::UnknownIssuer)
            ),
            "{err:?}"
        );
    }

    /// an expired leaf is refused, and that is not a CA mismatch.
    #[test]
    fn an_expired_leaf_is_refused_without_the_mismatch_flag() {
        let ca = TestCa::new("pinned ca");
        let leaf = ca.leaf(&[COORDINATOR_TLS_NAME], ServerAuth, Validity::Expired);
        let (verifier, flag) = verifier_for(&ca);
        let err = verify(&verifier, &[&leaf.der, &ca.der], "192.168.1.9").unwrap_err();
        assert!(
            matches!(
                err,
                RustlsError::InvalidCertificate(
                    CertificateError::Expired | CertificateError::ExpiredContext { .. }
                )
            ),
            "{err:?}"
        );
        assert!(!flag.load(Ordering::SeqCst));
    }
}
