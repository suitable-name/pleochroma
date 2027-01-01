//! Single defects of real browser leaves, put into an in-memory copy of the tree. Every one
//! is refused with the source id and the behavior that lost its evidence.

use pleochroma_rules::evidence::Sources;

use super::{Manifest, audit, part, read, rows, rows_of, workspace};

/// Three scenarios, tests in two packages, two of them in the child file the judge's
/// tests moved to.
const LEAF: &str = "b35015ad55c6d637";
const ID: &str = "b35015ad55c6d637/render-tab-counts-quality-pill (ED-466)";
const BEHAVIOR: &str = "The Render tab counts as the renderer its quality pill shows";
const TESTS: &str = "crates/pleochroma-web-core/src/guide_judge/tests.rs";
const SIBLING: &str = "crates/pleochroma-web-core/src/guide_judge/tests/web_facts.rs";
const TEST: &str = "the_render_tab_counts_as_the_renderer_its_quality_pill_shows";
const ASSERTION: &str = "!goal_is_met(&step, Some(&design), &shown, &[]),";

fn leaf() -> (Manifest, String) {
    let manifest = part(|leaf, _| leaf == LEAF);
    let records = rows_of(&manifest, &rows("records"));
    (manifest, records)
}

/// `text` with its one occurrence of `from` replaced.
fn changed(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "mutation site {from}");
    text.replace(from, to)
}

/// The workspace with `from` of the file `path` replaced by `to`.
fn mutated(path: &str, from: &str, to: &str) -> Sources {
    let mut sources = workspace();
    let text = sources.text(path).expect("a source file");
    sources.replace(path, &changed(&text, from, to));
    sources
}

fn refused(records: &str, sources: &mut Sources, why: &str) {
    let (manifest, _) = leaf();
    let message = audit(&manifest, records, sources).expect_err(why);
    for wanted in [ID, BEHAVIOR, why] {
        assert!(message.contains(wanted), "{wanted} is not in: {message}");
    }
}

/// The control of every defect of this leaf.
#[test]
fn the_untouched_leaf_passes() {
    let (manifest, records) = leaf();
    let ledger = audit(&manifest, &records, &mut workspace()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), 3);
}

/// Fails when a test that lost its failing assertion still counts.
#[test]
fn a_removed_assertion_is_refused() {
    let (_, records) = leaf();
    let mut sources = mutated(TESTS, ASSERTION, "true,");
    refused(&records, &mut sources, "assertion not in the test");
}

/// Fails when a name in a comment, or a copy of another test that keeps the
/// total, stands in for the removed test.
#[test]
fn a_name_in_a_comment_and_a_copy_do_not_replace_the_test() {
    let (_, records) = leaf();
    let mut sources = mutated(
        TESTS,
        &format!("fn {TEST}()"),
        &format!("// fn {TEST}()\nfn a_copy_of_the_opening_test()"),
    );
    refused(&records, &mut sources, &format!("no function {TEST}"));
}

/// Fails when a test of the same name in another module counts.
#[test]
fn a_same_named_test_in_another_module_is_refused() {
    let (_, records) = leaf();
    let mut sources = mutated(TESTS, &format!("fn {TEST}()"), "fn renamed_away()");
    let sibling = sources.text(SIBLING).expect("the sibling module");
    sources.replace(
        SIBLING,
        &format!("{sibling}\n#[test]\nfn {TEST}() {{\n    assert!(unrelated());\n}}\n"),
    );
    refused(&records, &mut sources, &format!("no function {TEST}"));

    let elsewhere = changed(
        &records,
        &format!("guide_judge::tests::{TEST}"),
        &format!("guide_judge::tests::web_facts::{TEST}"),
    );
    refused(&elsewhere, &mut sources, "assertion not in the test");
}

/// Fails when a record that names a test where it stood before a move counts,
/// or a renamed test with an updated record does not.
#[test]
fn a_moved_or_renamed_test_counts_with_its_record_only() {
    let (manifest, records) = leaf();
    let before_the_move = changed(
        &records,
        &format!("guide_judge::tests::{TEST}"),
        &format!("guide_judge::{TEST}"),
    );
    refused(
        &before_the_move,
        &mut workspace(),
        &format!("no function {TEST}"),
    );

    let renamed = "the_render_tab_is_the_renderer_it_shows";
    let mut sources = mutated(TESTS, &format!("fn {TEST}()"), &format!("fn {renamed}()"));
    refused(&records, &mut sources, &format!("no function {TEST}"));
    let updated = changed(
        &records,
        &format!("guide_judge::tests::{TEST}"),
        &format!("guide_judge::tests::{renamed}"),
    );
    let ledger = audit(&manifest, &updated, &mut sources).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), 3);
}

/// Fails when the diagnostics record counts although the page case no longer calls its
/// helper, the record forgets the helper, or one of the helper's assertions changed, also
/// with an intact copy of the helper in another file.
#[test]
fn the_diagnostics_record_holds_only_with_its_helper() {
    const PAGE: &str = "apps/pleochroma-web/tests/page/optical.rs";
    const ELSEWHERE: &str = "apps/pleochroma-web/tests/page/optical_layers.rs";
    let manifest =
        part(|leaf, key| leaf == "f3e5b8a0d3e398d7" && key == "diagnostics-panel");
    let records = rows_of(&manifest, &rows("records"));
    let ledger = audit(&manifest, &records, &mut workspace()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(ledger.reviewed.len(), 1);
    let refused = |records: &str, sources: &mut Sources, why: &str| {
        let message = audit(&manifest, records, sources).expect_err(why);
        for wanted in [
            "f3e5b8a0d3e398d7/diagnostics-panel (WEB-149)",
            "The Render tab draws Optical Diagnostics and a refusal clears it",
            why,
        ] {
            assert!(message.contains(wanted), "{wanted} is not in: {message}");
        }
    };
    let page = workspace().text(PAGE).expect("the page test");

    let mut uncalled = workspace();
    uncalled.replace(
        PAGE,
        &page.replace("assert_nothing_shown(page, ", "ignore(page, "),
    );
    refused(
        &records,
        &mut uncalled,
        "it never calls assert_nothing_shown",
    );

    let unqualified = records.replace("assert_nothing_shown=>", "");
    refused(&unqualified, &mut workspace(), "assertion not in the test");

    let mut altered = mutated(PAGE, "\"{when}: the rock layer\"", "\"{when}: rock\"");
    refused(&records, &mut altered, "assertion not in the test");

    let mut moved = mutated(PAGE, "fn assert_nothing_shown(", "fn moved_away(");
    let other = moved.text(ELSEWHERE).expect("another page test file");
    moved.replace(
        ELSEWHERE,
        &format!("{other}\nfn assert_nothing_shown() {{}}\n"),
    );
    refused(&records, &mut moved, "no function assert_nothing_shown");
}

/// Fails when a test of a target that is switched off counts. The worked
/// example runs in the page target of the web app.
#[test]
fn a_disabled_target_is_refused() {
    let row = read("example.tsv");
    let mut columns = row.split('\t');
    let (first, key) = (columns.next(), columns.next());
    let manifest = part(|l, k| Some(l) == first && Some(k) == key);
    let mut sources = mutated(
        "apps/pleochroma-web/Cargo.toml",
        "required-features = [\"ui-harness\"]",
        "required-features = [\"ui-harness\", \"switched-off\"]",
    );
    let message = audit(&manifest, &row, &mut sources).expect_err("the target is off");
    for wanted in [
        "4f7825ff17800e65/save-keeps-hidden-fields (WEB-121)",
        "A save keeps what the form does not show",
        "needs the feature switched-off",
    ] {
        assert!(message.contains(wanted), "{wanted} is not in: {message}");
    }
}
