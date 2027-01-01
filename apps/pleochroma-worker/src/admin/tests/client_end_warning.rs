//! The status of a running coordinator warns about a paired device whose certificate ends soon,
//! from the end recorded on its allowlist line.

use super::Fixture;
use crate::{control::status, pki};
use pleochroma_net::tls::append_to_allowlist_until;

/// A device whose line records an end ten days away is named in the status warnings; a device
/// whose line has no end (an old line) and one far from its end are not. Fails when the status
/// build does not look at the recorded ends.
#[test]
fn the_status_warns_about_a_paired_certificate_that_ends_soon() {
    let fx = Fixture::start(false, false);
    let list = fx.pki.join(pki::VIEWER_ALLOWLIST_FILE);
    let now = time::OffsetDateTime::now_utc();
    let end_in = |days: i64| Some((now + time::Duration::days(days)).unix_timestamp());
    append_to_allowlist_until(&list, &[1; 32], "Ending laptop", end_in(10)).unwrap();
    append_to_allowlist_until(&list, &[2; 32], "Far tablet", end_in(2_000)).unwrap();
    append_to_allowlist_until(&list, &[3; 32], "Old phone", None).unwrap();

    let status = status::status(fx.handle.core());

    let about_devices: Vec<&String> = status
        .warnings
        .iter()
        .filter(|warning| warning.contains("certificate of"))
        .collect();
    assert_eq!(about_devices.len(), 1, "{:?}", status.warnings);
    assert!(
        about_devices[0].contains("Ending laptop"),
        "{about_devices:?}"
    );
    assert!(!about_devices[0].contains("Far tablet") && !about_devices[0].contains("Old phone"));
}
