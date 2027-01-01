//! Text-facts tests: the user texts and the model fields of the Solid view's overlay switch
//! and status line say what the code does, in the desktop and the manual. They read only this
//! app's own files, so the app's tests build without the web tree; the same facts about the
//! web app are the web crate's own tests, `apps/pleochroma-web/tests/text_facts.rs`.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SlintTree, SourceText};

const SWITCH_LABEL: &str = "Tint preform faces";
const SWITCH_HELP: &str = "Tint the faces of the rough that are still on the stone";

/// The switch is called "Tint preform faces" with its help line in the desktop's Show
/// menu, and its model field carries the new name.
///
/// Fails when a text goes back to "Preform" or promises to hide the faces, or when the old
/// `show_preform_planes` name comes back.
#[test]
fn the_tint_switch_has_one_name_and_one_help_line_in_the_desktop() {
    let menu = include_str!("../../../../../ui/components/solid_viewport/show_menu.slint");
    assert!(menu.contains(SWITCH_LABEL), "the label");
    assert!(menu.contains(SWITCH_HELP), "the help line");
    assert!(
        !menu.contains("show_preform") && !menu.contains("show-preform"),
        "the old field name"
    );
    assert!(menu.contains("tint_preform_planes"));
    let preview_model = include_str!("../../../../../ui/models/solid_preview.slint");
    assert!(preview_model.contains("property <bool> tint_preform_planes"));
}

/// Whether the text of `line` says that something is hidden.
fn promises_hiding(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("hide") || lower.contains("hidden")
}

/// Fails when 'hide' or 'hidden' stands on a line of the desktop's Show menu or of the Solid
/// view's model that names the switch.
#[test]
fn no_text_of_the_tint_switch_promises_hiding() {
    for source in [
        include_str!("../../../../../ui/components/solid_viewport/show_menu.slint"),
        include_str!("../../../../../ui/models/solid_preview.slint"),
    ] {
        for line in source.lines().filter(|line| {
            let lower = line.to_lowercase();
            lower.contains("tint") && lower.contains("preform")
        }) {
            assert!(!promises_hiding(line), "a text promises hiding: {line}");
        }
    }
    for (line, expected) in [
        ("Tint preform faces: hides them", true),
        ("Tint the preform (hidden)", true),
        ("Tint preform faces", false),
    ] {
        assert_eq!(promises_hiding(line), expected, "{line}");
    }
}

/// The manual names the switch as the Show group lists it.
///
/// Fails when a chapter lists the old "Preform" toggle again.
#[test]
fn the_manual_names_the_tint_switch() {
    let viewing = include_str!("../../../../../docs/manual/13-solid-inspection-view.md");
    assert!(viewing.contains("**Tint preform faces**"));
    assert!(!viewing.contains("toggles for **Preform**"));
    let catalogue = include_str!("../../../../../docs/manual/02-catalogue-and-viewing.md");
    assert!(catalogue.contains("(Tint preform faces, Snap,"));
}

/// The status line shows the frame's own status: neither the Solid view's toolbar nor its
/// sink keeps a `stale` flag.
///
/// Fails when a `set_stale` call or a read of `.stale` returns: such a flag outlives the
/// stone it was raised for.
#[test]
fn the_solid_view_has_no_stale_flag() {
    let toolbar = include_str!("../../../../../ui/components/solid_viewport/toolbar.slint");
    let sink = include_str!("../../../solid_sink.rs");
    assert!(!toolbar.contains("SolidPreviewModel.stale"));
    assert!(!sink.contains("set_stale"));
}

/// The properties of `SolidPreviewModel` whose name speaks of a stale or pending frame.
fn frame_state_properties(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    let global = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("SolidPreviewModel"))
        .expect("the global SolidPreviewModel");
    declared_properties(tree.text(global))
        .into_iter()
        .filter(|name| {
            let lower = name.to_lowercase();
            lower.contains("stale") || lower.contains("pending")
        })
        .map(str::to_owned)
        .collect()
}

/// The names of the `property` declarations in `body`, Slint code without comments.
fn declared_properties(body: &str) -> Vec<&str> {
    let name_char = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    body.match_indices("property")
        .filter(|&(at, _)| !body[..at].ends_with(name_char))
        .filter_map(|(at, word)| {
            let rest = &body[at + word.len()..];
            if !rest.starts_with(|c: char| c == '<' || c.is_whitespace()) {
                return None;
            }
            let name = after_type(rest.trim_start());
            let end = name.find(|c: char| !name_char(c)).unwrap_or(name.len());
            (end > 0).then(|| &name[..end])
        })
        .collect()
}

/// `text` without the `<..>` type it may start with.
fn after_type(text: &str) -> &str {
    if !text.starts_with('<') {
        return text;
    }
    let mut depth = 0_u32;
    for (at, c) in text.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return text[at + 1..].trim_start();
                }
            }
            _ => {}
        }
    }
    ""
}

/// A frame is drawn or it is not; the model has no property for a state between. Fails when a
/// property such as `stale` or `frame_pending` comes back.
#[test]
fn the_solid_model_has_no_property_for_a_stale_or_pending_frame() {
    let model = source("ui/models/solid_preview.slint");
    assert_eq!(frame_state_properties(&model), Vec::<String>::new());
    for (body, expected) in [
        ("in property <bool> frame_pending;", vec!["frame_pending"]),
        ("in property <bool> Stale;", vec!["Stale"]),
        ("// pending\n", vec![]),
    ] {
        let text = format!("export global SolidPreviewModel {{\n    {body}\n}}\n");
        let sample = SourceText::new("ui/sample.slint", &text).expect("a Slint sample");
        assert_eq!(frame_state_properties(&sample), expected, "{body}");
    }
}
