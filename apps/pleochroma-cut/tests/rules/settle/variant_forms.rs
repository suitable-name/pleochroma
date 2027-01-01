//! Every way into a form of the Variants view first asks whether the form may open.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::flat;

use super::body;

const ASKS_FIRST: &str = "if !form_may_open(ui, deps) { return; }";

#[test]
fn every_way_into_a_variant_form_asks_first() {
    let actions = source("src/gui/editor/variants/actions.rs");
    let inside = |item: &str| {
        let body = flat(&body(&actions, item).unwrap_or_else(|| panic!("{item} is not there")));
        let (_, inside) = body.split_once('{').expect("a body");
        inside.trim_start().to_owned()
    };
    for item in [
        "fn begin_save(",
        "fn begin_rename(",
        "fn begin_note(",
        "fn begin_delete(",
    ] {
        let body = inside(item);
        assert!(body.starts_with(ASKS_FIRST), "{item}: {body}");
        assert!(body[ASKS_FIRST.len()..].contains("show_form("), "{item}");
    }
    for item in ["fn submit_form(", "fn cancel_form("] {
        assert!(!inside(item).contains("form_may_open("), "{item}");
    }
}
