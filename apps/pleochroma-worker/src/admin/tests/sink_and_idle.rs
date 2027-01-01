//! The settings sink of a coordinator: the
//! saved path, a monitor and the log, the idle close.

use super::{Fixture, admit, ask};
use crate::{
    admin::{
        SessionIo, restart,
        session::{NO_SETTINGS_FILE, serve_quiet_since},
    },
    serve::SettingsSink,
    settings,
    test_support::{TempDir, wait_for},
};
use pleochroma_net::{
    admin::{
        protocol::{AdminPush, AdminReply, AdminRequest},
        status::{LogLevel, SettingsPatch},
    },
    framing::IDLE_READ_TIMEOUT,
    messages::PeerRole,
};
use std::{
    io::{self, Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tracing_subscriber::layer::SubscriberExt;

fn rename_patch(name: &str) -> SettingsPatch {
    SettingsPatch {
        display_name: Some(name.to_owned()),
        ..SettingsPatch::default()
    }
}

/// With a store loaded in the process, a coordinator that is headless (its own sink says so)
/// still refuses what only a saved coordinator can take, and writes nothing: neither its start
/// (the import of the certificate's names) nor the session. Fails when the session or the start
/// asks the process (`settings_file()`) instead of the coordinator's own sink.
#[test]
fn a_headless_coordinator_stays_headless_while_the_process_has_a_store() {
    let _lock = crate::blocks::lock::lock(&restart::TEST_LOCK);
    let dir = TempDir::new("admin-headless-with-store");
    let file = dir.join("coordinator.toml");
    let _store = settings::init_for_test(file.clone());
    let fx = Fixture::start(true, false);
    assert_eq!(fx.handle.settings_sink(), SettingsSink::LiveOnly);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();
    let answer = ask(
        &mut client,
        &AdminRequest::ApplySettings {
            req_id: 1,
            patch: rename_patch("Renamed by ops"),
        },
        &mut seen,
    );
    let Err(error) = answer else {
        panic!("a headless coordinator must refuse a display name: {answer:?}");
    };
    assert_eq!(error.message, NO_SETTINGS_FILE);
    assert!(!file.exists(), "nothing was saved");
}

/// A saved coordinator validates and saves the patch through the store and announces it once,
/// with the summary of that change. Fails when the session announces on its own as well (two
/// events), saves nothing, or announces another change's summary.
#[test]
fn a_saved_coordinator_saves_a_remote_patch_and_announces_it_once() {
    let _lock = crate::blocks::lock::lock(&restart::TEST_LOCK);
    let dir = TempDir::new("admin-saved");
    let file = dir.join("coordinator.toml");
    let _store = settings::init_for_test(file.clone());
    let announced = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&announced);
    settings::set_change_hook(move |_, summary| {
        crate::blocks::lock::lock(&log).push(summary.to_owned());
    });

    let fx = Fixture::start(true, false);
    fx.handle.use_settings_sink(SettingsSink::Saved);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();
    let answer = ask(
        &mut client,
        &AdminRequest::ApplySettings {
            req_id: 1,
            patch: rename_patch("Renamed by ops"),
        },
        &mut seen,
    );
    // The same value again changes nothing and so announces nothing.
    let unchanged = ask(
        &mut client,
        &AdminRequest::ApplySettings {
            req_id: 2,
            patch: rename_patch("Renamed by ops"),
        },
        &mut seen,
    );
    assert_eq!(unchanged, Ok(AdminReply::Done));
    settings::set_change_hook(|_, _| {});
    assert_eq!(answer, Ok(AdminReply::Done));
    let saved = std::fs::read_to_string(&file).expect("the settings file was written");
    assert!(saved.contains("Renamed by ops"), "{saved}");
    let summaries = crate::blocks::lock::lock(&announced).clone();
    assert_eq!(summaries.len(), 1, "{summaries:?}");
    assert_ne!(summaries[0], "");
}

/// A monitor that subscribes with a log level gets no log line, however many are logged: a log
/// line can hold a local path. Fails when the monitor's level is passed on to the hub.
#[test]
fn a_monitor_that_asks_for_the_log_never_gets_a_line() {
    const MARKER: &str = "s4l-monitor-sees-no-log";
    let fx = Fixture::start(true, false);
    let bundle = fx.device("wall", PeerRole::Monitor);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Monitor).expect("a monitor is admitted");
    let mut seen = Vec::new();
    let subscribed = ask(
        &mut client,
        &AdminRequest::Subscribe {
            req_id: 1,
            status_ms: 1000,
            level: Some(LogLevel::Info),
            after: None,
        },
        &mut seen,
    );
    assert_eq!(subscribed, Ok(AdminReply::Done));
    let ring_only = tracing_subscriber::registry().with(crate::settings::log::ring_layer());
    tracing::subscriber::with_default(ring_only, || tracing::info!("{MARKER}"));
    // Two round trips: the session pumps its pushes between them, so a line it meant to send
    // has arrived before the second answer.
    for req_id in [2, 3] {
        assert!(matches!(
            ask(&mut client, &AdminRequest::Status { req_id }, &mut seen),
            Ok(AdminReply::Status(_))
        ));
    }
    assert!(
        !seen.iter().any(|push| matches!(push, AdminPush::Log(_))),
        "a monitor was sent log lines: {seen:?}"
    );
}

/// A `Restart` request through a real session: refused in plain words while nobody owns the
/// coordinator, and with an owner it is answered `Done` and the owner's restart runs once.
/// Fails when the session does not go through `restart::schedule` (no run, or a run before the
/// answer).
#[test]
fn a_restart_request_is_answered_and_then_runs_the_owners_restart() {
    let _lock = crate::blocks::lock::lock(&restart::TEST_LOCK);
    restart::clear_hook();
    let fx = Fixture::start(true, false);
    let bundle = fx.device("ops", PeerRole::Admin);
    let mut client = admit(fx.addr(), &bundle, PeerRole::Admin).expect("an admin is admitted");
    let mut seen = Vec::new();

    let refused = ask(&mut client, &AdminRequest::Restart { req_id: 1 }, &mut seen);
    let Err(error) = refused else {
        panic!("a coordinator without an owner must refuse: {refused:?}");
    };
    assert_eq!(error.message, restart::NO_OWNER);

    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    restart::set_hook(move || {
        let flag = Arc::clone(&flag);
        Ok(Box::new(move || flag.store(true, Ordering::SeqCst)))
    });
    let answer = ask(&mut client, &AdminRequest::Restart { req_id: 2 }, &mut seen);
    assert_eq!(answer, Ok(AdminReply::Done));
    assert!(
        wait_for(Duration::from_secs(10), || ran.load(Ordering::SeqCst)),
        "the owner's restart ran"
    );
    restart::clear_hook();
}

/// A stream that is always quiet: every read times out.
struct Quiet;

impl Read for Quiet {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for Quiet {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SessionIo for Quiet {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

/// An unsubscribed session that has sent nothing for the idle limit is closed, cleanly. The
/// quiet time is given to the session as a past instant, so the test does not wait for it. Fails
/// when the idle rule is removed (the session then never ends: the test says so after ten
/// seconds instead of hanging).
#[test]
fn an_unsubscribed_session_that_was_quiet_for_the_idle_limit_is_closed() {
    let fx = Fixture::start(true, false);
    let core = Arc::clone(fx.handle.core());
    let ended = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ended);
    let quiet_since = Instant::now()
        .checked_sub(IDLE_READ_TIMEOUT + Duration::from_secs(1))
        .expect("the clock is older than the idle limit");
    let _session = crate::blocks::thread_start::spawn_named("idle-close-test", move || {
        let result = serve_quiet_since(&mut Quiet, &core, quiet_since);
        flag.store(true, Ordering::SeqCst);
        result
    })
    .expect("the session thread starts");
    assert!(
        wait_for(Duration::from_secs(10), || ended.load(Ordering::SeqCst)),
        "the idle session was not closed"
    );
}
