//! Doc facts of `pleochroma-update`: the facts the crate's texts state, compared with the
//! code.
//!
//! The crate has no README; its texts are the module documentation of `src/lib.rs`, the doc
//! lines of its constants and the description in `Cargo.toml`. Every row finds a pattern in one of
//! them, reads the value or the name from the text and compares it with the code. A row whose
//! pattern finds nothing fails, so rewording a sentence cannot leave a row passing on nothing.
//! Later leaves add their rows here.

use std::path::Path;

use pleochroma_update::{
    ATTEMPT_RETRY_SECS, CHECK_INTERVAL_SECS, LATEST_RELEASE_URL, MAX_BODY_BYTES,
    NO_UPDATE_CHECK_ENV, NO_UPDATE_CHECK_FLAG, RELEASE_PAGE_PREFIX, REPOSITORY, default_state_path,
    notice_line, parse_release, take_update_check,
};

/// A text file of the crate with every run of white space collapsed to one space.
fn flat(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("doc facts: cannot read {rel}: {error}"));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text between the first `start` and the next `end` after it; fails when either is missing.
fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
    let (_, rest) = text
        .split_once(start)
        .unwrap_or_else(|| panic!("doc facts: no {start:?} in the text"));
    let (inner, _) = rest
        .split_once(end)
        .unwrap_or_else(|| panic!("doc facts: no {end:?} after {start:?}"));
    inner
}

/// The JSON of a published release with the tag `tag`.
fn release_json(tag: &str, flags: &str) -> String {
    format!("{{\"tag_name\": \"{tag}\"{flags}}}")
}

/// the tag form the module text and the manifest describe (`v0.7.3`, "`v<version>` tags")
/// is the form `parse_release` accepts, and the page link is built from it.
#[test]
fn doc_tag_form_is_what_parse_release_accepts() {
    let lib = flat("src/lib.rs");
    let manifest = flat("Cargo.toml");
    assert!(lib.contains("`v<version>` tags"));
    assert!(manifest.contains("(`v<version>` tags)"));
    let tag = between(&lib, "`v<version>` tags (`", "`)");
    assert_eq!(tag, "v0.7.3");
    let release = parse_release(&release_json(tag, "")).expect("the documented tag parses");
    assert_eq!(release.tag, tag);
    assert_eq!(release.version.to_string(), tag.trim_start_matches('v'));
    assert_eq!(release.url, format!("{RELEASE_PAGE_PREFIX}tag/{tag}"));
    assert!(parse_release(&release_json("0.7.3 rc1", "")).is_err());
}

/// the module text says drafts and pre-releases are excluded; `parse_release` refuses both.
#[test]
fn doc_drafts_and_pre_releases_are_refused() {
    assert!(flat("src/lib.rs").contains("drafts and pre-releases excluded"));
    assert!(parse_release(&release_json("v1.0.0", ", \"draft\": true")).is_err());
    assert!(parse_release(&release_json("v1.0.0", ", \"prerelease\": true")).is_err());
    assert!(parse_release(&release_json("v1.0.0", ", \"draft\": false")).is_ok());
}

/// the one-line notice shown in the doc line of `notice_line` is the line it returns.
#[test]
fn doc_notice_line_is_what_notice_line_returns() {
    let lib = flat("src/lib.rs");
    let shown = between(&lib, "every app: /// `", "`");
    let release = parse_release(&release_json("v0.7.3", "")).expect("a release");
    let expected = shown.replace("<url>", &release.url);
    assert_eq!(notice_line(&release, "0.7.2"), expected);
}

/// "at most once a day" and "2 MiB" in the texts are `CHECK_INTERVAL_SECS` and the body
/// limit of the code.
#[test]
fn doc_interval_and_body_limit_are_the_code_constants() {
    let lib = flat("src/lib.rs");
    assert!(lib.contains("(at most once a day)"));
    assert_eq!(CHECK_INTERVAL_SECS, 24 * 60 * 60);
    let limit = between(&lib, "The largest response body read (", " MiB)");
    assert_eq!(limit, "2");
    // the value is compared, not the source text of the constant.
    let mib: u64 = limit.parse().expect("the documented limit is a number");
    assert_eq!(MAX_BODY_BYTES, mib * 1024 * 1024);
}

/// "tried again after an hour" in the module text is `ATTEMPT_RETRY_SECS`, and "repeated
/// after a day" is `CHECK_INTERVAL_SECS`.
#[test]
fn doc_retry_after_an_hour_is_the_attempt_constant() {
    let lib = flat("src/lib.rs");
    assert!(lib.contains("is tried again after an hour"));
    assert!(lib.contains("that came back is repeated after a day"));
    assert_eq!(ATTEMPT_RETRY_SECS, 60 * 60);
    assert_eq!(CHECK_INTERVAL_SECS, 24 * 60 * 60);
}

/// the repository the text names (`owner/name`) is the one the endpoint and the page prefix
/// are built from, and the state file the text names is where `default_state_path` ends.
#[test]
fn doc_repository_and_state_file_match_the_code() {
    let lib = flat("src/lib.rs");
    assert!(lib.contains("(`owner/name`)"));
    assert_eq!(REPOSITORY.matches('/').count(), 1);
    assert_eq!(
        LATEST_RELEASE_URL,
        format!("https://api.github.com/repos/{REPOSITORY}/releases/latest")
    );
    assert_eq!(
        RELEASE_PAGE_PREFIX,
        format!("https://github.com/{REPOSITORY}/releases/")
    );
    assert!(lib.contains("`pleochroma/update-check.json`"));
    if let Some(path) = default_state_path() {
        assert!(path.ends_with(Path::new("pleochroma").join("update-check.json")));
    }
}

/// the flag and the variable the texts name switch the command-line check off: the flag
/// is removed from anywhere in the arguments, the variable counts when set to anything.
#[test]
fn doc_switches_are_what_take_update_check_reads() {
    let lib = flat("src/lib.rs");
    assert!(lib.contains("(accepted anywhere, removed before parsing)"));
    assert!(lib.contains("when set to anything"));
    assert_eq!(NO_UPDATE_CHECK_FLAG, "--no-update-check");
    assert_eq!(NO_UPDATE_CHECK_ENV, "PLEOCHROMA_NO_UPDATE_CHECK");
    let mut args: Vec<String> = ["tool", NO_UPDATE_CHECK_FLAG, "run"]
        .map(str::to_owned)
        .to_vec();
    assert!(!take_update_check(&mut args, None));
    assert_eq!(args, ["tool", "run"]);
    let mut plain = vec!["tool".to_owned()];
    assert!(take_update_check(&mut plain, None));
    assert!(!take_update_check(
        &mut plain,
        Some(std::ffi::OsStr::new(""))
    ));
}
