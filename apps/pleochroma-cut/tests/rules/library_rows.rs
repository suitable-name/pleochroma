//! The library list keeps one model, brought up to date in place, and holds no row position.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::flat;

/// The files that hand the list's setter to `show_rows`.
const SETTERS: &[&str] = &["src/gui/library/remote.rs", "src/gui/library/search/fetch.rs"];

#[test]
fn the_list_holds_no_row_position() {
    let list = source("ui/components/diagram_list.slint").code();
    assert!(!list.contains("keyboard_focus_index"));
    assert!(!list.contains("tracked_diagram_list"));

    let mut callers = Vec::new();
    for file in production_sources() {
        let code = flat(&file.code());
        let calls = code.matches("set_diagram_list(").count();
        if calls == 0 {
            continue;
        }
        assert_eq!(calls, code.matches("set_diagram_list(new)").count(), "{}", file.path());
        assert!(code.contains("show_rows("), "{}", file.path());
        callers.push(file.path().to_owned());
    }
    callers.sort();
    assert_eq!(callers, SETTERS);
}
