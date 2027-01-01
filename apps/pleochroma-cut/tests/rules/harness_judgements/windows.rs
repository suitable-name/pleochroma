//! What the scenarios of the dialogs, the text fields, the picks and the materials must do so
//! that a broken app is a finding.

use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::squeezed;

use super::{Held, held, scenario_source};

pub(super) const HELD: &[Held] = &[
    held(
        "raw_text_dialog.rs",
        "fn raw_text_header_close_and_stale_verdict(",
        &[
            r#"Control::starting("Close Edit as Text")"#,
            r#""raw-header-close""#,
            r#""raw-stale-apply-off""#,
            r#""raw-stale-discard""#,
        ],
        &[".note(", "let _ ="],
    ),
    held(
        "raw_text_dialog.rs",
        "fn raw_text_revert_asks_first(",
        &[r#""revert-ready""#],
        &[".note(", "let _ ="],
    ),
    held(
        "text_focus.rs",
        "fn a_field_keeps_the_design_keys_to_itself(",
        &[
            "invoke_show_panel(0)",
            r#""Facet Name""#,
            "design_kept(",
            "invoke_show_panel(2)",
            r#""Light Azimuth in Degrees""#,
            "design_kept(",
            "invoke_collapse()",
            r#""undo-works-again""#,
            r#""CommandPalette""#,
        ],
        &[".note("],
    ),
    held("raw_text_dialog.rs", "", &[], &["invoke_report("]),
    held("figures_fold.rs", "", &[], &["invoke_report("]),
    held("text_focus.rs", "", &[], &["invoke_report("]),
    held(
        "pattern_presets.rs",
        "fn unreadable_presets(",
        &[
            r#"relaunch_seeded("relaunch with unreadable presets""#,
            r#"Credit::callback("ColorPatternModel.open_gallery")"#,
            r#""pattern-unreadable-listed""#,
        ],
        &[],
    ),
    held(
        "pattern_presets.rs",
        "",
        &[],
        &["HarnessApp", ".shutdown()", "fn drove("],
    ),
    held("meet_pick.rs", "fn undo_and_leave(", &["undo(ctx,"], &[]),
    held("meet_pick.rs", "", &[], &["fn undo("]),
    held(
        "meet_pick.rs",
        "fn leave_and_return(",
        &["expect_row("],
        &["row_named("],
    ),
    held(
        "meet_pick.rs",
        "fn exits_restore_the_slider(",
        &["expect_row("],
        &["row_named("],
    ),
    held(
        "meet_pick.rs",
        "fn resting_ring(",
        &[r#""pick-ring-corner""#],
        &[],
    ),
    held(
        "meet_pick.rs",
        "fn expect_row(",
        &["row_named(", r#""pick-tier""#],
        &[],
    ),
    held(
        "pattern_pointer.rs",
        "fn color_pattern_pointer(",
        &[
            "let Some(view)",
            r#""pattern-slice-view""#,
            r#""pattern-slice-accessible-value""#,
        ],
        &["if let Some(view)"],
    ),
    held(
        "planner_hand_off.rs",
        "fn refuse_after_both_approvals(",
        &[
            "force_color_setup_failure()",
            r#""editor-refuses""#,
            "drop(",
        ],
        &[],
    ),
    held(
        "planner_hand_off.rs",
        "fn refusals_change_nothing_and_a_switch_is_one_edit(",
        &[
            "force_color_setup_failure()",
            "refuse_next_material_apply()",
        ],
        &[],
    ),
    held(
        "planner_exclusions.rs",
        "fn interrupted_restore(",
        &["fail_next_exclusion_write()", ".reached()"],
        &[],
    ),
    held(
        "physics_keys.rs",
        "fn add_popup_keys_and_focus(",
        &["= harness_support::hold_physics_section()"],
        &[],
    ),
    held(
        "physics_keys.rs",
        "fn material_default_clear_survives_reload(",
        &[
            "harness_support::editor_design()",
            "native_round_trip::save_and_verify_first(ctx, file_name, &expected)",
            "replace_template(ctx.app, Card::Last)",
            "!editor.get_design_material_is_physics()",
            r#""another-design-is-plain""#,
            "queue_picker_path(ctx.scratch_file(file_name))",
            "invoke_open_native()",
            "editor_design_dump()",
            "loaded_optics == original_optics",
            r#""reopened-design-is-the-saved-one""#,
        ],
        &["create_template("],
    ),
    held(
        "physics_keys/native_round_trip.rs",
        "fn save_and_verify_first(",
        &[
            "read_physics_save(ctx, file)?",
            "source_stamp(ctx, file)",
            "saved.design.material.name.as_deref() == Some(MATERIAL)",
            "&saved.design == expected",
            "saved.design.tier_ids_eq(expected)",
            "snapshot.color_recipe.is_some()",
            r#""native-physics-design""#,
        ],
        &[],
    ),
    held(
        "physics_keys/native_round_trip.rs",
        "fn read_physics_save(",
        &["save_as(ctx, file)?", "fs::read_to_string(path)", "design_from_str(&text)"],
        &[],
    ),
    held(
        "physics_keys.rs",
        "fn make_physics_material(",
        &[
            r#"open_on(&ui, "Ruby")"#,
            r#"Control::named("Physics")"#,
            r#"Control::named("Material Name")"#,
            r#"Control::named("Save")"#,
            "verified()",
        ],
        &[],
    ),
    held(
        "physics_keys.rs",
        "",
        &[],
        &[
            "invoke_save_custom_material(",
            "invoke_material_name_edited(",
            "material_capture_destination(",
        ],
    ),
];

/// A scenario presses the header's close button by the start of its hint, so the hint keeps
/// that start.
#[test]
fn the_name_a_scenario_presses_is_the_name_on_the_button() {
    const HINT: &str = "Close Edit as Text. If the text has edits that were not applied, \
        you are asked first.";
    let dialog = source("ui/components/raw_text_dialog.slint");
    let code = squeezed(&dialog.code_and_strings());
    let button = squeezed(&format!(
        "IconButton {{ icon: @image-url(\"../icons/close.svg\"); hint: {HINT:?};"
    ));
    assert_eq!(code.matches(&button).count(), 1);
    let scenario = scenario_source("raw_text_dialog.rs");
    let pressed = scenario
        .literals()
        .iter()
        .any(|literal| literal.text == "Close Edit as Text");
    assert!(pressed && HINT.starts_with("Close Edit as Text"));
}

/// The design the pick scenarios make has the tiers they look for, each once.
#[test]
fn the_tiers_the_scenario_names_are_in_the_template() {
    let spec = &TEMPLATES[0];
    assert_eq!(spec.name, "Standard Round Brilliant");
    let tiers = spec.tiers();
    let scenario = scenario_source("meet_pick.rs").literals();
    for name in ["Crown Main", "Lower Girdle", "Table"] {
        assert!(
            scenario.iter().any(|literal| literal.text == name),
            "{name}"
        );
        assert_eq!(
            tiers.iter().filter(|tier| tier.name == name).count(),
            1,
            "{name}"
        );
    }
}
