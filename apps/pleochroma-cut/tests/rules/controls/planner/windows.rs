//! The windows that open beside the main one hold only the controls and wiring that can work.

use std::collections::BTreeMap;

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SlintTree, SourceText};

use super::super::{binding, uses};

const PATTERN_WINDOW: &str = "ui/color_pattern_window.slint";
const PATTERN_STATE: &str = "ui/components/color_pattern/state.slint";
const COMPARE_WINDOW: &str = "ui/compare_window.slint";

/// The names of what only the comparison in the main window uses.
const MAIN_ONLY: [&str; 7] = [
    "can_keep",
    "reference_available",
    "reference_options",
    "reference_index",
    "CompareModel.keep(",
    "CompareModel.discard(",
    "ComboBox",
];

#[test]
fn the_redo_button_names_both_keys() {
    let tree = SlintTree::new(&source(PATTERN_WINDOW));
    let redo = (0..tree.blocks().len())
        .find(|&id| binding(&tree, id, "label").as_deref() == Some("\"Redo\""))
        .expect("the Redo button");
    let hint = binding(&tree, redo, "hint").unwrap_or_default();
    assert!(hint.contains("Ctrl+Y or Ctrl+Shift+Z does the same."), "{hint}");
}

/// The properties of the global `PatternUi` that `start_session` does not set to their default.
fn not_reset(tree: &SlintTree) -> Vec<String> {
    let global = pattern_global(tree);
    let body = tree
        .descendants(global)
        .into_iter()
        .find(|&id| tree.blocks()[id].name == "start-session")
        .map_or("", |id| tree.text(id));
    let assigned: BTreeMap<&str, &str> = body
        .split(';')
        .filter_map(|statement| statement.trim().strip_prefix("root.")?.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .collect();
    tree.bindings(global)
        .into_iter()
        .filter(|property| assigned.get(property.name.as_str()) != Some(&property.value.trim()))
        .map(|property| property.name)
        .collect()
}

fn pattern_global(tree: &SlintTree) -> usize {
    (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("PatternUi"))
        .expect("the global PatternUi")
}

#[test]
fn the_session_reset_covers_every_property() {
    let state = folded_tree(&source(PATTERN_STATE));
    assert!(state.bindings(pattern_global(&state)).len() >= 5);
    assert_eq!(not_reset(&state), [] as [String; 0]);

    for (body, expected) in [
        ("root.a = -1;", &[][..]),
        ("", &["a"]),
        ("root.a = 0;", &["a"]),
    ] {
        let text = format!(
            "export global PatternUi {{ in-out property <int> a: -1; \
             public function start_session() {{ {body} }} }}"
        );
        let sample = SourceText::new("a.slint", &text).expect("a Slint sample");
        assert_eq!(not_reset(&folded_tree(&sample)), expected, "{body}");
    }
}

#[test]
fn an_opened_editor_resets_the_window_before_it_shows() {
    let code = source("src/gui/color_pattern/wiring.rs").code();
    let body = code
        .split_once("fn open_session(")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(body, _)| body)
        .expect("open_session");
    assert_eq!(body.matches("invoke_start_session()").count(), 1);
    let place = |wanted: &str| body.find(wanted).unwrap_or_else(|| panic!("no {wanted}"));
    let reset = place("invoke_start_session()");
    assert!(reset < place("*slot = Some(session)"));
    assert!(reset < place("show_in_front("));
}

#[test]
fn the_compare_window_is_view_only() {
    let code = source(COMPARE_WINDOW).code();
    for word in MAIN_ONLY {
        assert!(!code.contains(word), "{word}");
    }
    let tree = SlintTree::new(&source(COMPARE_WINDOW));
    let buttons: Vec<usize> = uses(&tree, &["ActionButton"]).collect();
    assert_eq!(buttons.len(), 1, "one button");
    assert_eq!(binding(&tree, buttons[0], "text").as_deref(), Some("\"Close\""));
    assert_eq!(
        binding(&tree, buttons[0], "hint").as_deref(),
        Some("\"Close the comparison.\"")
    );
    // The words are names that exist: the pane of the main window holds some.
    let pane = source("ui/components/optimizer_compare_pane.slint").code();
    assert!(pane.contains("can_keep"));
}

#[test]
fn the_settings_note_reads_one_model() {
    let window = source("ui/app.slint");
    assert!(!window.code().contains("settings_corrections"));
    let tree = folded_tree(&window);
    let banner = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].kind == "SettingsRecoveryBanner")
        .expect("the banner is mounted");
    assert_eq!(
        tree.condition(banner).as_deref(),
        Some(
            "(SettingsRecoveryModel.notice-visible || SettingsRecoveryModel.corrections != \"\") \
             && !LibrarySessionModel.blocked"
        )
    );

    let above = window
        .text()
        .lines()
        .position(|line| line.contains("property <bool> close_confirm_open"))
        .expect("the property");
    let comments = window.comments();
    let block: Vec<&str> = (1..=above)
        .rev()
        .map_while(|line| comments.iter().find(|comment| comment.line == line))
        .map(|comment| comment.text.as_str())
        .collect();
    assert!(
        block.iter().any(|text| text.contains("gui::window_close")),
        "{block:?}"
    );
}

fn silent_waits(tree: &SlintTree) -> Vec<String> {
    let blocks = tree.blocks();
    (0..blocks.len())
        .filter_map(|id| {
            let block = &blocks[id];
            if block.kind == "PhotoCanvas" {
                return None;
            }
            let waits = ["enabled", "editable"].iter().any(|property| {
                binding(tree, id, property).is_some_and(|value| {
                    value
                        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-')
                        .any(|name| name == "busy")
                })
            });
            if !waits {
                return None;
            }
            let carrier = if block.kind == "ComboBox" {
                tree.ancestors(id)
                    .into_iter()
                    .find(|&parent| blocks[parent].kind == "TipBox")
            } else {
                Some(id)
            };
            let explains = carrier.is_some_and(|carrier| {
                binding(tree, carrier, "reason").is_some_and(|value| value != "\"\"")
            });
            (!explains).then(|| format!("{} at line {}", block.kind, block.line))
        })
        .collect()
}

#[test]
fn every_waiting_control_of_the_locate_window_says_why() {
    for (sample, expected) in [
        ("RoughPill { enabled: !root.busy; reason: root.wait; }", 0),
        ("RoughField { editable: !root.busy; reason: \"\"; }", 1),
        ("TipBox { reason: root.wait; ComboBox { enabled: !root.busy; } }", 0),
        ("TipBox { ComboBox { enabled: !root.busy; } }", 1),
        ("PhotoCanvas { enabled: !root.busy; }", 0),
    ] {
        let source = SourceText::new("sample.slint", sample).expect("a Slint sample");
        assert_eq!(silent_waits(&SlintTree::new(&source)).len(), expected, "{sample}");
    }

    let mut wait_lines = 0;
    for path in ["ui/locate_window.slint", "ui/components/locate/mark_tools.slint"] {
        let file = source(path);
        assert_eq!(silent_waits(&SlintTree::new(&file)), [] as [String; 0], "{path}");
        wait_lines += file
            .literals()
            .iter()
            .filter(|literal| literal.text == "Wait until the running step has ended.")
            .count();
    }
    assert_eq!(wait_lines, 1);
}

#[test]
fn the_layout_design_link_reads_the_title_the_card_draws() {
    for path in [
        "ui/components/rough_planner/result_card.slint",
        "../pleochroma-web/ui/planner/result_card.slint",
    ] {
        let file = source(path);
        let tree = SlintTree::new(&file);
        let captions = uses(&tree, &["Text"])
            .filter(|&id| binding(&tree, id, "text").as_deref() == Some("root.design_title"))
            .count();
        let links = uses(&tree, &["FocusScope"])
            .filter(|&id| {
                binding(&tree, id, "accessible-label").as_deref()
                    == Some("root.design_title + \", Show in Library\"")
            })
            .count();
        assert_eq!((captions, links), (1, 1), "{path}");
    }
}
