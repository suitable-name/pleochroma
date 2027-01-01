//! The identity pins say which of them are left out on a platform they were not recorded on,
//! and their attributes do what the sentence says.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::flat;

use super::settle::spoken_body;

const PARENT: &str = "src/gui/editor/identity_pins.rs";
const CHILD: &str = "src/gui/editor/identity_pins/edit_sheet_retarget_optimize/proposals.rs";

/// The text between the last `#[test]` before `fn <name>` and that `fn`.
fn attributes_of<'a>(code: &'a str, name: &str) -> &'a str {
    let head = code
        .split_once(&format!("fn {name}("))
        .map_or_else(|| panic!("no fn {name}"), |(head, _)| head);
    head.rfind("#[test]")
        .map_or_else(|| panic!("{name} is no test"), |at| &head[at..])
}

/// The names of the tests of `code`.
fn test_names(code: &str) -> Vec<&str> {
    code.split("#[test]")
        .skip(1)
        .filter_map(|chunk| {
            let (_, function) = chunk.split_once("fn ")?;
            function.split_once('(').map(|(name, _)| name)
        })
        .collect()
}

#[test]
fn only_the_plane_dump_pin_is_skipped_off_the_pinned_platform() {
    let parent = flat(&source(PARENT).code_and_strings());
    let names = test_names(&parent);
    assert!(names.len() > 3, "{names:?}");
    let skipped: Vec<&str> = names
        .into_iter()
        .filter(|name| {
            let attributes = attributes_of(&parent, name);
            attributes.contains("ignore =") && attributes.contains("scripts/run_pins.sh\"")
        })
        .collect();
    assert_eq!(skipped, ["solid_status_is_pinned"]);

    let child = source(CHILD);
    let code = flat(&child.code_and_strings());
    let retarget = attributes_of(&code, "retarget_output_is_pinned");
    assert!(!retarget.contains("ignore"), "{retarget}");
    let body = spoken_body(&child, "fn retarget_output_is_pinned(");
    assert!(body.is_some_and(|body| body.contains("PINNED_PLATFORM")));
}

#[test]
fn the_pin_doc_says_which_test_is_skipped_elsewhere() {
    let file = source(PARENT);
    let lines: Vec<&str> = file.text().lines().collect();
    let module_doc: Vec<String> = file
        .comments()
        .into_iter()
        .filter(|comment| lines[comment.line - 1].starts_with("//!"))
        .map(|comment| comment.text)
        .collect();
    let text = flat(&module_doc.join(" "));
    for sentence in [
        "On another platform `solid_status_is_pinned` is ignored.",
        "`retarget_output_is_pinned` still runs there with all its other checks",
    ] {
        assert!(text.contains(sentence), "{sentence}");
    }
    assert!(!text.contains("Both tests are ignored"), "{text}");
}
