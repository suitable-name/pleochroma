// The connection handler: Issue and Claim exchanges over in-memory duplexes.

use super::{
    DuplexHalf, OPERATOR_SECRET, authorised_registry, claim_via_handler, issue_via_handler,
    loopback_peer, remote_peer, rustls_pemfile_cert,
};
use crate::{
    enroll::{
        TOKEN_TTL_SECS,
        connection::{MAX_ENROLL_REQUEST_LEN, handle_enroll_connection},
        registry::{EnrollIssueError, EnrollRegistry},
    },
    pki,
    test_support::TempDir,
};
use pleochroma_net::{
    enroll::{EnrollRequest, EnrollResponse},
    token,
};
use std::{io::Cursor, net::SocketAddr, time::Duration};
use zeroize::Zeroizing;

// ---- allowlist ordering -------------------------------------------------------

#[test]
fn allowlist_gains_the_fingerprint_only_after_a_successful_claim() {
    let temp = TempDir::new("allowlist-order");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist_path = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();

    let (encoded, _ttl) = registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();

    // Absent beforehand: issuing never touches the allowlist.
    assert!(
        !allowlist_path.exists(),
        "issuing a token must not create/append the allowlist"
    );

    // Drive the real connection handler, not just the registry in isolation.
    let mut input = Vec::new();
    let decoded = token::decode(&encoded).unwrap();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(
        &mut duplex,
        &registry,
        &dir,
        Some(&allowlist_path),
        Some(loopback_peer()),
    )
    .unwrap();

    let mut out = Cursor::new(duplex.out);
    let response: EnrollResponse = pleochroma_net::messages::read_message(&mut out).unwrap();
    assert!(
        matches!(response, EnrollResponse::Claimed { .. }),
        "{response:?}"
    );

    let allowlist = pleochroma_net::tls::Allowlist::load(&allowlist_path).unwrap();
    assert_eq!(
        allowlist.len(),
        1,
        "exactly the claimed certificate, appended once"
    );
}

#[test]
fn a_failed_claim_never_touches_the_allowlist() {
    let temp = TempDir::new("allowlist-no-touch");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let allowlist_path = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();

    registry
        .issue_with_ttl(&dir, "laptop", Duration::from_secs(60))
        .unwrap();

    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: [0u8; token::SECRET_LEN], // essentially certainly wrong
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(
        &mut duplex,
        &registry,
        &dir,
        Some(&allowlist_path),
        Some(loopback_peer()),
    )
    .unwrap();

    let mut out = Cursor::new(duplex.out);
    let response: EnrollResponse = pleochroma_net::messages::read_message(&mut out).unwrap();
    assert!(
        matches!(response, EnrollResponse::ClaimFailed),
        "{response:?}"
    );
    assert!(!allowlist_path.exists());
}

// ---- Bounded read ----------------------------------------------------------------

/// A malicious/corrupt length prefix declaring far more than
/// `connection::MAX_ENROLL_REQUEST_LEN` must be rejected from the 4-byte prefix alone,
/// before `handle_enroll_connection` ever attempts to allocate a buffer for it -- this
/// listener accepts a connection from anyone (no client certificate required), so an
/// unauthenticated peer must not be able to make it commit to a huge allocation.
#[test]
fn handle_enroll_connection_rejects_an_oversized_length_prefix_without_allocating() {
    let temp = TempDir::new("oversized-prefix");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    // The four-byte prefix alone must trigger the refusal. Reading a payload
    // would hit EOF instead of reporting the declared size and the limit.
    let len = 0x1FFF_FFFF_u32;
    let mut duplex = DuplexHalf::new(len.to_le_bytes().to_vec());
    let err = handle_enroll_connection(&mut duplex, &registry, &dir, None, Some(loopback_peer()))
        .unwrap_err();
    assert!(err.contains("exceeds"), "{err}");

    let mut out = duplex.out.as_slice();
    let reply: EnrollResponse = pleochroma_net::messages::read_message(&mut out).unwrap();
    let EnrollResponse::IssueRefused { reason } = reply else {
        panic!("expected an oversized request refusal, got {reply:?}");
    };
    assert_eq!(
        reason,
        format!(
            "the request is {len} bytes, over the {MAX_ENROLL_REQUEST_LEN}-byte limit of one enrollment request"
        )
    );
    assert!(
        out.is_empty(),
        "unexpected bytes after the refusal: {out:?}"
    );
}

// ---- Issue is loopback-only -----------------------------------------------------

#[test]
fn issue_is_refused_from_a_non_loopback_peer() {
    let temp = TempDir::new("issue-remote-refused");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = authorised_registry();

    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::IssueAuthorized {
            name: "intruder".to_string(),
            operator_secret: OPERATOR_SECRET,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(&mut duplex, &registry, &dir, None, Some(remote_peer())).unwrap();

    let mut out = Cursor::new(duplex.out);
    let response: EnrollResponse = pleochroma_net::messages::read_message(&mut out).unwrap();
    assert!(
        matches!(response, EnrollResponse::IssueRefused { .. }),
        "{response:?}"
    );
    assert_eq!(registry.pending.lock().unwrap().len(), 0);
}

#[test]
fn issue_succeeds_from_a_loopback_peer() {
    let temp = TempDir::new("issue-loopback-ok");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = authorised_registry();

    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::IssueAuthorized {
            name: "laptop".to_string(),
            operator_secret: OPERATOR_SECRET,
        },
    )
    .unwrap();
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(&mut duplex, &registry, &dir, None, Some(loopback_peer())).unwrap();

    let mut out = Cursor::new(duplex.out);
    let response: EnrollResponse = pleochroma_net::messages::read_message(&mut out).unwrap();
    let EnrollResponse::Issued {
        token,
        expires_in_secs,
    } = response
    else {
        panic!("expected Issued, got {response:?}");
    };
    assert!(token.starts_with(pleochroma_net::token::TOKEN_PREFIX));
    assert_eq!(expires_in_secs, TOKEN_TTL_SECS);
}

/// A worker enrollment registry mints `worker:<name>` certificates and appends them to
/// the worker allowlist; each listener refuses an `Issue` for the other role.
#[test]
fn a_worker_listener_mints_worker_certificates_and_refuses_viewer_issues() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("worker-role");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let workers = EnrollRegistry::for_role(PeerRole::Worker)
        .with_operator_secret(Zeroizing::new(OPERATOR_SECRET));
    let viewers = authorised_registry();

    assert!(matches!(
        issue_via_handler(&workers, &dir, "laptop"),
        EnrollResponse::IssueRefused { reason } if reason.contains("--role worker")
    ));
    assert!(matches!(
        issue_via_handler(&viewers, &dir, "worker:box"),
        EnrollResponse::IssueRefused { reason } if reason.contains("WORKER enrollment")
    ));
    let EnrollResponse::Issued { token, .. } = issue_via_handler(&workers, &dir, "worker:box")
    else {
        panic!("a worker issue on the worker listener must succeed");
    };

    let decoded = token::decode(&token).unwrap();
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &EnrollRequest::Claim {
            secret: *decoded.secret,
        },
    )
    .unwrap();
    let worker_allowlist = dir.join(pki::WORKER_ALLOWLIST_FILE);
    let mut duplex = DuplexHalf::new(input);
    handle_enroll_connection(
        &mut duplex,
        &workers,
        &dir,
        Some(&worker_allowlist),
        Some(loopback_peer()),
    )
    .unwrap();
    let response: EnrollResponse =
        pleochroma_net::messages::read_message(&mut Cursor::new(duplex.out)).unwrap();
    let EnrollResponse::Claimed {
        client_cert_pem, ..
    } = response
    else {
        panic!("expected Claimed, got {response:?}");
    };
    let der = rustls_pemfile_cert(&client_cert_pem);
    assert_eq!(pki::role_of_certificate(&der).unwrap(), PeerRole::Worker);
    let allowlist = pleochroma_net::tls::Allowlist::load(&worker_allowlist).unwrap();
    assert!(allowlist.contains(&pleochroma_net::tls::fingerprint(&der.into())));
}

// ---- A claim connection cannot issue a render request --------------------------

// Only compilable on a `worker` build -- `RenderRequest`/`SceneState` don't exist
// without it, and a library-only build has no render protocol to reach anyway.
#[cfg(feature = "worker")]
#[test]
fn a_claim_connection_cannot_issue_a_render_request() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::LightingPreset},
    };
    use pleochroma_net::{
        SceneState,
        messages::{ClientMessage, RenderRequest, StreamConfig, TransferMode},
    };

    let temp = TempDir::new("no-render-on-enroll");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = EnrollRegistry::new();

    // A real render-protocol RenderRequest -- what the render listener would accept.
    let scene = SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 4,
        height: 4,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    };
    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 4,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 0,
            preview: None,
        },
    };
    let mut input = Vec::new();
    pleochroma_net::messages::write_message(
        &mut input,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();

    let mut duplex = DuplexHalf::new(input);
    // `handle_enroll_connection` takes only the write timeout trait of the deadline writes and
    // writes only one `EnrollResponse`, so there's no code path to rendering. postcard's enum encoding
    // is a bare variant index, not self-describing, so the RenderRequest bytes might
    // decode as a garbage `EnrollRequest` variant instead of failing outright -- either
    // way, whatever gets written back must decode as an `EnrollResponse` and nothing else.
    let _ = handle_enroll_connection(&mut duplex, &registry, &dir, None, Some(loopback_peer()));
    if !duplex.out.is_empty() {
        let mut out = Cursor::new(duplex.out);
        let response: EnrollResponse = pleochroma_net::messages::read_message(&mut out)
            .expect("the only thing this listener ever writes is an EnrollResponse");
        assert!(
            matches!(
                response,
                EnrollResponse::Issued { .. }
                    | EnrollResponse::IssueRefused { .. }
                    | EnrollResponse::Claimed { .. }
                    | EnrollResponse::ClaimFailed
            ),
            "{response:?}"
        );
        assert_eq!(
            out.position(),
            out.get_ref().len() as u64,
            "nothing beyond one EnrollResponse may ever be written back on this listener"
        );
    }
}

// ---- Claim events, other roles ------------------------------------------------------

/// Remote administration on: the viewer registry issues monitor and admin codes, a claim
/// gives the certificate the role prefix and lists it in that role's allowlist, and the
/// claim event carries the role. Off (no registered allowlist): nothing is issued.
#[test]
fn monitor_and_admin_codes_need_their_registered_allowlists() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("remote-admin-codes");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let registry = authorised_registry();
    let events = registry.subscribe();

    // Off: refused both ways, nothing left pending.
    assert!(matches!(
        issue_via_handler(&registry, &dir, "monitor:wall"),
        EnrollResponse::IssueRefused { reason } if reason.contains("remote administration")
    ));
    assert!(matches!(
        issue_via_handler(&registry, &dir, "admin:ops"),
        EnrollResponse::IssueRefused { reason } if reason.contains("--allow-remote-admin")
    ));
    assert!(
        registry
            .issue_for_role(&dir, "wall", PeerRole::Monitor)
            .is_err()
    );
    assert_eq!(registry.pending.lock().unwrap().len(), 0);

    // On: the two allowlists are registered.
    let monitors = pki::monitor_allowlist_in(&dir);
    let admins = pki::admin_allowlist_in(&dir);
    registry.register_allowlist(PeerRole::Monitor, monitors.clone());
    registry.register_allowlist(PeerRole::Admin, admins.clone());

    for (name, role, list) in [
        ("monitor:wall", PeerRole::Monitor, &monitors),
        ("admin:ops", PeerRole::Admin, &admins),
    ] {
        let EnrollResponse::Issued { token, .. } = issue_via_handler(&registry, &dir, name) else {
            panic!("{name} must be issued while remote administration is on");
        };
        let response = claim_via_handler(&registry, &dir, None, &token, remote_peer());
        let EnrollResponse::Claimed {
            client_cert_pem, ..
        } = response
        else {
            panic!("expected Claimed, got {response:?}");
        };
        let der = rustls_pemfile_cert(&client_cert_pem);
        assert_eq!(pki::role_of_certificate(&der).unwrap(), role);
        let cn = pki::role::subject_common_name(&der).unwrap().unwrap();
        assert!(cn.starts_with(name.split(':').next().unwrap()), "{cn}");
        let allowlist = pleochroma_net::tls::Allowlist::load(list).unwrap();
        assert!(allowlist.contains(&pleochroma_net::tls::fingerprint(&der.into())));
        let claim = events.try_recv().expect("a claim event");
        assert_eq!(claim.role, role);
        assert_eq!(claim.name, cn);
    }
    // The viewer allowlist is not touched by these claims.
    assert!(!pki::viewer_allowlist_in(&dir).exists());

    // A worker listener never issues them, even with the allowlists registered.
    let workers = EnrollRegistry::for_role(PeerRole::Worker)
        .with_operator_secret(Zeroizing::new(OPERATOR_SECRET));
    workers.register_allowlist(PeerRole::Monitor, monitors);
    assert!(matches!(
        issue_via_handler(&workers, &dir, "monitor:wall"),
        EnrollResponse::IssueRefused { reason } if reason.contains("VIEWER enrollment")
    ));
}

#[test]
fn a_claim_emits_role_fingerprint_and_peer_to_every_subscriber() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("claim-event");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();
    let worker_allowlist = dir.join(pki::WORKER_ALLOWLIST_FILE);
    let viewer_allowlist = dir.join(pki::VIEWER_ALLOWLIST_FILE);
    let registry = EnrollRegistry::new();
    registry.register_allowlist(PeerRole::Worker, worker_allowlist.clone());
    let first = registry.subscribe();
    let second = registry.subscribe();

    let issued = registry
        .issue_for_role(&dir, "box", PeerRole::Worker)
        .unwrap();
    let before = first.try_recv();
    assert!(before.is_err(), "issuing alone sends no event");

    let peer: SocketAddr = "192.168.1.50:41234".parse().unwrap();
    let reply = claim_via_handler(
        &registry,
        &dir,
        Some(&viewer_allowlist),
        &issued.token,
        peer,
    );
    assert!(matches!(reply, EnrollResponse::Claimed { .. }), "{reply:?}");

    for receiver in [&first, &second] {
        let event = receiver.try_recv().expect("one claim event per subscriber");
        assert_eq!(event.id, issued.id);
        assert_eq!(event.role, PeerRole::Worker);
        assert_eq!(event.peer, peer);
        assert!(event.name.starts_with(pki::WORKER_CN_PREFIX));
        let allowlist = pleochroma_net::tls::Allowlist::load(&worker_allowlist).unwrap();
        assert!(allowlist.contains(&event.fingerprint));
        assert!(receiver.try_recv().is_err(), "exactly one event");
    }
    assert!(!viewer_allowlist.exists(), "the viewer list is not touched");

    // The event holds no secret.
    let shown = format!("{:?}", first.try_recv());
    assert!(!shown.contains("GW1"), "{shown}");
    let issued_debug = format!("{issued:?}");
    assert!(!issued_debug.contains(&issued.token), "{issued_debug}");

    // A dropped receiver is forgotten without disturbing the others.
    drop(second);
    let again = registry
        .issue_for_role(&dir, "box2", PeerRole::Worker)
        .unwrap();
    let reply = claim_via_handler(&registry, &dir, None, &again.token, peer);
    assert!(matches!(reply, EnrollResponse::Claimed { .. }), "{reply:?}");
    assert_eq!(first.try_recv().unwrap().id, again.id);
}

// The old form of this test issued the code and expected the claim to fail afterwards, which
// spent the code and left the device with nothing (test wrong, code wrong: the refusal belongs at
// issue time, so no code is minted that can never be listed). Would fail if an issue for another
// role without a registered allowlist were accepted again.
#[test]
fn an_issue_of_another_role_without_a_registered_allowlist_is_refused_at_issue() {
    use pleochroma_net::messages::PeerRole;
    let temp = TempDir::new("issue-no-allowlist");
    let dir = temp.path().to_path_buf();
    pki::init(&dir).unwrap();

    let viewers = EnrollRegistry::new();
    let workers = EnrollRegistry::for_role(PeerRole::Worker);
    for (registry, role) in [
        (&viewers, PeerRole::Worker),
        (&workers, PeerRole::Viewer),
        (&viewers, PeerRole::Monitor),
    ] {
        let err = registry.issue_for_role(&dir, "box", role).unwrap_err();
        assert!(
            matches!(err, EnrollIssueError::UnsupportedRole(r) if r == role),
            "{err}"
        );
        assert_eq!(
            registry.pending.lock().unwrap().len(),
            0,
            "nothing is minted"
        );
    }

    viewers.register_allowlist(PeerRole::Worker, dir.join(pki::WORKER_ALLOWLIST_FILE));
    let issued = viewers
        .issue_for_role(&dir, "box", PeerRole::Worker)
        .expect("a registered allowlist lets the role be issued");
    let reply = claim_via_handler(&viewers, &dir, None, &issued.token, loopback_peer());
    assert!(matches!(reply, EnrollResponse::Claimed { .. }), "{reply:?}");
}
