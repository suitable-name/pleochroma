//! The rule that no scenario takes a message off the screen without reading it.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

use super::{super::hits, sample};

/// A message leaves the screen unread.
const HIDDEN: &str = "harness_hidden-message";

/// What takes a message off the screen without reading it.
const HIDES: &[&str] = &[
    "clear_notice(",
    "set_toast_visible(",
    "set_toast_message(",
    "clear_messages(",
];

/// The scenario files that may hide a message, each with its reason.
const HOSTS: [(&str, &str); 5] = [
    (
        "tests/ui_harness/scenarios/coverage/overlays.rs",
        "the hook of a click pass, which reads the message first",
    ),
    (
        "tests/ui_harness/scenarios/coverage/windows_reach.rs",
        "the hook of a click pass, which reads the message first",
    ),
    (
        "tests/ui_harness/scenarios/coverage.rs",
        "the pass over the callbacks, which notes the message first",
    ),
    (
        "tests/ui_harness/scenarios/recording_checks.rs",
        "it tests the clearing",
    ),
    (
        "tests/ui_harness/scenarios/messages.rs",
        "it tests that clearing one window's problem keeps another's card",
    ),
];

/// The scenario files that cause refusals and faults of their own.
const OWN_MESSAGES: [&str; 5] = [
    "tests/ui_harness/scenarios/save_refusals.rs",
    "tests/ui_harness/scenarios/shared_browser_rules.rs",
    "tests/ui_harness/scenarios/retarget_refusals.rs",
    "tests/ui_harness/scenarios/shared_drag_rules.rs",
    "tests/ui_harness/scenarios/retarget_races.rs",
];

/// Where `files` hide a message, and every row of `hosts` whose file hides none.
fn hiding(files: &[SourceText], hosts: &[(&str, &str)]) -> Vec<String> {
    let mut found = Vec::new();
    for file in files {
        let hidden = hits(HIDDEN, file, HIDES);
        if hosts.iter().any(|&(path, _)| path == file.path()) {
            if hidden.is_empty() {
                found.push(format!("{}: the exception covers nothing", file.path()));
            }
        } else {
            found.extend(hidden.iter().map(|hit| format!("{}:{}", hit.path, hit.line)));
        }
    }
    found
}

/// A message goes only through `expect_message`, which has read it.
#[test]
fn no_scenario_hides_a_message_unseen() {
    let code = sample("fn a() { ctx.app.clear_notice(); }");
    let host = [(code.path(), "a sample")];
    let property = sample("fn a() { ui.set_toast_visible(false); }");
    let cleared = sample("fn a() { harness_support::clear_messages(); }");
    let comment = sample(
        "// ctx.app.clear_notice(); ui.set_toast_visible(false); harness_support::clear_messages();",
    );
    let quiet = sample("fn a() {}");
    assert_eq!(hiding(std::slice::from_ref(&code), &[]).len(), 1);
    assert_eq!(hiding(&[property], &[]).len(), 1);
    assert_eq!(hiding(&[cleared], &[]).len(), 1);
    assert_eq!(hiding(&[comment], &[]), [] as [String; 0]);
    assert_eq!(hiding(std::slice::from_ref(&code), &host), [] as [String; 0]);
    assert_eq!(
        hiding(&[quiet], &host),
        [format!("{}: the exception covers nothing", code.path())]
    );

    let files = sources("tests/ui_harness/scenarios", "rs");
    assert!(files.len() > 150, "only {} files were read", files.len());
    for (path, _) in HOSTS {
        assert!(files.iter().any(|file| file.path() == path), "missing {path}");
    }
    assert_eq!(hiding(&files, &HOSTS), [] as [String; 0]);

    for path in OWN_MESSAGES {
        let file = source(path);
        assert!(
            !hits(HIDDEN, &file, &["expect_message("]).is_empty(),
            "{path}: no message is expected"
        );
    }
}
