//! The status of a real coordinator, end to end: what `serve` was started with and what it
//! finds on disk reach the snapshot a window or a session reads, and that snapshot is built by
//! the refresher, never by the poller.

use super::{ClientCertificates, StatusBoard, latest, status};
use crate::{
    cli::Library,
    coordinator::{LivenessConfig, WorkerInfo},
    test_support::{FAST_LIVENESS, ServerFixture, TempDir, server::ephemeral_tls},
};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, CoordinatorStatus},
    messages::{Backend, PayloadEncoding, PeerRole, RenderCapability},
    tls::{append_to_allowlist, fingerprint, fingerprint_to_hex, load_certs},
};
use std::{
    net::{TcpListener, TcpStream},
    time::Duration,
};

/// Waits for stored snapshots (each newer than the last seen) until one satisfies `wanted`;
/// `None` when none does within a bounded number of them.
fn wait_for_snapshot(
    board: &StatusBoard,
    wanted: impl Fn(&CoordinatorStatus) -> bool,
) -> Option<CoordinatorStatus> {
    let mut seen = 0;
    for _ in 0..40 {
        let (number, snapshot) = board.wait_newer(seen, Duration::from_secs(10))?;
        seen = number;
        if wanted(&snapshot) {
            return Some(CoordinatorStatus::clone(&snapshot));
        }
    }
    None
}

/// `--trust-any-client-cert` reaches the status as `AnyAccepted`, in the built status and in
/// the stored snapshot a poller reads.
#[test]
fn the_any_certificate_mode_of_a_started_coordinator_shows_in_the_status() {
    let fixture = ServerFixture::coordinator_with("status-any-cert", FAST_LIVENESS, |args| {
        args.transport = ephemeral_tls(true);
    });

    assert_eq!(
        status(&fixture).client_certificates,
        ClientCertificates::AnyAccepted
    );
    assert_eq!(
        latest(&fixture).client_certificates,
        ClientCertificates::AnyAccepted
    );
}

/// A rendering coordinator's status carries the certificate mode, the kind
/// of a render's route and the job limits and retention in force as typed values. Fails when
/// the status stops filling one of them.
#[test]
fn the_typed_facts_of_a_rendering_coordinator_reach_the_status() {
    use crate::control::renders::{self, ActiveRenderStart};
    use pleochroma_net::admin::status::{RenderKind, RouteKind};

    let fixture = ServerFixture::coordinator_with("status-typed-facts", FAST_LIVENESS, |args| {
        args.transport = ephemeral_tls(true);
        args.render = true;
        args.compute_mode = crate::cli::ComputeMode::OnlyCpu;
    });
    let guard = fixture.live.renders().begin(ActiveRenderStart {
        device: "t-typed-phone".to_owned(),
        fingerprint: String::new(),
        kind: RenderKind::Live,
        engine: renders::PATH_TRACED.to_owned(),
        width: 64,
        height: 36,
        target: None,
        route: renders::RenderRoute::new(false, 1),
    });

    let shown = status(&fixture);
    assert_eq!(shown.client_certificates, ClientCertificates::AnyAccepted);
    let mine = shown
        .renders
        .iter()
        .find(|r| r.id == guard.id())
        .expect("the render is listed");
    assert_eq!(mine.route_kind, RouteKind::RenderComputers);
    assert_eq!(shown.jobs_summary.retention_secs, Some(7 * 24 * 3600));
    assert_eq!(shown.jobs_summary.max_active_per_owner, 8);
    drop(guard);
}

/// A library file that is no database does not stop the coordinator; the status says which file
/// and why, and shows no library.
#[test]
fn a_library_that_cannot_be_opened_shows_its_cause_in_the_status() {
    let dir = TempDir::new("status-bad-library");
    let broken = dir.join("damaged-library.sqlite");
    std::fs::write(
        &broken,
        "this is plain text, not a database file. ".repeat(20),
    )
    .expect("the file is written");
    let fixture = ServerFixture::insecure_with("status-bad-library-serve", |args| {
        args.library = Library::Db(broken.clone());
    });

    let library = status(&fixture).library;
    assert_eq!(library.path, None, "nothing is served");
    let problem = library.problem.expect("the reason it did not open");
    assert!(problem.contains("damaged-library.sqlite"), "{problem}");
    assert_eq!(
        latest(&fixture).library.problem.as_deref(),
        Some(problem.as_str()),
        "the stored snapshot says the same"
    );
}

/// An allowlist that exists but cannot be read reaches `warnings` with its file and line.
#[test]
fn an_unreadable_allowlist_shows_as_a_warning_in_the_status() {
    let fixture = ServerFixture::coordinator("status-broken-list", FAST_LIVENESS);
    std::fs::write(
        crate::pki::worker_allowlist_in(fixture.pki()),
        format!("{}\nnot a fingerprint\n", "55".repeat(32)),
    )
    .expect("the list is broken");

    let shown = status(&fixture);
    assert!(
        shown
            .warnings
            .iter()
            .any(|warning| warning.contains("allowlist-workers.txt:2")),
        "{:?}",
        shown.warnings
    );
}

/// A renamed render computer shows its allowlist name in the status row and in the disconnect's
/// audit line, not the certificate label it joined with. Fails when the status or the
/// disconnect stops handing the device names to the computer lookup.
#[test]
fn a_renamed_render_computer_shows_its_new_name_in_the_status_and_the_audit() {
    let fixture = ServerFixture::coordinator("status-renamed-computer", LivenessConfig::default());
    let device = [5_u8; 32];
    append_to_allowlist(
        &crate::pki::worker_allowlist_in(fixture.pki()),
        &device,
        "worker:rig",
    )
    .expect("listed");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let near = TcpStream::connect(listener.local_addr().expect("address")).expect("connect");
    let (far, _) = listener.accept().expect("accept");
    let peer = near.local_addr().expect("address");
    let registry = fixture.registry.as_ref().expect("a worker port");
    registry.insert(
        WorkerInfo {
            worker_id: registry.allocate_id(),
            capability: RenderCapability {
                backend: Backend::Cpu { threads: 4 },
                max_pixels: 1_000,
                min_cadence_ms: 100,
                hdr: false,
            },
            peer: Some(peer),
            label: Some("rig".to_owned()),
            fingerprint: Some(device),
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        },
        Box::new(near),
        None,
    );
    let _tracked = fixture.control.table().register(
        "rig".to_owned(),
        device,
        PeerRole::Worker,
        Some(peer),
        far.try_clone().ok(),
    );

    fixture.rename(&device, "Garage").expect("renamed");
    let shown = status(&fixture);
    let row = shown
        .render_computers
        .iter()
        .find(|row| row.fingerprint == fingerprint_to_hex(&device))
        .expect("the joined computer has a row");
    assert_eq!(row.name, "Garage");

    let events = fixture.events();
    fixture.disconnect_worker(&device).expect("disconnected");
    let audited = events.try_iter().find_map(|event| match event {
        CoordinatorEvent::AdminAction { action, target, .. } => Some((action, target)),
        _ => None,
    });
    assert_eq!(
        audited,
        Some((
            "disconnected render computer".to_owned(),
            "Garage".to_owned()
        ))
    );
}

/// The first snapshot exists when the coordinator is handed out, and polling it builds nothing:
/// every build after the start is the refresher's.
#[test]
fn polling_the_status_never_builds_a_snapshot_on_the_callers_thread() {
    let fixture = ServerFixture::insecure("status-no-poller-build");
    let board = fixture.status_board();
    assert!(
        board.last().is_some(),
        "the first snapshot was built before start returned"
    );
    // The first build ran on the thread that started the coordinator (this one).
    let before = board.builds_outside_the_refresher();

    for _ in 0..5 {
        let polled = latest(&fixture);
        assert_eq!(polled.addresses.viewer, Some(fixture.viewer_addr));
    }
    assert_eq!(
        board.builds_outside_the_refresher(),
        before,
        "a poll reads the stored snapshot"
    );
}

/// A revoke shows in the next stored snapshot: the device is in snapshots before it and gone
/// from the ones after it.
#[test]
fn a_revoked_device_is_gone_from_the_next_stored_snapshot() {
    let fixture = ServerFixture::coordinator("status-revoke-snapshot", FAST_LIVENESS);
    let bundle = fixture.bundle("revoked-phone", PeerRole::Viewer);
    let certs = load_certs(&bundle.join(crate::pki::CLIENT_CERT_FILE)).expect("its certificate");
    let device = fingerprint(&certs[0]);
    let hex = fingerprint_to_hex(&device);
    let board = fixture.status_board();
    let listed = |status: &CoordinatorStatus| status.devices.iter().any(|d| d.fingerprint == hex);
    assert!(
        wait_for_snapshot(board, listed).is_some(),
        "the paired device shows"
    );

    fixture.revoke(&device).expect("the device is revoked");

    // A build that was already running may store one more snapshot with the device; the
    // revoke's event forces the build after it, so the device is gone from a snapshot stored
    // within moments, not only at the next tick.
    assert!(
        wait_for_snapshot(board, |status| !listed(status)).is_some(),
        "a snapshot stored after the revoke lacks the device"
    );
}
