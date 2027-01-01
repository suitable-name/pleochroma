//! Protocol 49 in one place: every message the version changed round-trips through postcard and
//! through a frame, and a peer of any other version is refused by the shared handshake that
//! every peer entry point (the desktop app, the mobile core) calls.
//!
//! The per-message tests live next to their types; this table is the check that none of them
//! was dropped, and that the version number and the new error codes did not move.

use pleochroma_net::{
    admin::{
        protocol::{AdminPush, AdminReply, AdminRequest},
        status::{
            ActiveRender, ClientCertificates, CoordinatorEvent, CoordinatorState,
            CoordinatorStatus, IssuedToken, LogCursor, LogLevel, LogLine, RenderComputerStatus,
            RenderHardware, RenderKind, RouteKind, SettingField, SettingsPatch, TokenId, WorkerId,
        },
    },
    client::{ClientError, handshake::handshake},
    handshake::Incompatible,
    messages::{PROTOCOL_VERSION, PeerRole, Progress, error_codes, read_message, write_message},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fmt::Debug,
    io::{Cursor, Read, Write},
};

/// Round-trips `value` through postcard and through a length-framed message.
fn round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let bytes = postcard::to_allocvec(value).expect("encodes");
    let back: T = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(&back, value, "postcard");
    let mut wire = Vec::new();
    write_message(&mut wire, value).expect("frames");
    let back: T = read_message(&mut Cursor::new(wire)).expect("reads the frame");
    assert_eq!(&back, value, "frame");
}

fn status_with_every_new_field() -> CoordinatorStatus {
    let mut status = CoordinatorStatus::minimal(
        "Studio PC",
        "0.12.5",
        PROTOCOL_VERSION,
        CoordinatorState::Running,
    );
    status.now = 1_700_000_500;
    status.client_certificates = ClientCertificates::AnyAccepted;
    status.library.problem = Some("The file is locked by another program.".to_string());
    status.jobs_summary.retention_secs = Some(7 * 86_400);
    status.jobs_summary.max_active_per_owner = 8;
    status.saved_settings = Some(SettingsPatch {
        job_retention_days: Some(14),
        ..SettingsPatch::default()
    });
    status.settings_differ = SettingField::ALL.to_vec();
    status.library.designs = Some(4_812);
    status.render_computers.push(RenderComputerStatus {
        id: WorkerId(3),
        name: "garage-rig".to_string(),
        fingerprint: "cd".repeat(32),
        own_lane: false,
        hardware: RenderHardware::Gpu,
        hardware_name: "RTX 4070".to_string(),
        threads: 24,
        slots: 2,
        busy: 1,
        // Not representable in `f32`: a narrowing cast would change it.
        rate: Some(0.1 + 0.2),
        platform: "Worker \u{b7} Windows".to_string(),
        connected_since: Some(1_700_000_100),
        activity: "Rendering".to_string(),
        address: Some("10.0.0.2".to_string()),
        source_differs: false,
    });
    status.renders.push(ActiveRender {
        id: 7,
        device: "Phone 1".to_string(),
        fingerprint: "ab".repeat(32),
        kind: RenderKind::FinalImage,
        engine: "Path-Traced".to_string(),
        width: 1920,
        height: 1080,
        samples_done: 128,
        samples_target: Some(512),
        started_unix: 1_700_000_300,
        route: "1 render computer".to_string(),
        route_kind: RouteKind::RenderComputers,
        rate_mps: Some(4.2),
        preparing: Some((12, 40)),
    });
    status
}

fn line(seq: u64) -> LogLine {
    LogLine {
        run: 77,
        seq,
        time: 5,
        level: LogLevel::Warn,
        target: "serve".to_string(),
        message: "hello".to_string(),
    }
}

/// The version and the codes that this round added are fixed numbers: a peer built before and a
/// peer built after read the same ones.
#[test]
fn the_version_and_the_new_error_codes_are_the_ones_of_protocol_49() {
    // 49 added the codes below; 50 added the single-reply tags, 51 removed two messages 52
    // put the figure model into the analysis requests, and 53 appended the match count of a library
    // search; none of them changed the codes.
    assert_eq!(PROTOCOL_VERSION, 53);
    assert_eq!(error_codes::REQUEST_IN_FLIGHT, 17);
    assert_eq!(error_codes::JOB_STORE_FAILED, 18);
}

/// One named check of the table: a label and the round trip it runs.
type TableRow = (&'static str, Box<dyn Fn()>);

/// One row per message the version changed.
#[test]
fn every_message_protocol_49_changed_round_trips() {
    let table: Vec<TableRow> = vec![
        (
            "Subscribe carries the log cursor",
            Box::new(|| {
                round_trip(&AdminRequest::Subscribe {
                    req_id: 1,
                    status_ms: 1000,
                    level: Some(LogLevel::Info),
                    after: Some(LogCursor { run: 77, seq: 4 }),
                });
                round_trip(&AdminRequest::Subscribe {
                    req_id: 2,
                    status_ms: 1000,
                    level: None,
                    after: None,
                });
            }),
        ),
        (
            "LogLine carries run and seq",
            Box::new(|| round_trip(&AdminPush::Log(line(5)))),
        ),
        (
            "DisconnectWorker names a fingerprint",
            Box::new(|| {
                round_trip(&AdminRequest::DisconnectWorker {
                    req_id: 10,
                    fingerprint: "ef".repeat(32),
                });
            }),
        ),
        (
            "IssuedToken carries id, name and the lifetime",
            Box::new(|| {
                round_trip(&AdminPush::ok(
                    4,
                    AdminReply::Token(IssuedToken {
                        id: TokenId(3),
                        token: "TOKEN".to_string(),
                        link: "pleochroma://pair?t=TOKEN".to_string(),
                        name: "Attic PC".to_string(),
                        expires_in_secs: 180,
                    }),
                ));
            }),
        ),
        (
            "TokenClaimed has an optional id",
            Box::new(|| {
                for id in [Some(TokenId(3)), None] {
                    round_trip(&AdminPush::Event(CoordinatorEvent::TokenClaimed {
                        id,
                        role: PeerRole::Worker,
                        fingerprint: "ab".repeat(32),
                        peer: "10.0.0.2:4000".parse().expect("an address"),
                    }));
                }
            }),
        ),
        (
            "the new error codes travel in a response",
            Box::new(|| {
                for code in [
                    error_codes::REQUEST_IN_FLIGHT,
                    error_codes::JOB_STORE_FAILED,
                ] {
                    round_trip(&AdminPush::err(
                        14,
                        pleochroma_net::admin::protocol::AdminError::new(code, "Try again."),
                    ));
                }
            }),
        ),
        (
            "CoordinatorStatus carries its new fields",
            Box::new(|| {
                let status = status_with_every_new_field();
                round_trip(&status);
                round_trip(&AdminPush::Status(Box::new(status.clone())));
                round_trip(&AdminPush::ok(3, AdminReply::Status(Box::new(status))));
            }),
        ),
        (
            "Progress carries rows_done",
            Box::new(|| {
                round_trip(&Progress {
                    request_id: 42,
                    samples_done: 128,
                    rows_done: 1_000_000_007,
                });
            }),
        ),
    ];
    for (name, check) in &table {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(check));
        assert!(outcome.is_ok(), "protocol 49 row failed: {name}");
    }
    assert_eq!(table.len(), 8);
}

/// A stream that answers with fixed bytes and keeps what the client wrote.
struct Scripted {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A coordinator of any other protocol version is refused by the handshake all peers share,
/// and the refusal names both versions: the version before this one (49, never released on its
/// own), the version of the last release (47), the next one and the two ends of the range.
#[test]
fn a_peer_of_another_protocol_version_is_refused_naming_both_versions() {
    let others = [PROTOCOL_VERSION - 1, 47, PROTOCOL_VERSION + 1, 1, u16::MAX];
    for remote in others {
        let mut reply = Vec::new();
        write_message(&mut reply, &remote).expect("frames the version probe");
        let mut stream = Scripted {
            input: Cursor::new(reply),
            output: Vec::new(),
        };
        let error = handshake(&mut stream).expect_err("another version is refused");
        assert!(
            matches!(
                error,
                ClientError::Incompatible(Incompatible::ProtocolVersionMismatch {
                    local: PROTOCOL_VERSION,
                    remote: seen,
                }) if seen == remote
            ),
            "version {remote}: {error:?}"
        );
        let text = error.to_string();
        assert!(text.contains(&format!("v{PROTOCOL_VERSION}")), "{text}");
        assert!(text.contains(&format!("v{remote}")), "{text}");
        assert!(!stream.output.is_empty(), "the client sent its HELLO first");
    }
}
