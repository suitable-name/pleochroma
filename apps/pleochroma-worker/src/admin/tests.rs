//! Remote administration over a real coordinator: real certificates, real mutual TLS on
//! loopback, a real `serve` with `--allow-remote-admin` on or off.
//!
//! The gate and the permission table are also covered by their own unit tests
//! (`crate::serve::handshake`, `pleochroma_net::admin::permissions`); these tests prove the
//! pieces work together: the refusal with the setting off, a status, a subscription that
//! pushes, a refused never-remote request, the audit event, the monitor's refusals, revoking a
//! device that is connected, and making, claiming and using a monitor or admin code.

use super::restart;
use crate::{
    cli::{self, Command},
    pki,
    serve::{self, ServeHandle},
    test_support::TempDir,
};
use pleochroma_net::{
    admin::{
        protocol::{AdminError, AdminPush, AdminReply, AdminRequest},
        status::{CoordinatorEvent, CoordinatorStatus, JobId, LogLevel, SettingsPatch, TokenId},
    },
    client::ClientError,
    handshake::UNKNOWN_BUILD_HASH,
    messages::{
        Hello, PROTOCOL_VERSION, PeerRole, error_codes, read_control_message, write_message,
    },
    tls::{fingerprint, fingerprint_to_hex},
};
use rustls::pki_types::ServerName;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

mod client_end_warning;
mod devices;
#[cfg(feature = "worker")]
mod headless;
mod log_resume;
mod oversize;
mod oversize_request;
mod sink_and_idle;

type Client = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

/// A coordinator with TLS on loopback and its certificate folder.
struct Fixture {
    root: PathBuf,
    pki: PathBuf,
    handle: ServeHandle,
    /// Removes the folder when the fixture goes (after the coordinator is shut down).
    _dir: TempDir,
}

impl Fixture {
    /// Starts `serve` with remote administration `remote_admin` and the enrollment listener
    /// when `enroll`.
    fn start(remote_admin: bool, enroll: bool) -> Self {
        let dir = TempDir::new("admin-fixture");
        let root = dir.path().to_path_buf();
        let pki = root.join("pki");
        pki::init(&pki).unwrap();
        pki::issue_server(
            &pki,
            &["localhost".to_string()],
            &["127.0.0.1".parse().unwrap()],
        )
        .unwrap();
        // The viewers' list must exist for `serve` to start; nobody is on it.
        std::fs::write(pki.join(pki::VIEWER_ALLOWLIST_FILE), "").unwrap();

        let ca = pki.join(pki::CA_CERT_FILE).display().to_string();
        let cert = pki.join(pki::SERVER_CERT_FILE).display().to_string();
        let key = pki.join(pki::SERVER_KEY_FILE).display().to_string();
        let db = root.join("absent.sqlite").display().to_string();
        let mut words: Vec<String> = [
            "serve",
            "--ca",
            ca.as_str(),
            "--cert",
            cert.as_str(),
            "--key",
            key.as_str(),
            "--bind",
            "127.0.0.1:0",
            "--no-workers",
            "--db",
            db.as_str(),
        ]
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
        if !enroll {
            words.push("--no-enroll".to_owned());
        }
        if remote_admin {
            words.push("--allow-remote-admin".to_owned());
        }
        let Ok(Command::Serve(args)) = cli::parse(&words) else {
            panic!("the serve arguments parse");
        };
        // A fixture is a headless coordinator whatever another test loaded into this process:
        // its settings sink is its own from the start, so its start writes into no other test's
        // settings file. `saved` tests switch it to the store afterwards.
        let handle = serve::start_headless(&args).expect("the coordinator starts");
        Self {
            root,
            pki,
            handle,
            _dir: dir,
        }
    }

    fn addr(&self) -> SocketAddr {
        self.handle.viewer_addr
    }

    /// A bundle folder for a new device of `role` (also listed on the role's allowlist).
    fn device(&self, name: &str, role: PeerRole) -> PathBuf {
        let bundle = self.root.join(format!("bundle-{name}"));
        pki::issue_client_with_role(&self.pki, name, &bundle, role).unwrap();
        bundle
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.handle.shutdown(Duration::from_secs(10));
    }
}

fn client_config(bundle: &Path) -> Arc<rustls::ClientConfig> {
    let ca = pleochroma_net::tls::load_ca(&bundle.join(pki::CA_CERT_FILE)).unwrap();
    let certs = pleochroma_net::tls::load_certs(&bundle.join(pki::CLIENT_CERT_FILE)).unwrap();
    let key = pleochroma_net::tls::load_private_key(&bundle.join(pki::CLIENT_KEY_FILE)).unwrap();
    pleochroma_net::tls::client_config(ca, certs, key).unwrap()
}

/// The fingerprint (hex) of the device whose bundle is in `bundle`.
fn fingerprint_of(bundle: &Path) -> String {
    let certs = pleochroma_net::tls::load_certs(&bundle.join(pki::CLIENT_CERT_FILE)).unwrap();
    fingerprint_to_hex(&fingerprint(&certs[0]))
}

fn hello_as(role: PeerRole) -> Hello {
    Hello {
        role,
        ..Hello::viewer(PROTOCOL_VERSION, UNKNOWN_BUILD_HASH, UNKNOWN_BUILD_HASH)
    }
}

/// Connects with the certificate in `bundle` and sends a `HELLO` of `role`.
fn admit(addr: SocketAddr, bundle: &Path, role: PeerRole) -> Result<Client, ClientError> {
    let tcp = TcpStream::connect(addr).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let conn = rustls::ClientConnection::new(
        client_config(bundle),
        ServerName::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    )
    .unwrap();
    let mut client = rustls::StreamOwned::new(conn, tcp);
    pleochroma_net::client::handshake_with_hello(&mut client, &hello_as(role))?;
    Ok(client)
}

/// One push, or `None` when none arrives within `wait`.
fn read_push(client: &mut Client, wait: Duration) -> Option<AdminPush> {
    client.sock.set_read_timeout(Some(wait)).unwrap();
    read_control_message::<_, AdminPush>(client).ok()
}

/// Sends `request` and returns its answer; every other push that arrives first goes to `seen`.
fn ask(
    client: &mut Client,
    request: &AdminRequest,
    seen: &mut Vec<AdminPush>,
) -> Result<AdminReply, AdminError> {
    let id = request.req_id();
    write_message(&mut *client, request).unwrap();
    loop {
        match read_push(client, Duration::from_secs(10)).expect("an answer to the request") {
            AdminPush::Response { req_id, result } if req_id == id => return result,
            other => seen.push(other),
        }
    }
}

/// The first push matching `what`: from `seen` or from the connection (up to ten seconds).
fn next_push_matching(
    client: &mut Client,
    seen: &mut Vec<AdminPush>,
    what: impl Fn(&AdminPush) -> bool,
) -> AdminPush {
    if let Some(index) = seen.iter().position(&what) {
        return seen.remove(index);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(push) = read_push(client, Duration::from_millis(500)) {
            if what(&push) {
                return push;
            }
            seen.push(push);
        }
    }
    panic!("the expected push did not arrive");
}

fn status_of(client: &mut Client, seen: &mut Vec<AdminPush>) -> CoordinatorStatus {
    match ask(client, &AdminRequest::Status { req_id: 1 }, seen) {
        Ok(AdminReply::Status(status)) => *status,
        other => panic!("expected a status, got {other:?}"),
    }
}

// ---- The handshake with the setting off and on ----------------------------------------

#[test]
fn with_remote_administration_off_a_monitor_and_an_admin_are_refused_in_plain_words() {
    let fx = Fixture::start(false, false);
    for role in [PeerRole::Monitor, PeerRole::Admin] {
        let bundle = fx.device("remote", role);
        let Err(ClientError::Refused(refusal)) = admit(fx.addr(), &bundle, role) else {
            panic!("{role:?} must be refused while remote administration is off");
        };
        assert_eq!(refusal.code, error_codes::ROLE_REFUSED);
        assert!(
            refusal
                .message
                .contains("remote administration is not available"),
            "{}",
            refusal.message
        );
    }
}

#[test]
fn with_remote_administration_on_the_hello_must_match_the_certificate_and_the_list() {
    let fx = Fixture::start(true, false);
    let monitor = fx.device("wall", PeerRole::Monitor);
    let admin = fx.device("ops", PeerRole::Admin);

    // A monitor certificate cannot say it is an admin.
    let Err(ClientError::Refused(refusal)) = admit(fx.addr(), &monitor, PeerRole::Admin) else {
        panic!("a monitor certificate with an admin HELLO must be refused");
    };
    assert!(
        refusal.message.contains("an admin certificate"),
        "{}",
        refusal.message
    );
    // An admin certificate cannot say it is a viewer: the viewer handler refuses it.
    assert!(admit(fx.addr(), &admin, PeerRole::Viewer).is_err());

    // Matching roles are admitted.
    assert!(admit(fx.addr(), &monitor, PeerRole::Monitor).is_ok());
    assert!(admit(fx.addr(), &admin, PeerRole::Admin).is_ok());

    // A certificate taken off its list is refused at the next connection.
    std::fs::write(pki::admin_allowlist_in(&fx.pki), "").unwrap();
    let Err(ClientError::Refused(refusal)) = admit(fx.addr(), &admin, PeerRole::Admin) else {
        panic!("an unlisted admin certificate must be refused");
    };
    assert!(
        refusal.message.contains("not on the coordinator's list"),
        "{}",
        refusal.message
    );
}

// ---- A session: status, subscribe, denial, audit ----------------------------------------

#[test]
fn an_admin_session_answers_status_pushes_after_subscribe_and_denies_never_remote_requests() {
    let _hook = crate::blocks::lock::lock(&restart::TEST_LOCK);
    restart::clear_hook();
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mine = fingerprint_of(&bundle);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();

    // Status: the coordinator says remote administration is on, and lists this device.
    let status = status_of(&mut client, &mut seen);
    assert!(status.remote_admin_enabled);
    assert!(
        status
            .devices
            .iter()
            .any(|d| d.fingerprint == mine && d.role == PeerRole::Admin && d.online),
        "{:?}",
        status.devices
    );

    // Subscribe: Done, then a status push (and nothing is pushed twice while it is unchanged).
    // The status request above built its answer on the session's thread; the pushes that follow
    // read the snapshot the coordinator's refresher stored and build none.
    let built_before = fx.handle.status_board().builds_outside_the_refresher();
    let subscribed = ask(
        &mut client,
        &AdminRequest::Subscribe {
            req_id: 2,
            status_ms: 1000,
            level: Some(LogLevel::Info),
            after: None,
        },
        &mut seen,
    );
    assert_eq!(subscribed, Ok(AdminReply::Done));
    let pushed = next_push_matching(&mut client, &mut seen, |p| {
        matches!(p, AdminPush::Status(_))
    });
    assert!(matches!(pushed, AdminPush::Status(s) if s.remote_admin_enabled));
    assert_eq!(
        fx.handle.status_board().builds_outside_the_refresher(),
        built_before,
        "the session's status push built a snapshot of its own"
    );

    // A never-remote request is denied in plain words, and nothing changes.
    let denied = ask(
        &mut client,
        &AdminRequest::IssueToken {
            req_id: 3,
            role: PeerRole::Admin,
            name: "sneaky".to_owned(),
        },
        &mut seen,
    )
    .unwrap_err();
    assert!(denied.is_denied(), "{denied:?}");
    assert!(
        denied.message.contains("own computer"),
        "{}",
        denied.message
    );

    // Out-of-range settings are a validation error, not a denial.
    let invalid = ask(
        &mut client,
        &AdminRequest::ApplySettings {
            req_id: 4,
            patch: SettingsPatch {
                max_job_memory_mib: Some(1),
                ..SettingsPatch::default()
            },
        },
        &mut seen,
    )
    .unwrap_err();
    assert_eq!(invalid.code, error_codes::VALIDATION_FAILED);

    // One cannot remove the device one is connected with.
    let own = ask(
        &mut client,
        &AdminRequest::Revoke {
            req_id: 5,
            fingerprint: mine,
        },
        &mut seen,
    )
    .unwrap_err();
    assert_eq!(own.code, error_codes::VALIDATION_FAILED);

    // A headless coordinator has nobody to restart it, and says so.
    let restart_error =
        ask(&mut client, &AdminRequest::Restart { req_id: 6 }, &mut seen).unwrap_err();
    assert!(
        restart_error.message.contains("cannot restart itself"),
        "{}",
        restart_error.message
    );
    assert!(!restart_error.is_denied());

    assert_job_calls_refuse_in_plain_words(&mut client, &mut seen);
}

/// The job calls refuse in plain words (and are not denials) on a coordinator that keeps no jobs
/// here.
fn assert_job_calls_refuse_in_plain_words(client: &mut Client, seen: &mut Vec<AdminPush>) {
    let job = JobId([5; 16]);
    for request in [
        AdminRequest::CancelJob { req_id: 7, id: job },
        AdminRequest::DeleteJob { req_id: 8, id: job },
        AdminRequest::DisconnectWorker {
            req_id: 9,
            fingerprint: "cd".repeat(32),
        },
        AdminRequest::FetchResult { req_id: 10, job },
    ] {
        let error = ask(client, &request, seen).unwrap_err();
        assert!(!error.is_denied(), "{error:?}");
        assert_ne!(error.message, "");
    }
}

#[test]
fn every_command_is_audited_for_the_event_stream_and_the_subscriber() {
    let fx = Fixture::start(true, false);
    let events = fx.handle.events();
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();

    // A viewer on the list, so a rename has something to rename.
    let viewer = fx.root.join("bundle-laptop");
    pki::issue_client(&fx.pki, "laptop", &viewer).unwrap();
    let viewer_fp = fingerprint_of(&viewer);

    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::Subscribe {
                req_id: 1,
                status_ms: 1000,
                level: None,
                after: None,
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::Rename {
                req_id: 2,
                fingerprint: viewer_fp,
                name: "Studio laptop".to_owned(),
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::CancelToken {
                req_id: 3,
                id: TokenId(999),
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );

    // The coordinator's own event stream names who did it and what.
    let mut audited = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while audited.len() < 2 && Instant::now() < deadline {
        if let Ok(CoordinatorEvent::AdminAction {
            who,
            action,
            target,
        }) = events.recv_timeout(Duration::from_millis(200))
        {
            audited.push((who, action, target));
        }
    }
    assert_eq!(audited.len(), 2, "{audited:?}");
    for (who, _, _) in &audited {
        assert!(who.starts_with("ops ("), "{who}");
    }
    assert_eq!(
        (audited[0].1.as_str(), audited[0].2.as_str()),
        ("renamed device", "laptop to Studio laptop")
    );
    assert_eq!(audited[1].1, "cancelled pairing code");

    // The subscribed administrator hears the same events.
    let pushed = next_push_matching(
        &mut client,
        &mut seen,
        |p| matches!(p, AdminPush::Event(CoordinatorEvent::AdminAction { action, .. }) if action == "cancelled pairing code"),
    );
    assert!(matches!(pushed, AdminPush::Event(_)));
}

// ---- The monitor ------------------------------------------------------------------------

#[test]
fn a_monitor_may_read_and_every_command_is_denied() {
    let fx = Fixture::start(true, false);
    let bundle = fx.device("wall", PeerRole::Monitor);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Monitor).expect("a monitor is admitted");
    let mut seen = Vec::new();

    let status = status_of(&mut client, &mut seen);
    assert!(status.remote_admin_enabled);
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::Subscribe {
                req_id: 2,
                status_ms: 1000,
                level: None,
                after: None,
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );

    let fp = "ab".repeat(32);
    let job = JobId([1; 16]);
    let commands = [
        AdminRequest::IssueToken {
            req_id: 10,
            role: PeerRole::Viewer,
            name: "Phone".to_owned(),
        },
        AdminRequest::CancelToken {
            req_id: 11,
            id: TokenId(1),
        },
        AdminRequest::Revoke {
            req_id: 12,
            fingerprint: fp.clone(),
        },
        AdminRequest::Rename {
            req_id: 13,
            fingerprint: fp,
            name: "x".to_owned(),
        },
        AdminRequest::CancelJob {
            req_id: 14,
            id: job,
        },
        AdminRequest::DeleteJob {
            req_id: 15,
            id: job,
        },
        AdminRequest::DisconnectWorker {
            req_id: 16,
            fingerprint: "ab".repeat(32),
        },
        AdminRequest::ApplySettings {
            req_id: 17,
            patch: SettingsPatch {
                job_retention_days: Some(30),
                ..SettingsPatch::default()
            },
        },
        AdminRequest::Restart { req_id: 18 },
        // The picture of a job is a customer's work, not state: administrators only.
        AdminRequest::FetchResult { req_id: 19, job },
    ];
    for command in commands {
        let action = command.action();
        let error = ask(&mut client, &command, &mut seen).unwrap_err();
        assert!(error.is_denied(), "{action}: {error:?}");
        assert!(
            error.message.contains("monitor access"),
            "{}",
            error.message
        );
    }
}

/// A monitor's request the permission table refuses is audited through the
/// real session, as `refused: <action>` with who asked, and written to the log.
#[test]
fn a_monitor_asking_for_a_picture_is_audited_as_a_refusal() {
    let fx = Fixture::start(true, false);
    let events = fx.handle.events();
    let bundle = fx.device("wall", PeerRole::Monitor);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Monitor).expect("a monitor is admitted");
    let mut seen = Vec::new();
    let request = AdminRequest::FetchResult {
        req_id: 5,
        job: JobId([3; 16]),
    };
    assert!(
        ask(&mut client, &request, &mut seen)
            .unwrap_err()
            .is_denied()
    );

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut audited = None;
    while audited.is_none() && Instant::now() < deadline {
        if let Ok(CoordinatorEvent::AdminAction {
            who,
            action,
            target,
        }) = events.recv_timeout(Duration::from_millis(200))
        {
            audited = Some((who, action, target));
        }
    }
    let (who, action, target) = audited.expect("the refusal is audited");
    assert!(who.starts_with("wall ("), "{who}");
    assert_eq!(action, "refused: fetch picture");
    assert_eq!(target, "");
}

/// An administrator session still gets the picture of a finished job, bytes and all,
/// from a coordinator that keeps jobs. (A monitor is refused: see the monitor test above.)
#[cfg(feature = "worker")]
#[test]
fn an_administrator_still_fetches_a_finished_pictures() {
    use crate::{
        jobs::unix_now,
        test_support::{scene, server::wait_for},
    };
    use pleochroma_net::messages::{JobPhase, JobSubmit, WireColorSpace};

    let _hook = crate::blocks::lock::lock(&restart::TEST_LOCK);
    restart::clear_hook();
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();

    // The own lane on, on the processor only: the coordinator opens its job store.
    let lane = SettingsPatch {
        render_enabled: Some(true),
        render_mode: Some(pleochroma_net::admin::status::RenderMode::CpuOnly),
        ..SettingsPatch::default()
    };
    assert_eq!(
        ask(
            &mut client,
            &AdminRequest::ApplySettings {
                req_id: 1,
                patch: lane
            },
            &mut seen
        ),
        Ok(AdminReply::Done)
    );
    let jobs = fx
        .handle
        .job_admin()
        .expect("the lane opened the job store");
    let store = jobs.service().store();
    let owner = "viewer-of-a-customer";
    let submitted = store
        .submit(
            owner,
            &JobSubmit {
                client_token: [7; 16],
                label: "A customer's picture".to_owned(),
                // The job gate's smallest picture (render-jobs MIN_DIM).
                scene: scene(16, 16),
                samples: 1,
                color_space: WireColorSpace::Srgb,
            },
            unix_now(),
        )
        .expect("the job is stored");
    let job = submitted.job_id;
    assert!(
        wait_for(Duration::from_secs(120), || store
            .status(owner, &job)
            .is_ok_and(|info| info.phase.is_terminal())),
        "the job ends"
    );
    let info = store.status(owner, &job).expect("the job is there");
    assert_eq!(info.phase, JobPhase::Done, "{}", info.note);
    let (_, stored) = store.result(owner, &job).expect("the stored picture");
    assert!(stored.starts_with(b"\x89PNG"));

    // The administrator gets the same bytes, in order, the last piece flagged.
    write_message(
        &mut client,
        &AdminRequest::FetchResult {
            req_id: 2,
            job: JobId(job),
        },
    )
    .unwrap();
    let mut received = Vec::new();
    loop {
        match read_push(&mut client, Duration::from_secs(10)).expect("a piece of the picture") {
            AdminPush::Response {
                req_id: 2,
                result: Ok(AdminReply::ResultChunk { data, last, .. }),
            } => {
                received.extend_from_slice(&data);
                if last {
                    break;
                }
            }
            AdminPush::Response {
                req_id: 2, result, ..
            } => panic!("the picture was refused: {result:?}"),
            _ => {}
        }
    }
    assert_eq!(received, stored);
}
