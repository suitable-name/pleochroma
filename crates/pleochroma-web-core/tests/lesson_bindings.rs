//! Workspace checks for the UI bindings named in the editor's lesson contract.
//! An exact source fragment can detect a renamed label or a removed call. Its
//! presence cannot establish visibility, execution, or behavior in a running app.
//! Only the named files are read. The editor decides which captions are approved.

use std::{fs, path::Path};

mod bindings {
    include!("../../pleochroma-editor/tests/lesson_labels/bindings.rs");
}

const WEB_SOURCES: &[(&str, &str)] = &[
    ("apps/pleochroma-web/ui/", ".slint"),
    ("apps/pleochroma-web/src/", ".rs"),
    ("crates/pleochroma-web-core/src/", ".rs"),
];
const DESKTOP_SOURCES: &[(&str, &str)] = &[("apps/pleochroma-cut/ui/", ".slint")];

/// Fixture paths use forward slashes on every host and may name only plain
/// files below a platform source directory. Reject traversal before resolution.
fn is_source(relative: &str, sources: &[(&str, &str)]) -> bool {
    sources
        .iter()
        .any(|&(root, suffix)| relative.starts_with(root) && relative.ends_with(suffix))
        && relative.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        })
}

fn check_bindings(platform: &str, sources: &[(&str, &str)], rows: &[(&str, &[&str])]) {
    assert!(!rows.is_empty(), "{platform} has no lesson bindings");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve the workspace containing pleochroma-web-core");
    let mut missing = Vec::new();
    for &(relative, fragments) in rows {
        assert!(
            is_source(relative, sources),
            "{platform} lesson binding outside its source directories: {relative:?}"
        );
        assert!(
            !fragments.is_empty(),
            "{platform} {relative} has no expected labels or bindings"
        );
        // Canonical Windows paths may use the verbatim prefix. Append native components.
        let mut file = workspace.clone();
        file.extend(relative.split('/'));
        let resolved = file.canonicalize().unwrap_or_else(|error| {
            panic!("{platform} {relative}: cannot locate {fragments:?}: {error}")
        });
        assert_eq!(
            resolved, file,
            "{platform} {relative}: a redirected path cannot supply lesson bindings"
        );
        let text = fs::read_to_string(&resolved).unwrap_or_else(|error| {
            panic!("{platform} {relative}: cannot read {fragments:?}: {error}")
        });
        for &fragment in fragments {
            assert!(
                !fragment.trim().is_empty(),
                "{platform} {relative}: empty label or binding in fixture"
            );
            if !text.contains(fragment) {
                missing.push(format!("{platform} {relative} lacks {fragment:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn web_sources_carry_the_expected_lesson_labels_and_bindings() {
    check_bindings("Web", WEB_SOURCES, bindings::WEB);
}

#[test]
fn desktop_sources_carry_the_expected_lesson_labels_and_bindings() {
    check_bindings("Desktop", DESKTOP_SOURCES, bindings::DESKTOP);
}

#[test]
fn a_fixture_cannot_substitute_a_different_platform_or_leave_the_source_tree() {
    for relative in [
        bindings::DESKTOP[0].0,
        "apps/pleochroma-web/src/../tests/lesson.rs",
        "apps/pleochroma-web/src/..\\tests\\lesson.rs",
        "apps/pleochroma-web/ui/labels.rs",
        "apps/pleochroma-web/ui-other/labels.slint",
        "crates/pleochroma-editor/src/guide.rs",
    ] {
        assert!(!is_source(relative, WEB_SOURCES), "accepted {relative:?}");
    }
    assert!(!is_source(bindings::WEB[0].0, DESKTOP_SOURCES));
}
