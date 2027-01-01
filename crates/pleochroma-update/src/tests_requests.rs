//! Tests of the command-line check's record and thread (the request is a closure, the clock a
//! number), of the temporary files of a save, of the HTTPS-only agent and its redirect rule, and
//! of the characters of a release tag. Loopback only; nothing leaves the machine.

use super::{
    state::{is_temporary_name, temporary_path},
    tests::{TempDir, http, json, plain_http_agent, release, serve_once, v},
    *,
};
use std::{
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// A folder of its own under the temporary folder, named after the test.
fn temp_dir(name: &str) -> TempDir {
    TempDir(std::env::temp_dir().join(format!("pleochroma-update-{name}-{}", std::process::id())))
}

/// A request that counts how often it runs and fails.
fn counting(
    calls: Arc<AtomicU32>,
) -> impl FnOnce(&str) -> Result<Release, CheckError> + Send + 'static {
    move |_| {
        calls.fetch_add(1, Ordering::SeqCst);
        Err(CheckError::Network("counted".to_owned()))
    }
}

/// The notice line for 0.7.3 seen from 0.7.2.
fn notice_0_7_3() -> String {
    format!("Pleochroma 0.7.3 is available (this is 0.7.2): {RELEASE_PAGE_PREFIX}tag/v0.7.3")
}

/// the start of a request is written to the state file before the request thread runs, so a
/// second tool started while the first request is unanswered (or after the first tool was
/// killed) starts no request; when the answer comes it is recorded and the next request is due a
/// day later.
#[test]
fn a_request_in_flight_is_on_record_so_a_second_start_asks_nothing() {
    let dir = temp_dir("in-flight");
    let path = dir.0.join("update-check.json");
    let now = 1_800_000_000_u64;
    let calls = Arc::new(AtomicU32::new(0));
    let (gate, gate_rx) = mpsc::channel::<()>();
    let first = start_cli_check_with("t", "0.7.2", Some(&path), now, move |_| {
        let _ = gate_rx.recv();
        Ok(release("0.7.3"))
    });
    assert!(first.receiver.is_some());
    let on_disk = CliCheckState::load(&path);
    assert_eq!(on_disk.last_attempt_unix, now);
    assert_eq!(on_disk.last_check_unix, 0);
    assert_eq!(on_disk.last_seen_tag, None);

    for later in [now + 1, now + ATTEMPT_RETRY_SECS - 1] {
        let second =
            start_cli_check_with("t", "0.7.2", Some(&path), later, counting(calls.clone()));
        assert!(
            second.receiver.is_none(),
            "a request is in flight at {later}"
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    gate.send(()).unwrap();
    let fresh = first
        .receiver
        .expect("a request was started")
        .recv()
        .expect("the request thread sends its answer after it saved");
    assert_eq!(fresh, Some(notice_0_7_3()));
    let done = CliCheckState::load(&path);
    assert_eq!(done.last_attempt_unix, now);
    assert_eq!(done.last_check_unix, now);
    assert_eq!(done.last_seen_tag.as_deref(), Some("v0.7.3"));

    for later in [now + ATTEMPT_RETRY_SECS, now + CHECK_INTERVAL_SECS - 1] {
        let quiet = start_cli_check_with("t", "0.7.2", Some(&path), later, counting(calls.clone()));
        assert!(quiet.receiver.is_none(), "not due at {later}");
        assert_eq!(quiet.finish(), Some(notice_0_7_3()));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let due = start_cli_check_with(
        "t",
        "0.7.2",
        Some(&path),
        now + CHECK_INTERVAL_SECS,
        counting(calls.clone()),
    );
    assert!(due.receiver.expect("due again").recv().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// a request that never came back (the tool ended first) leaves only its start on record; it
/// is tried again after `ATTEMPT_RETRY_SECS`, and a failed request counts as a check.
#[test]
fn an_unanswered_request_is_tried_again_after_an_hour() {
    let dir = temp_dir("retry");
    let path = dir.0.join("update-check.json");
    let now = 1_800_000_000_u64;
    let calls = Arc::new(AtomicU32::new(0));
    CliCheckState {
        last_attempt_unix: now,
        ..CliCheckState::default()
    }
    .save(&path)
    .unwrap();
    let killed = CliCheckState::load(&path);
    assert!(!killed.is_due(now + ATTEMPT_RETRY_SECS - 1));
    assert!(killed.is_due(now + ATTEMPT_RETRY_SECS));
    assert!(killed.is_due(now - 10), "a clock set back counts as due");

    let retry = start_cli_check_with(
        "t",
        "0.7.2",
        Some(&path),
        now + ATTEMPT_RETRY_SECS,
        counting(calls.clone()),
    );
    assert!(retry.receiver.expect("due").recv().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let after = CliCheckState::load(&path);
    assert_eq!(after.last_attempt_unix, now + ATTEMPT_RETRY_SECS);
    assert_eq!(after.last_check_unix, now + ATTEMPT_RETRY_SECS);
    assert_eq!(after.last_seen_tag, None);

    let older: CliCheckState =
        serde_json::from_str(r#"{"last_check_unix":5,"last_seen_tag":"v0.7.3"}"#).unwrap();
    assert_eq!(older.last_attempt_unix, 0);
    assert_eq!(older.attempt_id, 0);
}

/// A file with the content `x` whose last write was `age_secs` ago.
fn aged_file(path: &Path, age_secs: u64) {
    std::fs::write(path, "x").unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(age_secs))
        .unwrap();
}

/// a temporary file a killed tool left next to the state file is removed by the next due
/// check once it is a minute old; a fresh temporary file (another tool saving right now) and
/// every other file stay.
#[test]
fn stale_temporary_files_of_a_killed_run_are_removed_and_fresh_ones_kept() {
    let dir = temp_dir("stale");
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("update-check.json");
    let stale = dir.0.join("update-check.4242.0.tmp");
    let fresh = dir.0.join("update-check.4243.7.tmp");
    let others = [
        dir.0.join("notes.tmp"),
        dir.0.join("update-check.backup.tmp"),
        dir.0.join("update-check.4242.tmp"),
    ];
    aged_file(&stale, 120);
    std::fs::write(&fresh, "x").unwrap();
    for other in &others {
        aged_file(other, 120);
    }
    CliCheckState {
        last_check_unix: 5,
        last_seen_tag: Some("v0.7.3".to_owned()),
        ..CliCheckState::default()
    }
    .save(&path)
    .unwrap();

    // The function.
    remove_stale_temporaries(&path, SystemTime::now());
    assert!(!stale.exists());
    assert!(fresh.exists());
    for other in &others {
        assert!(other.exists(), "{other:?}");
    }
    assert_eq!(
        CliCheckState::load(&path).last_seen_tag.as_deref(),
        Some("v0.7.3")
    );

    // The name rule.
    assert!(is_temporary_name("update-check.4242.0.tmp", "update-check"));
    for name in [
        "update-check.json",
        "update-check.tmp",
        "update-check.4242.tmp",
        "update-check.a.0.tmp",
        "update-check.4242.0.tmp.bak",
        "other.4242.0.tmp",
        "update-check..0.tmp",
    ] {
        assert!(!is_temporary_name(name, "update-check"), "{name}");
    }

    // The wiring: a due start cleans up, a start that is not due does not list the folder.
    aged_file(&stale, 120);
    let now = 1_800_000_000;
    let check = start_cli_check_with("t", "0.7.2", Some(&path), now, |_| {
        Err(CheckError::Network("x".to_owned()))
    });
    assert!(check.receiver.expect("due").recv().is_err());
    assert!(!stale.exists());
    assert!(fresh.exists());
    aged_file(&stale, 120);
    let quiet = start_cli_check_with("t", "0.7.2", Some(&path), now, |_| {
        Err(CheckError::Network("x".to_owned()))
    });
    assert!(quiet.receiver.is_none(), "the attempt was just made");
    assert!(
        stale.exists(),
        "the folder is listed only when a request is due"
    );

    // The name `save` writes matches the rule the clean-up uses.
    let written = temporary_path(&path);
    let name = written.file_name().and_then(|name| name.to_str()).unwrap();
    assert!(is_temporary_name(name, "update-check"), "{name}");
}

/// The notices a `report_when_known` call hands to its closure.
fn told_by(check: CliCheck) -> mpsc::Receiver<String> {
    let (told, told_rx) = mpsc::channel::<String>();
    check.report_when_known(move |line| {
        let _ = told.send(line);
    });
    told_rx
}

/// `report_when_known` reports the remembered notice at once when no request is in flight;
/// with one in flight it returns at once and reports the fresh answer, nothing for up to date,
/// and the remembered notice after a failed request.
#[test]
fn a_running_program_is_told_the_notice_once_without_waiting() {
    let remembered = || Some("old".to_owned());
    // No request in flight: reported on the calling thread, before the call returned.
    let told = told_by(CliCheck {
        cached: remembered(),
        receiver: None,
    });
    assert_eq!(told.try_recv(), Ok("old".to_owned()));
    let told = told_by(CliCheck {
        cached: None,
        receiver: None,
    });
    assert!(told.recv().is_err(), "nothing to report");

    // A request in flight: the answer is sent only after the call returned, so a call that
    // waited for it would never return.
    let in_flight = || {
        let (sender, receiver) = mpsc::channel::<Option<String>>();
        let check = CliCheck {
            cached: remembered(),
            receiver: Some(receiver),
        };
        (sender, check)
    };
    let (sender, check) = in_flight();
    let told = told_by(check);
    sender.send(Some("fresh".to_owned())).unwrap();
    assert_eq!(told.recv(), Ok("fresh".to_owned()));
    let (sender, check) = in_flight();
    let told = told_by(check);
    sender.send(None).unwrap();
    assert!(told.recv().is_err(), "up to date reports nothing");
    let (sender, check) = in_flight();
    let told = told_by(check);
    drop(sender);
    assert_eq!(told.recv(), Ok("old".to_owned()));
}

/// the agent `fetch_latest` uses refuses a plain-HTTP address, and refuses it before any
/// connection is made.
#[test]
fn the_production_agent_refuses_plain_http_before_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let result = fetch_with(&production_agent("test/0", Duration::from_secs(5)), &url);
    assert!(matches!(result, Err(CheckError::Network(_))), "{result:?}");
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the agent connected to a plain-HTTP address"
    );
    assert!(LATEST_RELEASE_URL.starts_with("https://"));
}

/// an answer that was reached through a redirect to a plain-HTTP address is refused,
/// whatever the HTTP library does with the redirect.
#[test]
fn a_redirect_to_plain_http_is_refused() {
    let good = json("v9.9.9", "", false, false);
    let target = serve_once(http("200 OK", "", good.as_bytes()));
    let first = serve_once(http("302 Found", &format!("Location: {target}\r\n"), b""));
    let result = fetch_with(&plain_http_agent(Duration::from_secs(5)), &first);
    assert_eq!(
        result,
        Err(CheckError::BadResponse(
            "redirected to an address that is not HTTPS".to_owned()
        ))
    );
    // Control: an answer without a redirect is accepted through the same agent.
    let plain = json("v0.7.3", "", false, false);
    let answer = serve_once(http("200 OK", "", plain.as_bytes()));
    assert_eq!(
        fetch_with(&plain_http_agent(Duration::from_secs(5)), &answer),
        Ok(release("0.7.3"))
    );
}

/// the rule of the redirect chain: every address after the first must be HTTPS.
#[test]
fn only_https_redirect_targets_pass() {
    let uri = |text: &str| text.parse::<ureq::http::Uri>().unwrap();
    assert!(all_targets_are_https(&[]));
    assert!(all_targets_are_https(&[uri("https://a/")]));
    assert!(all_targets_are_https(&[
        uri("http://127.0.0.1/"),
        uri("https://b/")
    ]));
    assert!(!all_targets_are_https(&[
        uri("https://a/"),
        uri("http://b/")
    ]));
    assert!(!all_targets_are_https(&[
        uri("https://a/"),
        uri("https://b/"),
        uri("http://c/")
    ]));
    assert!(!all_targets_are_https(&[
        uri("https://a/"),
        uri("/relative")
    ]));
}

/// a tag with a path, a query, a fragment, white space or a control character inside is not a
/// release tag: it gives no release from the answer and no notice from the remembered record, so
/// it never reaches the link or the terminal; every accepted tag consists of ASCII letters,
/// digits, '.', '-' and '+'.
#[test]
fn a_tag_that_would_change_the_link_is_refused() {
    for tag in [
        "v0.7.3/../../evil",
        "v0.7.3/x",
        "v0.7.3?download=1",
        "v0.7.3#frag",
        "v0.7.3 rc1",
        "v0.7.3\tx",
        "v0.7.3\u{1b}[2J",
        "v0.7.3\r\nSet-Cookie: a",
        "v0.7.3%2F..",
        "v0.7.3@host",
        "v0.7.3:8080",
        "https://example.com/v0.7.3",
        "v0.7.3+build/1",
        "vv0.7.3",
        "v 0.7.3",
    ] {
        let body =
            serde_json::json!({"tag_name": tag, "draft": false, "prerelease": false}).to_string();
        assert!(
            matches!(parse_release(&body), Err(CheckError::BadResponse(_))),
            "{tag:?} gave a release"
        );
        let record = CliCheckState {
            last_seen_tag: Some(tag.to_owned()),
            ..CliCheckState::default()
        };
        assert_eq!(record.cached_release(&v("0.0.1")), None, "{tag:?}");
    }
    for tag in [
        "v0.7.3",
        "V0.7.3",
        "0.7.3",
        " v0.7.3 ",
        "v1.0.0+build.5",
        "v1.0.0-rc.1",
    ] {
        let accepted = release_from_tag(tag).expect("a release tag");
        assert_eq!(
            accepted.url,
            format!("{RELEASE_PAGE_PREFIX}tag/{}", accepted.tag)
        );
        assert!(
            accepted
                .tag
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')),
            "{tag:?}"
        );
        assert!(accepted.url.starts_with(RELEASE_PAGE_PREFIX));
        assert_eq!(
            accepted.url[RELEASE_PAGE_PREFIX.len()..]
                .matches('/')
                .count(),
            1
        );
        let line = notice_line(&accepted, "0.0.1");
        assert!(!line.chars().any(char::is_control), "{line:?}");
    }
}
