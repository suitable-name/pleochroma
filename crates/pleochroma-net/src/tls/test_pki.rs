//! Certificates for the tests of the verifiers and the TLS configs: a private CA and leaves
//! it signs, built with `rcgen` in memory.

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use time::{Duration, OffsetDateTime};

/// Whether a test leaf is inside its validity window.
#[derive(Clone, Copy)]
pub enum Validity {
    /// Valid from yesterday to next month.
    Valid,
    /// Expired yesterday.
    Expired,
}

/// A private CA that signs test leaves.
pub struct TestCa {
    issuer: Issuer<'static, KeyPair>,
    /// The CA certificate.
    pub(crate) der: CertificateDer<'static>,
    /// The CA certificate as PEM.
    pub(crate) pem: String,
}

/// A certificate with its private key.
pub struct TestLeaf {
    pub(crate) der: CertificateDer<'static>,
    pub(crate) pem: String,
    pub(crate) key: PrivateKeyDer<'static>,
    pub(crate) key_pem: String,
}

impl TestCa {
    /// A new self-signed CA named `common_name`.
    pub(crate) fn new(common_name: &str) -> Self {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        params
            .distinguished_name
            .push(DnType::CommonName, common_name);
        params.not_before = OffsetDateTime::now_utc() - Duration::days(2);
        params.not_after = OffsetDateTime::now_utc() + Duration::days(30);
        let cert = params.self_signed(&key).unwrap();
        let pem = cert.pem();
        let der = cert.der().clone();
        let issuer = Issuer::from_ca_cert_pem(&pem, key).unwrap();
        Self { issuer, der, pem }
    }

    /// A leaf with the DNS or IP names `names`, usable for `usage`, signed by this CA.
    pub(crate) fn leaf(
        &self,
        names: &[&str],
        usage: ExtendedKeyUsagePurpose,
        validity: Validity,
    ) -> TestLeaf {
        let sans: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
        let mut params = CertificateParams::new(sans).unwrap();
        params
            .distinguished_name
            .push(DnType::CommonName, "test leaf");
        let now = OffsetDateTime::now_utc();
        match validity {
            Validity::Valid => {
                params.not_before = now - Duration::days(1);
                params.not_after = now + Duration::days(30);
            }
            Validity::Expired => {
                params.not_before = now - Duration::days(10);
                params.not_after = now - Duration::days(1);
            }
        }
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![usage];
        let key = KeyPair::generate().unwrap();
        let cert = params.signed_by(&key, &self.issuer).unwrap();
        TestLeaf {
            der: cert.der().clone(),
            pem: cert.pem(),
            key: PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der())),
            key_pem: key.serialize_pem(),
        }
    }
}
