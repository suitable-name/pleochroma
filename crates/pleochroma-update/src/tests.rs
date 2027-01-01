//! Tests of the version rules, the release parsing and the HTTP answers (against a local server
//! on the loopback address; nothing leaves the machine).

use super::{state::temporary_path, *};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::Instant,
};

/// A folder removed when it goes out of scope, so a failing test leaves nothing behind.
pub struct TempDir(pub PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A one-answer HTTP server on the loopback address: it reads one request up to its blank line,
/// writes `response` and closes. Returns the URL to ask.
pub fn serve_once(response: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::Builder::new()
        .name("serve-once".to_owned())
        .spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut seen = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => seen.extend_from_slice(&chunk[..count]),
                    }
                }
                // The client may have given up already (an oversize body); nothing to do then.
                let _ = stream.write_all(&response);
            }
        })
        .expect("the test server thread starts");
    format!("http://{address}/")
}

/// An HTTP/1.1 answer with `status` (`"404 Not Found"`), the header lines `headers` (each ending
/// in `\r\n`) and `body`.
pub fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut answer = format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(body);
    answer
}

/// The agent of the HTTP tests: the production settings, except that the first hop may be plain
/// HTTP (the tests ask a local server, which has no TLS).
pub fn plain_http_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::from(agent_settings("test/0", timeout).https_only(false).build())
}

fn ask(response: Vec<u8>) -> Result<Release, CheckError> {
    fetch_with(
        &plain_http_agent(Duration::from_secs(5)),
        &serve_once(response),
    )
}

pub fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

pub fn release(version: &str) -> Release {
    Release {
        version: v(version),
        tag: format!("v{version}"),
        url: format!("{RELEASE_PAGE_PREFIX}tag/v{version}"),
    }
}

pub fn json(tag: &str, url: &str, draft: bool, prerelease: bool) -> String {
    format!(
        r#"{{"tag_name":"{tag}","html_url":"{url}","draft":{draft},"prerelease":{prerelease},
        "name":"Pleochroma","assets":[]}}"#
    )
}

#[test]
fn tags_with_and_without_the_v_prefix_parse() {
    assert_eq!(parse_version("v0.7.3"), Some(v("0.7.3")));
    assert_eq!(parse_version("V1.0.0"), Some(v("1.0.0")));
    assert_eq!(parse_version(" 0.7.2 "), Some(v("0.7.2")));
    assert_eq!(parse_version("v0.8.0-rc.1"), Some(v("0.8.0-rc.1")));
    for bad in ["", "v", "latest", "v0.7", "release-0.7.3", "vv0.7.3"] {
        assert_eq!(parse_version(bad), None, "{bad}");
    }
}

#[test]
fn only_a_newer_final_release_is_offered() {
    let current = v("0.7.2");
    assert_eq!(newer(&current, release("0.7.3")), Some(release("0.7.3")));
    assert_eq!(newer(&current, release("1.0.0")), Some(release("1.0.0")));
    assert_eq!(newer(&current, release("0.7.2")), None);
    assert_eq!(newer(&current, release("0.7.1")), None);
    // 0.10 is newer than 0.9 (numeric, not text, comparison).
    assert_eq!(
        newer(&v("0.9.0"), release("0.10.0")),
        Some(release("0.10.0"))
    );
    assert_eq!(newer(&v("0.10.0"), release("0.9.0")), None);
    assert_eq!(newer(&v("0.10.0"), release("0.10.0")), None);
    // A pre-release tag is never offered, a running pre-release gets the final release.
    assert_eq!(newer(&current, release("0.8.0-rc.1")), None);
    assert!(newer(&v("0.8.0-rc.1"), release("0.8.0")).is_some());
}

/// the release link is built locally from the tag, so a hostile `html_url` (here with a
/// terminal escape on another host) never reaches the notice; the other fields are checked too.
#[test]
fn the_release_json_is_read_and_checked() {
    let url = format!("{RELEASE_PAGE_PREFIX}tag/v0.7.3");
    let parsed = parse_release(&json("v0.7.3", &url, false, false)).unwrap();
    assert_eq!(parsed, release("0.7.3"));

    assert!(matches!(
        parse_release(&json("v0.7.3", &url, true, false)),
        Err(CheckError::BadResponse(_))
    ));
    assert!(matches!(
        parse_release(&json("v0.7.3", &url, false, true)),
        Err(CheckError::BadResponse(_))
    ));
    assert!(matches!(
        parse_release(&json("nightly", &url, false, false)),
        Err(CheckError::BadResponse(_))
    ));
    // The link is opened in a browser: it is built from the tag, whatever the answer says.
    let hostile = parse_release(&json(
        "v0.7.3",
        "https://example.com/\\u001b[2J",
        false,
        false,
    ));
    assert_eq!(hostile.unwrap(), release("0.7.3"));
    // The tag is trimmed once, for the record and for the link.
    let padded = parse_release(&json(" v0.7.3 ", &url, false, false)).unwrap();
    assert_eq!(padded, release("0.7.3"));
    assert!(matches!(
        parse_release("not json"),
        Err(CheckError::BadResponse(_))
    ));
}

/// a `html_url` that starts with the approved prefix and goes on with a hostile
/// tail is not used: the link is built from the tag. Fails when the answer's address is taken
/// over for a matching prefix.
#[test]
fn a_trusted_prefix_gives_the_answers_url_no_authority() {
    let prefix = "https://github.com/suitable-name/pleochroma/releases/";
    let hostile = format!("{prefix}download/evil/setup.exe#frag\u{1b}[2J");
    let body = serde_json::json!({"tag_name": "v0.7.3", "html_url": hostile}).to_string();
    // The fixture is what it claims to be.
    let decoded: serde_json::Value = serde_json::from_str(&body).unwrap();
    let sent = decoded["html_url"].as_str().unwrap();
    assert!(sent.starts_with(prefix));
    assert_eq!(
        &sent[prefix.len()..],
        "download/evil/setup.exe#frag\u{1b}[2J"
    );

    let release = ask(http("200 OK", "", body.as_bytes())).unwrap();
    let canonical = "https://github.com/suitable-name/pleochroma/releases/tag/v0.7.3";
    assert_eq!(release.url, canonical);
    let offered = newer(&v("0.7.2"), release).expect("0.7.3 is newer");
    assert_eq!(
        notice_line(&offered, "0.7.2"),
        format!("Pleochroma 0.7.3 is available (this is 0.7.2): {canonical}")
    );

    // Controls: no address in the answer, and an address that names another tag.
    for body in [
        serde_json::json!({"tag_name": "v0.7.3"}),
        serde_json::json!({"tag_name": "v0.7.3", "html_url": canonical}),
    ] {
        assert_eq!(parse_release(&body.to_string()).unwrap().url, canonical);
    }
    let other = serde_json::json!({"tag_name": "v0.8.1", "html_url": canonical});
    assert_eq!(
        parse_release(&other.to_string()).unwrap().url,
        "https://github.com/suitable-name/pleochroma/releases/tag/v0.8.1"
    );
}

#[test]
fn build_metadata_is_ignored_when_versions_are_compared() {
    let with_build = Release {
        version: v("0.10.1+hotfix"),
        tag: "v0.10.1+hotfix".to_owned(),
        url: String::new(),
    };
    assert_eq!(newer(&v("0.10.1"), with_build.clone()), None);
    assert!(newer(&v("0.10.0"), with_build.clone()).is_some());
    assert_eq!(newer(&v("0.10.1+other"), release("0.10.1")), None);
    let prefs = UpdatePreferences {
        enabled: Some(true),
        skipped_version: Some("0.10.1".to_owned()),
        ..UpdatePreferences::default()
    };
    assert!(!prefs.should_notify(&with_build));
}

#[test]
fn an_unparseable_own_version_has_its_own_error() {
    assert_eq!(
        check("app", "not-a-version", CLI_TIMEOUT),
        Err(CheckError::OwnVersion("not-a-version".to_owned()))
    );
}

#[test]
fn only_a_real_rate_limit_is_reported_as_one() {
    assert_eq!(classify_status(404, None, false), CheckError::NoRelease);
    assert_eq!(classify_status(429, None, false), CheckError::RateLimited);
    assert_eq!(
        classify_status(403, Some("0"), false),
        CheckError::RateLimited
    );
    assert_eq!(classify_status(403, None, true), CheckError::RateLimited);
    assert!(matches!(
        classify_status(403, Some("57"), false),
        CheckError::BadResponse(_)
    ));
    assert!(matches!(
        classify_status(403, None, false),
        CheckError::BadResponse(_)
    ));
    assert!(matches!(
        classify_status(500, None, false),
        CheckError::BadResponse(_)
    ));
}

/// a command-line tool asks at most once a day and otherwise answers from the cached tag,
/// so most runs make no request; a tampered cached tag gives no notice.
#[test]
fn a_command_line_tool_prints_from_the_cache_and_asks_once_a_day() {
    let now = 1_800_000_000;
    let mut state = CliCheckState::default();
    assert!(state.is_due(now), "never asked");
    assert_eq!(state.cached_release(&v("0.7.2")), None);

    state.last_check_unix = now - 60;
    state.last_seen_tag = Some("v0.7.3".to_owned());
    assert!(!state.is_due(now), "asked a minute ago");
    assert_eq!(state.cached_release(&v("0.7.2")), Some(release("0.7.3")));
    assert_eq!(state.cached_release(&v("0.7.3")), None);
    state.last_check_unix = now - CHECK_INTERVAL_SECS;
    assert!(state.is_due(now));
    state.last_check_unix = now + 3600;
    assert!(state.is_due(now), "a clock set back counts as due");

    // A tampered tag gives no notice.
    state.last_seen_tag = Some("v9.9.9\u{1b}[2J".to_owned());
    assert_eq!(state.cached_release(&v("0.7.2")), None);
}

#[test]
fn the_state_file_round_trips_and_a_missing_one_is_empty() {
    let dir = TempDir(
        std::env::temp_dir().join(format!("pleochroma-update-test-{}", std::process::id())),
    );
    let path = dir.0.join("update-check.json");
    assert_eq!(CliCheckState::load(&path), CliCheckState::default());
    let state = CliCheckState {
        last_check_unix: 1_800_000_000,
        last_attempt_unix: 1_799_999_000,
        attempt_id: 3,
        last_seen_tag: Some("v0.7.3".to_owned()),
    };
    state.save(&path).unwrap();
    assert_eq!(CliCheckState::load(&path), state);
}

/// Two saves of the record never share a temporary file name (so two tools saving at
/// once cannot write the same file), and the file stays in the record's folder for an atomic
/// rename.
#[test]
fn two_saves_use_distinct_temporary_files_in_the_records_folder() {
    let path = Path::new("state-dir").join("update-check.json");
    let first = temporary_path(&path);
    let second = temporary_path(&path);
    assert_ne!(first, second);
    for temporary in [&first, &second] {
        assert_eq!(temporary.parent(), path.parent());
        assert_ne!(temporary, &path);
        assert_eq!(temporary.extension().and_then(|e| e.to_str()), Some("tmp"));
    }
}

/// with a fresh state file the command-line check starts no request and answers from the
/// cache.
#[test]
fn a_fresh_state_file_makes_the_cli_check_answer_from_the_cache_without_a_request() {
    let dir = TempDir(
        std::env::temp_dir().join(format!("pleochroma-update-cache-{}", std::process::id())),
    );
    let path = dir.0.join("update-check.json");
    CliCheckState {
        last_check_unix: now_unix(),
        last_seen_tag: Some("v0.7.3".to_owned()),
        ..CliCheckState::default()
    }
    .save(&path)
    .unwrap();
    let check = start_cli_check("pleochroma-cli", "0.7.2", Some(&path));
    assert!(check.receiver.is_none(), "not due: no request is started");
    assert_eq!(
        check.finish(),
        Some(format!(
            "Pleochroma 0.7.3 is available (this is 0.7.2): {RELEASE_PAGE_PREFIX}tag/v0.7.3"
        ))
    );
    let up_to_date = start_cli_check("pleochroma-cli", "0.7.3", Some(&path));
    assert_eq!(up_to_date.finish(), None);
    assert_eq!(start_cli_check("x", "0.7.2", None).finish(), None);
}

#[test]
fn the_remembered_notice_is_readable_at_start_without_a_request() {
    let dir = TempDir(
        std::env::temp_dir().join(format!("pleochroma-update-start-{}", std::process::id())),
    );
    let path = dir.0.join("update-check.json");
    CliCheckState {
        last_check_unix: now_unix(),
        last_seen_tag: Some("v0.7.3".to_owned()),
        ..CliCheckState::default()
    }
    .save(&path)
    .unwrap();
    let check = start_cli_check("pleochroma-cli", "0.7.2", Some(&path));
    assert!(check.receiver.is_none(), "not due: no request is started");
    assert_eq!(
        check.remembered_notice(),
        Some(
            format!(
                "Pleochroma 0.7.3 is available (this is 0.7.2): {RELEASE_PAGE_PREFIX}tag/v0.7.3"
            )
            .as_str()
        )
    );
    let up_to_date = start_cli_check("pleochroma-cli", "0.7.3", Some(&path));
    assert_eq!(up_to_date.remembered_notice(), None);
}

#[test]
fn consent_and_the_daily_interval_gate_the_automatic_check() {
    let now = 1_800_000_000;
    let mut prefs = UpdatePreferences::default();
    assert!(prefs.needs_consent());
    assert!(!prefs.is_due(now), "never before the user said yes");

    prefs.enabled = Some(false);
    assert!(!prefs.needs_consent());
    assert!(!prefs.is_due(now));

    prefs.enabled = Some(true);
    assert!(prefs.is_due(now), "never checked");
    prefs.last_check_unix = now - CHECK_INTERVAL_SECS + 1;
    assert!(!prefs.is_due(now));
    prefs.last_check_unix = now - CHECK_INTERVAL_SECS;
    assert!(prefs.is_due(now));
    prefs.last_check_unix = now + 3600;
    assert!(prefs.is_due(now), "a clock set back counts as due");
}

#[test]
fn a_skipped_version_is_not_announced_again() {
    let mut prefs = UpdatePreferences {
        enabled: Some(true),
        ..UpdatePreferences::default()
    };
    assert!(prefs.should_notify(&release("0.7.3")));
    prefs.skipped_version = Some("0.7.3".to_owned());
    assert!(!prefs.should_notify(&release("0.7.3")));
    assert!(prefs.should_notify(&release("0.7.4")));
    prefs.skipped_version = Some("garbage".to_owned());
    assert!(prefs.should_notify(&release("0.7.3")));
}

#[test]
fn preferences_load_tolerantly_from_older_settings() {
    let prefs: UpdatePreferences = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs, UpdatePreferences::default());
    let prefs: UpdatePreferences = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
    assert_eq!(prefs.enabled, Some(true));
}

#[test]
fn the_notice_line_names_both_versions_and_the_page() {
    assert_eq!(
        notice_line(&release("0.7.3"), "0.7.2"),
        format!("Pleochroma 0.7.3 is available (this is 0.7.2): {RELEASE_PAGE_PREFIX}tag/v0.7.3")
    );
}

#[test]
fn the_notice_line_is_the_sentence_and_the_page() {
    let sentence = notice_sentence(&release("0.7.3"), "0.7.2");
    assert_eq!(sentence, "Pleochroma 0.7.3 is available (this is 0.7.2)");
    assert_eq!(
        notice_line(&release("0.7.3"), "0.7.2"),
        format!("{sentence}: {RELEASE_PAGE_PREFIX}tag/v0.7.3")
    );
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn a_command_line_tool_checks_by_default() {
    let mut args = words(&["info", "a.psdd", "--json"]);
    assert!(take_update_check(&mut args, None));
    assert_eq!(args, words(&["info", "a.psdd", "--json"]));
}

#[test]
fn the_flag_anywhere_skips_the_check_and_is_removed_before_parsing() {
    for list in [
        &["--no-update-check", "info", "a.psdd"][..],
        &["info", "--no-update-check", "a.psdd"][..],
        &["info", "a.psdd", "--no-update-check", "--no-update-check"][..],
    ] {
        let mut args = words(list);
        assert!(!take_update_check(&mut args, None), "{list:?}");
        assert_eq!(args, words(&["info", "a.psdd"]), "{list:?}");
    }
}

#[test]
fn the_environment_variable_skips_the_check_whatever_its_value() {
    for value in ["1", "0", ""] {
        let mut args = words(&["info", "a.psdd"]);
        assert!(
            !take_update_check(&mut args, Some(std::ffi::OsStr::new(value))),
            "{value:?}"
        );
        assert_eq!(args, words(&["info", "a.psdd"]));
    }
}

#[test]
fn the_constants_agree() {
    assert_eq!(
        LATEST_RELEASE_URL,
        format!("https://api.github.com/repos/{REPOSITORY}/releases/latest")
    );
    assert_eq!(
        RELEASE_PAGE_PREFIX,
        format!("https://github.com/{REPOSITORY}/releases/")
    );
    assert!(CLI_TIMEOUT < GUI_TIMEOUT);
}

#[test]
fn a_release_json_without_a_tag_is_a_bad_response() {
    assert!(matches!(
        parse_release(r#"{"draft":false}"#),
        Err(CheckError::BadResponse(_))
    ));
}

/// The answer of this run's request wins over the cached notice, even when it says "up to date";
/// without an answer the cached notice stays.
#[test]
fn a_fresh_answer_overrides_the_cached_notice() {
    let (sender, receiver) = mpsc::channel();
    sender.send(Some("fresh".to_owned())).unwrap();
    let fresh = CliCheck {
        cached: Some("old".to_owned()),
        receiver: Some(receiver),
    };
    assert_eq!(fresh.finish(), Some("fresh".to_owned()));

    let (sender, receiver) = mpsc::channel();
    sender.send(None).unwrap();
    let up_to_date = CliCheck {
        cached: Some("old".to_owned()),
        receiver: Some(receiver),
    };
    assert_eq!(up_to_date.finish(), None);

    let (_sender, receiver) = mpsc::channel::<Option<String>>();
    let silent = CliCheck {
        cached: Some("old".to_owned()),
        receiver: Some(receiver),
    };
    assert_eq!(silent.finish(), Some("old".to_owned()));
}

/// `finish` never waits for the request: a fake transport on its own thread holds the request
/// unanswered (it blocks on a gate the test opens only after `finish` returned), and `finish`
/// still returns at once with the remembered notice, or nothing when there is none. Were
/// `finish` to wait for the answer, this test would never end.
#[test]
fn finish_returns_at_once_while_the_request_is_unanswered() {
    for cached in [Some("old".to_owned()), None] {
        let (sender, receiver) = mpsc::channel();
        let (gate, gate_rx) = mpsc::channel::<()>();
        let transport = std::thread::Builder::new()
            .name("silent-transport".to_owned())
            .spawn(move || {
                // The request is in flight until the test opens the gate.
                let _ = gate_rx.recv();
                let _ = sender.send(Some("late".to_owned()));
            })
            .expect("the fake transport thread starts");
        let check = CliCheck {
            cached: cached.clone(),
            receiver: Some(receiver),
        };
        assert_eq!(check.remembered_notice(), cached.as_deref());
        assert_eq!(check.finish(), cached);
        gate.send(()).unwrap();
        transport.join().unwrap();
    }
}

#[test]
fn http_statuses_become_the_check_errors() {
    assert_eq!(
        ask(http("429 Too Many Requests", "", b"")),
        Err(CheckError::RateLimited)
    );
    assert_eq!(
        ask(http("403 Forbidden", "x-ratelimit-remaining: 0\r\n", b"")),
        Err(CheckError::RateLimited)
    );
    assert_eq!(
        ask(http("403 Forbidden", "retry-after: 60\r\n", b"")),
        Err(CheckError::RateLimited)
    );
    assert_eq!(
        ask(http("404 Not Found", "", b"")),
        Err(CheckError::NoRelease)
    );
    assert_eq!(
        ask(http("500 Internal Server Error", "", b"")),
        Err(CheckError::BadResponse("HTTP status 500".to_owned()))
    );
}

#[test]
fn an_oversize_or_non_text_answer_is_a_bad_response() {
    let oversize = vec![b' '; usize::try_from(MAX_BODY_BYTES).unwrap() + 1];
    assert_eq!(
        ask(http("200 OK", "", &oversize)),
        Err(CheckError::BadResponse(
            "the answer is too large".to_owned()
        ))
    );
    assert!(matches!(
        ask(http("200 OK", "", &[0xFF, 0xFE])),
        Err(CheckError::BadResponse(_))
    ));
}

#[test]
fn a_good_answer_is_read_as_a_release() {
    let url = format!("{RELEASE_PAGE_PREFIX}tag/v0.7.3");
    let body = json("v0.7.3", &url, false, false);
    assert_eq!(
        ask(http("200 OK", "", body.as_bytes())),
        Ok(release("0.7.3"))
    );
}

/// a 403 without the rate-limit headers (a refused agent, abuse rules) is a bad response,
/// not "request limit used up"; a body that is not UTF-8 is not a network failure.
#[test]
fn a_plain_403_and_a_non_utf8_body_are_not_rate_limit_or_network_errors() {
    assert!(matches!(
        ask(http("403 Forbidden", "x-ratelimit-remaining: 57\r\n", b"")),
        Err(CheckError::BadResponse(_))
    ));
    assert_eq!(
        ask(http("200 OK", "", &[0xFF, 0xFE])),
        Err(CheckError::BadResponse(
            "the answer is not UTF-8 text".to_owned()
        ))
    );
}

/// a skipped `0.7.3` also covers the release `0.7.3+b1`.
#[test]
fn a_skipped_version_covers_its_build_metadata() {
    let prefs = UpdatePreferences {
        enabled: Some(true),
        skipped_version: Some("0.7.3".to_owned()),
        ..UpdatePreferences::default()
    };
    let with_build = parse_release(&json("v0.7.3+b1", "", false, false)).unwrap();
    assert!(!prefs.should_notify(&with_build));
}

/// A valid release answer of exactly `length` bytes: white space is put before the closing
/// brace, so the last byte is needed to read it.
fn release_body_of(length: usize) -> Vec<u8> {
    let mut body = br#"{"tag_name":"v0.7.3","draft":false,"prerelease":false"#.to_vec();
    body.resize(length - 1, b' ');
    body.push(b'}');
    body
}

/// an answer of exactly 2 MiB, and one byte less, is read and parsed
/// through the real request path; one byte more is refused for its size; the same answer without
/// its closing brace is a parse error, not a size error. Fails when the limit is lowered by one,
/// when the last byte is cut off, when the size error is not told apart from a parse error.
#[test]
fn a_release_at_the_body_limit_parses_and_one_byte_more_is_too_large() {
    let limit = 2 * 1024 * 1024;
    let expected = Release {
        version: v("0.7.3"),
        tag: "v0.7.3".to_owned(),
        url: "https://github.com/suitable-name/pleochroma/releases/tag/v0.7.3".to_owned(),
    };
    for length in [limit - 1, limit] {
        let body = release_body_of(length);
        assert_eq!(body.len(), length);
        assert_eq!(
            ask(http("200 OK", "", &body)),
            Ok(expected.clone()),
            "{length} bytes"
        );
    }
    let too_large = Err(CheckError::BadResponse(
        "the answer is too large".to_owned(),
    ));
    let over = release_body_of(limit + 1);
    assert_eq!(ask(http("200 OK", "", &over)), too_large);

    let mut cut = release_body_of(limit);
    assert_eq!(cut.pop(), Some(b'}'));
    let short_invalid = br#"{"tag_name":"v0.7.3""#.to_vec();
    for body in [cut, short_invalid] {
        let answer = ask(http("200 OK", "", &body));
        assert!(
            matches!(&answer, Err(CheckError::BadResponse(reason)) if reason.starts_with("EOF while parsing")),
            "{answer:?}"
        );
    }
}

/// A server that accepts the connection and never answers: the request ends at its timeout.
#[test]
fn a_silent_server_ends_at_the_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let started = Instant::now();
    let result = fetch_with(&plain_http_agent(Duration::from_millis(300)), &url);
    assert!(matches!(result, Err(CheckError::Network(_))), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(listener);
}
