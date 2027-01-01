//! A certificate bundle for the tests of the enrollment and the pairing.

use super::StagedBundle;
use std::path::Path;

// Self-signed P-256 fixture for local parsing only. The deliberately public private
// scalar is one, with validity dates and names fixed for deterministic tests.
pub const TEST_CERT: &str = r"-----BEGIN CERTIFICATE-----
MIIBOjCB4qADAgECAgEBMAoGCCqGSM49BAMCMB0xGzAZBgNVBAMMEkxvY2FsIHRl
c3QgZml4dHVyZTAeFw0yNDAxMDEwMDAwMDBaFw00OTAxMDEwMDAwMDBaMB0xGzAZ
BgNVBAMMEkxvY2FsIHRlc3QgZml4dHVyZTBZMBMGByqGSM49AgEGCCqGSM49AwEH
A0IABGsX0fLhLEJH+Lzm5WOkQPJ3A32BLeszoPShOUXYmMKWT+NC4v4af5uO5+tK
fA+eFivOM1drMV7Oy7ZAaDe/UfWjEzARMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZI
zj0EAwIDRwAwRAIgaxfR8uEsQkf4vOblY6RA8ncDfYEt6zOg9KE5RdiYwpYCIE1s
IDKvpua7U17IXDNnGtWWSpHB+VSrEEKwnwTpMsjI
-----END CERTIFICATE-----
";
pub const TEST_KEY: &str = r"-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgAAAAAAAAAAAAAAAA
AAAAAAAAAAAAAAAAAAAAAAAAAAGhRANCAARrF9Hy4SxCR/i85uVjpEDydwN9gS3r
M6D0oTlF2JjClk/jQuL+Gn+bjufrSnwPnhYrzjNXazFezsu2QGg3v1H1
-----END PRIVATE KEY-----
";

/// The bundle a successful claim would hand out.
pub fn claimed_fixture() -> pleochroma_net::enroll::ClaimedBundle {
    pleochroma_net::enroll::ClaimedBundle {
        ca_pem: TEST_CERT.into(),
        client_cert_pem: TEST_CERT.into(),
        client_key_pem: String::from(TEST_KEY).into(),
    }
}

/// [`claimed_fixture`] written into a staged folder under `settings_dir`.
#[must_use]
pub fn staged_fixture(settings_dir: &Path) -> StagedBundle {
    super::write_bundle(&claimed_fixture(), settings_dir).unwrap()
}
