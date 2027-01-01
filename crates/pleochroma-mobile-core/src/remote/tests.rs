//! Tests of pairing, stored credentials, the connection report and the server settings.

use super::*;
use crate::{
    platform::bare::BarePlatform, platform_mock::MockPlatform, settings::RemoteTransfer,
};

/// A stream that answers with fixed bytes and keeps what the client wrote.
struct Scripted {
    input: io::Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The phone's connect refuses a coordinator that answers with the previous protocol: its own
/// message names both versions, and the `HELLO` it wrote first carried this build's protocol.
#[test]
fn a_coordinator_of_the_previous_protocol_is_refused_by_the_phone_connect() {
    use pleochroma_net::{
        framing::{MAX_CONTROL_FRAME_LEN, read_frame_bounded},
        messages::{PROTOCOL_VERSION, hello_from_bytes, write_message},
    };
    let mut reply = Vec::new();
    write_message(&mut reply, &(PROTOCOL_VERSION - 1)).expect("frames the version probe");
    let mut stream = Scripted {
        input: io::Cursor::new(reply),
        output: Vec::new(),
    };
    let message = negotiate(&mut stream).expect_err("the previous protocol is refused");
    let (local, remote) = (PROTOCOL_VERSION, PROTOCOL_VERSION - 1);
    assert!(
        message.contains(&format!("v{local}")) && message.contains(&format!("v{remote}")),
        "{message}"
    );
    let raw = read_frame_bounded(&mut io::Cursor::new(stream.output), MAX_CONTROL_FRAME_LEN)
        .expect("the HELLO was written first");
    assert_eq!(
        hello_from_bytes(&raw).expect("a HELLO").protocol_version,
        PROTOCOL_VERSION
    );
}

#[test]
fn missing_render_capacity_is_never_render_ready() {
    let report = ConnectionReport {
        certificate_identity: String::new(),
        render: None,
        library: true,
        zoning: false,
    };
    assert!(report.summary().contains("only holds designs"));
    assert!(report.summary().contains("cannot render"));
}
#[test]
fn empty_credentials_do_not_disable_tls_verification() {
    let credentials = Credentials {
        ca: String::new(),
        certificate: String::new(),
        key: String::new(),
        fixed_name: false,
    };
    assert!(configuration(&credentials).is_err());
    let fixed = Credentials {
        ca: String::new(),
        certificate: String::new(),
        key: String::new(),
        fixed_name: true,
    };
    assert!(configuration(&fixed).is_err());
}

#[test]
fn a_bundle_stored_before_0_12_0_loads_without_the_fixed_name() {
    let old = r#"{"ca":"a","certificate":"b","key":"c"}"#;
    let credentials: Credentials = serde_json::from_str(old).expect("old bundle loads");
    assert!(!credentials.fixed_name);
}

#[test]
fn only_a_connection_that_reached_nothing_is_unreachable() {
    assert!(is_unreachable(&format!("{UNREACHABLE}: refused")));
    // A render that gave up after reconnecting wraps the same sentence.
    assert!(is_unreachable(&format!(
        "{UNREACHABLE}: timed out (the connection was lost)"
    )));
    assert!(!is_unreachable("Enroll this phone first."));
    assert!(!is_unreachable("The endpoint refused the request."));
}

#[test]
fn the_summary_names_the_endpoint_in_plain_words() {
    let coordinator = Backend::Coordinator {
        workers: 2,
        threads: 16,
        gpus: 1,
    };
    assert_eq!(backend_words(&coordinator), "coordinator");
    assert_eq!(
        backend_words(&Backend::Cpu { threads: 8 }),
        "CPU render computer"
    );
}

#[test]
fn a_bundle_without_a_ca_has_no_discovery_tags() {
    assert!(ca_tags_of_pem("").is_err());
    assert!(ca_tags_of_pem("not a certificate").is_err());
}

const TOKEN: &str = "GW1-AbCdEf-0123456789";

fn link_text(role: PeerRole, name: &str, addrs: &[&str]) -> String {
    PairingLink::new(
        role,
        name,
        addrs.iter().map(|a| a.parse().expect("address")).collect(),
        7879,
        TOKEN,
    )
    .build()
    .expect("a valid link")
}

#[test]
fn a_viewer_link_becomes_an_offer_the_sheet_can_describe() {
    let text = link_text(
        PeerRole::Viewer,
        "Studio PC",
        &["192.168.178.20:7878", "10.0.0.5:7878"],
    );
    let offer = read_pairing_link(&text).expect("a viewer link");
    assert_eq!(offer.name(), "Studio PC");
    assert_eq!(offer.addresses(), ["192.168.178.20:7878", "10.0.0.5:7878"]);
    assert_eq!(offer.address_summary(), "192.168.178.20:7878 (+1 more)");
    let one = read_pairing_link(&link_text(PeerRole::Viewer, "", &["10.0.0.5:7878"]))
        .expect("a link without a name");
    assert_eq!(one.name(), "your computer");
    assert_eq!(one.address_summary(), "10.0.0.5:7878");
    // Enrollment listens on the link's host at the enrollment port.
    assert_eq!(one.enrollment_addresses()[0].to_string(), "10.0.0.5:7879");
}

#[test]
fn the_offer_never_shows_the_code() {
    let offer = read_pairing_link(&link_text(PeerRole::Viewer, "Studio", &["10.0.0.5:7878"]))
        .expect("a viewer link");
    assert!(!format!("{offer:?}").contains(TOKEN));
}

#[test]
fn a_worker_code_scanned_in_the_phone_says_where_it_belongs() {
    let text = link_text(PeerRole::Worker, "Render box", &["10.0.0.5:7878"]);
    let error = read_pairing_link(&text).expect_err("a worker code is not for a phone");
    assert_eq!(
        error,
        "This code is for a render computer. On the computer, choose Connect a phone."
    );
    for role in [PeerRole::Monitor, PeerRole::Admin] {
        let text = link_text(role, "Studio", &["10.0.0.5:7878"]);
        let error = read_pairing_link(&text).expect_err("a phone only pairs as a viewer");
        assert!(error.contains("cannot do"), "{error}");
        assert!(!error.contains(TOKEN));
    }
}

#[test]
fn damaged_links_get_plain_words_that_hold_none_of_the_link() {
    for text in [
        "",
        "hello",
        "https://example.com/pair?t=GW1-x",
        "pleochroma://pair?v=2&r=viewer",
        "pleochroma://pair?v=1&r=viewer&a=10.0.0.5:7878&e=7879",
    ] {
        let error = read_pairing_link(text).expect_err("not a usable link");
        assert!(error.ends_with('.'), "{error}");
        assert!(!error.contains("GW1-"), "{error}");
    }
    let newer = read_pairing_link("pleochroma://pair?v=2&r=viewer").expect_err("newer");
    assert!(newer.contains("Update the app"), "{newer}");
}

#[test]
fn every_claim_error_has_a_plain_sentence() {
    let used = claim_error_words(&ClaimAnyError::CodeExpiredOrUsed);
    assert_eq!(
        used,
        "This code expired or was already used. If you didn't use it, someone else may have \
         paired \u{2014} check Devices on the computer."
    );
    assert!(claim_error_words(&ClaimAnyError::Unreachable).contains("Same Wi-Fi?"));
    assert!(claim_error_words(&ClaimAnyError::AllTimedOut).contains("same Wi-Fi"));
    for error in [
        ClaimAnyError::NoAddresses,
        ClaimAnyError::InvalidCode,
        ClaimAnyError::AllTimedOut,
        ClaimAnyError::Refused,
        ClaimAnyError::Unreachable,
        ClaimAnyError::WrongCoordinator,
        ClaimAnyError::Failed("The exchange broke.".into()),
    ] {
        let words = claim_error_words(&error);
        assert!(words.ends_with('.') || words.ends_with('?'), "{words}");
    }
    assert_eq!(
        claim_error_words(&ClaimAnyError::Failed("The exchange broke.".into())),
        "Pairing failed: The exchange broke."
    );
}

#[test]
fn a_paired_computer_is_remembered_with_every_address() {
    let paired = PairedServer {
        name: "Studio PC".to_owned(),
        addresses: vec!["10.0.0.5:7878".to_owned(), "192.168.178.20:7878".to_owned()],
        enroll_port: 7879,
    };
    let mut settings = MobileSettings::default();
    settings.render.backend = RenderBackend::Remote;
    assert!(remember_paired(&mut settings, &paired));
    assert_eq!(settings.remote.name, "Studio PC");
    assert_eq!(settings.remote.address, "10.0.0.5:7878");
    assert_eq!(settings.remote.addresses.len(), 2);
    assert_eq!(settings.remote.enroll_port, 7879);
    assert!(settings.remote.enrolled);
    // Pairing does not switch the backend; the caller stops what was running.
    assert_eq!(settings.render.backend, RenderBackend::Remote);

    assert!(clear_server_settings(&mut settings));
    assert_eq!(settings.remote.endpoint_addresses(), [] as [String; 0]);
    assert_eq!(settings.remote.enroll_port, 0);
}

fn paired_platform() -> MockPlatform {
    let platform = MockPlatform::default();
    Enrollment {
        encoded: Zeroizing::new("bundle".to_owned()),
    }
    .install(&platform)
    .expect("the mock vault accepts the bundle");
    assert_eq!(platform.stored_credentials().as_deref(), Some("bundle"));
    platform
}

#[test]
fn forgetting_erases_the_stored_bundle() {
    let platform = paired_platform();
    forget(&platform).expect("the mock vault erases");
    assert_eq!(platform.stored_credentials(), None);
    assert_eq!(platform.load_remote_credentials(), Ok(None));
}

#[test]
fn a_forgotten_server_cannot_be_reached_until_the_phone_pairs_again() {
    let platform = paired_platform();
    forget(&platform).expect("the mock vault erases");
    let error = test_connection(&platform, "127.0.0.1:1", &AtomicBool::new(false))
        .expect_err("without credentials nothing connects");
    assert_eq!(error, "Enroll this phone first.");
}

#[test]
fn forgetting_with_nothing_stored_succeeds_and_can_be_repeated() {
    let platform = MockPlatform::default();
    assert_eq!(forget(&platform), Ok(()));
    assert_eq!(forget(&platform), Ok(()));
    assert_eq!(platform.stored_credentials(), None);
}

#[test]
fn a_failed_erase_reports_the_error_and_a_retry_finishes_it() {
    let platform = paired_platform();
    platform.set_forget_failure(true);
    let error = forget(&platform).expect_err("the vault refuses");
    assert!(error.contains("could not be erased"), "{error}");
    assert_eq!(platform.stored_credentials().as_deref(), Some("bundle"));

    platform.set_forget_failure(false);
    assert_eq!(forget(&platform), Ok(()));
    assert_eq!(platform.stored_credentials(), None);
}

#[test]
fn a_platform_without_a_vault_cannot_claim_to_have_forgotten() {
    // The trait's own default (nothing overridden), not a mock's copy of its message.
    let platform = BarePlatform::new();
    let error = forget(&platform).expect_err("no vault, no claim");
    assert!(error.contains("no encrypted credential vault"), "{error}");

    // A mock that is told it has no vault behaves the same.
    let mock = MockPlatform::default();
    mock.set_vault_available(false);
    let error = forget(&mock).expect_err("no vault, no claim");
    assert!(error.contains("no encrypted credential vault"), "{error}");
}

#[test]
fn clearing_the_server_settings_keeps_the_preferences() {
    let mut settings = MobileSettings::default();
    settings.remote.name = "Studio".to_owned();
    settings.remote.address = "192.168.1.5:7000".to_owned();
    settings.remote.enrolled = true;
    settings.remote.transfer = RemoteTransfer::FullData;
    settings.remote.cadence_ms = 900;
    settings.remote.allow_metered = true;
    settings.render.backend = RenderBackend::Remote;

    assert!(clear_server_settings(&mut settings));

    assert_eq!(settings.remote.name, "");
    assert_eq!(settings.remote.address, "");
    assert!(!settings.remote.enrolled);
    assert_eq!(settings.render.backend, RenderBackend::Automatic);
    assert_eq!(settings.remote.transfer, RemoteTransfer::FullData);
    assert_eq!(settings.remote.cadence_ms, 900);
    assert!(settings.remote.allow_metered);
}

#[test]
fn clearing_the_server_settings_leaves_another_backend_alone() {
    for backend in [
        RenderBackend::Automatic,
        RenderBackend::DeviceCpu,
        RenderBackend::DeviceGpu,
    ] {
        let mut settings = MobileSettings::default();
        settings.remote.address = "host:1".to_owned();
        settings.remote.enrolled = true;
        settings.render.backend = backend;

        assert!(!clear_server_settings(&mut settings));

        assert_eq!(settings.render.backend, backend);
        assert_eq!(settings.remote.address, "");
        assert!(!settings.remote.enrolled);
    }
}
