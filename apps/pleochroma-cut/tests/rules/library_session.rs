//! The result lines of the temporary library's banner: the kind of a result is written with its
//! text, and the banner colors and announces it by that kind.

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::flat;

const BANNER: &str = "ui/components/app/library_session_banner.slint";
const SESSION: &str = "src/gui/main_window/library_session.rs";

#[test]
fn a_success_is_green_and_a_failure_is_read_out_at_once() {
    let tree = folded_tree(&source(BANNER));
    for (text, kind) in [
        ("LibrarySessionModel.result", "result-ok"),
        ("LibrarySessionModel.original-result", "restart-available"),
    ] {
        let found: Vec<usize> = (0..tree.blocks().len())
            .filter(|&id| {
                tree.bindings(id)
                    .iter()
                    .any(|binding| binding.name == "text" && binding.value == text)
            })
            .collect();
        assert_eq!(found.len(), 1, "{text}");
        let id = found[0];
        assert_eq!(tree.blocks()[id].kind, "LiveText", "{text}");
        let value = |name: &str| {
            tree.bindings(id)
                .into_iter()
                .find(|binding| binding.name == name)
                .map(|binding| flat(&binding.value))
        };
        assert_eq!(value("urgent"), Some(format!("!LibrarySessionModel.{kind}")));
        assert_eq!(
            value("color"),
            Some(format!(
                "LibrarySessionModel.{kind} ? Theme.success : Theme.accent-amber"
            ))
        );
    }
}

#[test]
fn the_library_result_is_written_in_one_place() {
    let shipped = source(SESSION).without_test_items(&[]);
    let code = shipped.code();
    let start = code
        .find("fn report(")
        .unwrap_or_else(|| panic!("there is no fn report"));
    let end = start
        + code[start..]
            .find("\n}")
            .unwrap_or_else(|| panic!("fn report does not end"));
    for setter in [".set_result(", ".set_result_ok("] {
        assert_eq!(code.matches(setter).count(), 1, "{setter}");
        assert!(code[start..end].contains(setter), "{setter}");
    }

    let text = flat(&shipped.code_and_strings());
    let (mut exported, mut cleared, mut failed) = (0, 0, 0);
    for (at, call) in text.match_indices("report(") {
        let before = &text[..at];
        if before.ends_with("fn ") || before.ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let mut arguments = text[at + call.len()..].splitn(3, ',');
        let kind = arguments.nth(1).map(str::trim);
        let rest: String = arguments
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let empty = rest.starts_with("\"\")");
        match kind {
            Some("true") if empty => cleared += 1,
            Some("true") => {
                assert!(rest.starts_with("&export_text(&shown,Ok(Ok(()))"), "{rest:.60}");
                exported += 1;
            }
            Some("false") => {
                assert!(!empty, "a cleared line is no failure");
                failed += 1;
            }
            other => panic!("the kind is written as `true` or `false`, not {other:?}"),
        }
    }
    assert_eq!(exported, 1);
    assert!(cleared >= 1);
    assert!(failed >= 3, "{failed}");
}
