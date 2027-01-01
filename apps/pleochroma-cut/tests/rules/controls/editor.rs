//! Rules of the editor's controls: the command bar, the tier table, the inspector and the
//! Edit as Text dialog.

use pleochroma_cut_test_support::app_source::{
    folded_tree, parts, parts_text, production_sources, source, sources,
};
use pleochroma_rules::{Breach, SlintTree, SourceText, flat};

use crate::hits;

mod guards;

const BAR: &str = "ui/components/editor_command_bar.slint";
const INSPECTOR: &str = "ui/components/editor_inspector.slint";
const CONCAVE_FORM: &str = "ui/components/editor_inspector/concave_form_tab.slint";
const PATHS_VIEW: &str = "ui/components/editor_inspector/paths_view.slint";
const WEB_PATHS_VIEW: &str = "../pleochroma-web/ui/editor/paths_view.slint";

/// The block of the component `name`.
fn component(tree: &SlintTree, name: &str) -> usize {
    tree.blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no component {name}"))
}

/// The Slint files whose code holds `needle`, one entry per occurrence.
fn slint_writes(needle: &str) -> Vec<String> {
    sources("ui", "slint")
        .iter()
        .flat_map(|file| {
            let count = file.code().matches(needle).count();
            std::iter::repeat_n(file.path().to_owned(), count)
        })
        .collect()
}

/// Whether a menu row of the file writes the hint line.
fn a_menu_row_writes_the_line(file: &SourceText) -> bool {
    let tree = SlintTree::new(file);
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "KitMenuItem")
        .any(|id| tree.text(id).contains("HoverHint"))
}

#[test]
fn only_the_owner_model_writes_the_hint_line() {
    let sample = |text: &str| SourceText::new("sample.slint", text).expect("a Slint sample");
    let written = sample("component M { KitMenuItem { activated => { EditorModel.hover_hint = \"x\"; } } }");
    assert_eq!(written.code().matches("hover_hint").count(), 1);
    let commented = sample("component M { KitMenuItem { /* EditorModel.hover_hint = 1; */ } }");
    assert_eq!(commented.code().matches("hover_hint").count(), 0);
    let row = sample("component M { KitMenuItem { activated => { HoverHint.clear(\"x\"); } } }");
    assert!(a_menu_row_writes_the_line(&row));

    for file in sources("ui", "slint") {
        let code = file.code();
        assert!(!code.contains("hover_hint"), "{}", file.path());
        if code.contains("HoverHint.text") {
            assert_eq!(file.path(), BAR);
        }
        assert!(!a_menu_row_writes_the_line(&file), "{}", file.path());
    }
    // Once when the pointer arrives and once when the hint changes under it. The File button is
    // a `BarButton`, so its file writes the line nowhere itself.
    for (path, writes) in [
        ("ui/components/editor_command_bar/bar_parts.slint", 2),
        ("ui/components/editor_command_bar/file_menu.slint", 0),
    ] {
        assert_eq!(source(path).code().matches("HoverHint.show(").count(), writes, "{path}");
    }
}

const COMPARE_OPEN_RULE: &str = "compare_open_is_written_by_the_program";

fn compare_open_writes(file: &SourceText) -> Vec<Breach> {
    hits(COMPARE_OPEN_RULE, file, &["RawTextModel.compare_open ="])
        .into_iter()
        .filter(|breach| !breach.text.contains("RawTextModel.compare_open =="))
        .collect()
}

#[test]
fn only_the_program_opens_and_closes_the_comparison() {
    for file in sources("ui", "slint") {
        assert!(compare_open_writes(&file).is_empty(), "{}", file.path());
    }
    let sample = SourceText::new("sample.slint", "clicked => { RawTextModel.compare_open = false; }")
        .expect("a Slint sample");
    assert_eq!(compare_open_writes(&sample).len(), 1);
    let model = source("ui/models/raw_text.slint");
    assert!(model.code().contains("in property <bool> compare_open"));
}

/// The merge limit comes from Rust: neither text writes it by hand.
#[test]
fn no_slint_file_writes_the_merge_limit_by_hand() {
    const POPOVER: &str = "ui/components/tier_builder_popover.slint";
    const ROW_MENU: &str = "ui/components/editor_tier_table/tier_row_actions.slint";
    const SENTENCE: &str = "No neighboring tier of this block is within ";

    let writes_the_limit = |file: &SourceText| {
        file.literals()
            .iter()
            .any(|literal| literal.text.contains("2.5"))
    };
    let sample = SourceText::new(
        "ui/sample.slint",
        r#"x: "No neighboring tier of this block is within 2.5\u{b0} on interleaving indices.";"#,
    )
    .expect("the sample is Slint");
    assert!(writes_the_limit(&sample));
    for path in [POPOVER, ROW_MENU] {
        assert!(!writes_the_limit(&source(path)), "{path}");
    }

    let tree = SlintTree::new(&source(ROW_MENU));
    let hints: Vec<_> = (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.value.contains(SENTENCE))
        .collect();
    assert_eq!(hints.len(), 1);
    assert!(
        hints[0].value.contains("PathBuilderModel.builder_merge_reach"),
        "{}",
        hints[0].value
    );
}

/// The dashes of a dashed figure stand on its pill above the chart; the legend is plain text.
#[test]
fn the_dashes_of_contrast_stand_on_its_pill() {
    let chart = source("ui/components/sweep_dialog/sweep_chart.slint");
    let tree = SlintTree::new(&chart);
    let pill = component(&tree, "SeriesPill");
    let dashes: Vec<usize> = tree
        .descendants(pill)
        .into_iter()
        .filter(|&id| tree.condition(id).as_deref() == Some("root.dashed"))
        .collect();
    assert_eq!(dashes.len(), 2);
    for dash in dashes {
        let bindings = tree.bindings(dash);
        for (name, value) in [("width", "4px"), ("height", "2px")] {
            assert!(
                bindings
                    .iter()
                    .any(|binding| binding.name == name && binding.value == value),
                "{name}"
            );
        }
    }

    assert!(flat(&chart.code()).contains("for item[i] in SweepModel.legend: Text {"));
    let entries: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| {
            tree.bindings(id)
                .iter()
                .any(|binding| binding.name == "text" && binding.value == "item.text")
        })
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(tree.blocks()[entries[0]].kind, "Text");
    assert_eq!(tree.descendants(entries[0]), [] as [usize; 0]);
    assert!(!tree.text(entries[0]).contains("dashed"));
}

#[test]
fn the_typical_button_takes_its_reason_from_the_guide() {
    let reason = parts("ui/components/editor_inspector/tier_form_tab.slint")
        .iter()
        .find_map(|part| {
            let tree = SlintTree::new(part);
            let id = (0..tree.blocks().len())
                .find(|&id| tree.blocks()[id].kind == "PresetMenu")?;
            Some(super::binding(&tree, id, "reason"))
        })
        .expect("the preset menu")
        .expect("a reason");
    assert_eq!(reason, "root.unlocked ? \"\" : GuideModel.locked_hint");
}

#[test]
fn the_round_3c_press_controls_stand_on_the_shared_press_area() {
    let tree = SlintTree::new(&source("ui/components/kit/r3c.slint"));
    for name in ["R3Tile", "R3Wide", "R3Link", "R3Button"] {
        let kinds: Vec<&str> = tree
            .descendants(component(&tree, name))
            .into_iter()
            .map(|id| tree.blocks()[id].kind.as_str())
            .collect();
        assert_eq!(
            kinds.iter().filter(|kind| **kind == "KitPress").count(),
            1,
            "{name}: {kinds:?}"
        );
        for private in ["FocusScope", "TouchArea", "Tooltip"] {
            assert!(!kinds.contains(&private), "{name} holds a {private}");
        }
    }
    for (text, breaches) in [
        ("export component X { R3Wide { text: \"Go\"; } }", 1),
        (
            "export component X { R3Wide { text: \"Go\"; hint: \"Starts it.\"; } }",
            0,
        ),
    ] {
        let sample = SourceText::new("sample.slint", text).expect("a Slint sample");
        assert_eq!(
            super::control_without_hint(&SlintTree::new(&sample), &sample).len(),
            breaches,
            "{text}"
        );
    }
}

#[test]
fn the_path_mark_knows_every_tone() {
    for file in [PATHS_VIEW, WEB_PATHS_VIEW] {
        let tree = SlintTree::new(&source(file));
        let mut marks = Vec::new();
        for id in tree.descendants(component(&tree, "MeetMark")) {
            let kind = tree.blocks()[id].kind.as_str();
            let icon = super::binding(&tree, id, "d");
            if kind == "KitIcon" || kind == "Rectangle" {
                marks.push((icon, tree.condition(id)));
            }
        }
        let wanted = [
            (Some("KitIcons.check"), "root.badge.tone == 1"),
            (Some("KitIcons.warn"), "root.badge.tone == 2"),
            (None, "root.badge.tone != 1 && root.badge.tone != 2"),
        ]
        .map(|(icon, condition)| (icon.map(str::to_owned), Some(condition.to_owned())));
        assert_eq!(marks, wanted, "{file}");

        let line = component(&tree, "PathLine");
        let first = tree
            .blocks()
            .iter()
            .find(|block| block.parent == Some(line) && !block.handler && !block.kind.is_empty())
            .map(|block| block.kind.as_str());
        assert_eq!(first, Some("TouchArea"), "{file}");
    }
}

/// The element types of the Paths view that take a press or a key.
const PATHS_CONTROLS: [&str; 10] = [
    "R3Link",
    "R3Tile",
    "R3Wide",
    "KitButton",
    "KitSegment",
    "FoldHead",
    "OptionRow",
    "SpinBox",
    "LineEdit",
    "PathLine",
];

#[test]
fn the_cancel_of_a_paths_run_reads_no_lock() {
    for path in [PATHS_VIEW, WEB_PATHS_VIEW] {
        let tree = SlintTree::new(&source(path));
        let cancel = (0..tree.blocks().len())
            .find(|&id| {
                tree.blocks()[id].kind == "TipButton"
                    && super::binding(&tree, id, "text").is_some_and(|text| text.contains("Cancel"))
            })
            .expect("the Cancel button");
        let enabled =
            super::binding(&tree, cancel, "enabled").expect("Cancel has an enabled binding");
        assert!(!enabled.contains("unlocked"), "{path}: {enabled}");
        if path == PATHS_VIEW {
            every_other_control_reads_the_lock(&tree, cancel);
        }
    }
}

/// In `PathsView`, every `enabled` or `active` binding but Cancel's reads the lock, and every
/// control has one.
fn every_other_control_reads_the_lock(tree: &SlintTree, cancel: usize) {
    let inside = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.as_deref() == Some("PathsView"))
        .filter(|&id| id != cancel);
    for id in inside {
        let block = &tree.blocks()[id];
        let bound: Vec<String> = tree
            .bindings(id)
            .into_iter()
            .filter(|binding| binding.name == "enabled" || binding.name == "active")
            .map(|binding| binding.value)
            .collect();
        for value in &bound {
            assert!(
                value.contains("unlocked")
                    || value.contains("CommandModel.can(")
                    || value == "false",
                "line {}: {value}",
                block.line
            );
        }
        if PATHS_CONTROLS.contains(&block.kind.as_str()) || block.name == "path_focus" {
            assert!(!bound.is_empty(), "line {}: {}", block.line, block.kind);
        }
    }
}

#[test]
fn no_label_is_compared_with_a_word() {
    let text = parts_text("ui/components/editor_inspector/optimize_tab.slint");
    assert!(!text.contains("label == \""));
    assert!(!text.contains("Keeps the center"));
}

#[test]
fn no_slint_file_holds_a_preview_state_of_its_own() {
    const GONE: [&str; 3] = [
        "optimize_preview_checked",
        "optimize_preview_reset_serial",
        "tracked_compare_discard",
    ];
    let mut found = Vec::new();
    for file in sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
    {
        let code = file.code();
        found.extend(
            GONE.iter()
                .filter(|name| code.contains(**name))
                .map(|name| format!("{}: {name}", file.path())),
        );
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// A move of the Cut slider by the program goes through `cut_slider`, never through the
/// cutter's callback.
#[test]
fn only_the_cutter_uses_the_cutters_callback() {
    const RULE: &str = "only_the_cutter_uses_the_cutters_callback";
    const FORMS: [&str; 2] = ["invoke_tier_cutoff_changed(", "fn set_cutoff("];
    for file in production_sources() {
        assert!(hits(RULE, &file, &FORMS).is_empty(), "{}", file.path());
    }
}

#[test]
fn the_segments_hold_no_press_area_of_their_own() {
    let code = source("ui/components/editor_inspector/choice_seg.slint").code();
    assert!(!code.contains("FocusScope"), "a FocusScope of its own");
    assert!(!code.contains("TouchArea"), "a TouchArea of its own");
    assert_eq!(code.matches("KitPress {").count(), 1);
    assert_eq!(code.matches("takes_click: true").count(), 1);
}

#[test]
fn no_slint_file_judges_a_concave_value() {
    for path in [INSPECTOR, CONCAVE_FORM] {
        let code = source(path).code_and_strings();
        for gone in [
            "concave_missing",
            "concave_angle_invalid",
            "c_angle.to-float()",
            "To add this tier",
        ] {
            assert!(!code.contains(gone), "{path}: {gone}");
        }
    }
}

#[test]
fn every_row_of_the_concave_form_is_marked_by_one_rule() {
    let code = source(CONCAVE_FORM).code_and_strings();
    for field in ["name", "angle", "indices", "theta", "diameter", "tool_angle"] {
        let row = format!("invalid: root.marked(\"{field}\");");
        assert_eq!(code.matches(&row).count(), 1, "{field}");
    }
    let place = "invalid: root.marked(\"x\") || root.marked(\"y\") || root.marked(\"z\");";
    assert_eq!(code.matches(place).count(), 1);
    assert_eq!(code.matches("invalid: ").count(), 7);
}

#[test]
fn the_comments_of_the_inspector_say_the_rule_itself() {
    let gone = [
        concat!("blue", "print"),
        concat!("Schedule ", "tab"),
        concat!("combo ", "box"),
        concat!("as it always ", "was"),
        concat!("No pinned Save/Add row ", "any more"),
        concat!("`EditorInspector` ", "maps"),
    ];
    for path in [
        INSPECTOR,
        "ui/components/editor_inspector/option_row.slint",
        PATHS_VIEW,
        "ui/components/editor_inspector/optimize_tab.slint",
        "ui/components/editor_inspector/tab_pills.slint",
        CONCAVE_FORM,
        "ui/models/optimize.slint",
    ] {
        let files = if path.ends_with("/optimize_tab.slint") {
            parts(path)
        } else {
            vec![source(path)]
        };
        let comments = files
            .iter()
            .flat_map(SourceText::comments)
            .map(|comment| comment.text.trim_start_matches('/').trim().to_owned())
            .collect::<Vec<_>>()
            .join(" ");
        for words in gone {
            assert!(!comments.contains(words), "{path}: {words}");
        }
    }
}

#[test]
fn one_function_ends_the_notice() {
    assert_eq!(slint_writes("show_dirty_warning = false"), ["ui/models/tier_draft.slint"]);
    let commit = source("ui/models/tier_commit.slint").code();
    let body = commit.split("function snapshot_form").nth(1).expect("snapshot_form");
    let body = body.split("function ").next().unwrap_or_default();
    assert!(body.contains("TierDraft.drop_pending_load()"));
}

#[test]
fn every_new_tier_button_uses_the_one_start() {
    let writers = slint_writes("inspector_concave_mode = ");
    assert!(!writers.is_empty() && writers.iter().all(|path| path == INSPECTOR), "{writers:?}");
    for file in production_sources() {
        assert!(!file.code().contains("set_inspector_concave_mode("), "{}", file.path());
    }
    let toolbar = source("ui/components/editor_tier_table/tier_table_toolbar.slint").code();
    assert_eq!(toolbar.matches("begin_new_tier(").count(), 2);
    let words = toolbar.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("add_girdle_preset => { EditorModel.begin_girdle_facet(); }"));
    assert!(source("ui/components/app/viewport_overlay.slint").code().contains("begin_new_tier("));
}

#[test]
fn the_girdle_preset_is_written_in_one_place() {
    let files: Vec<(String, String)> = sources("ui", "slint")
        .iter()
        .map(|file| (file.path().to_owned(), file.code_and_strings()))
        .collect();
    let flags = files
        .iter()
        .filter(|(_, code)| {
            ["girdle_preset_pending", "apply_girdle_preset", "tracked_girdle_preset"]
                .iter()
                .any(|name| code.contains(name))
        })
        .count();
    assert_eq!(flags, 0);
    let writers: Vec<&str> = files
        .iter()
        .flat_map(|(path, code)| {
            let count = code.matches("tier_constraint_text = \"1\"").count();
            std::iter::repeat_n(path.as_str(), count)
        })
        .collect();
    assert_eq!(writers, [INSPECTOR]);
    let mut callers: Vec<&str> = files
        .iter()
        .filter(|(_, code)| code.contains("begin_girdle_facet("))
        .map(|(path, _)| path.as_str())
        .collect();
    callers.sort_unstable();
    assert_eq!(
        callers,
        [
            "ui/components/editor_tier_table/tier_table_toolbar.slint",
            "ui/models/editor.slint"
        ]
    );
}

/// The `accessible-label` of every `LineEdit` in the `FormRow` labelled `label`.
fn spoken_names(file: &SourceText, label: &str) -> Vec<String> {
    let tree = SlintTree::new(file);
    let text = |id: usize, name: &str| {
        super::binding(&tree, id, name)
            .map(|value| value.trim_matches(['"', ';', ' ']).to_owned())
    };
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "FormRow" && text(id, "label").as_deref() == Some(label))
        .flat_map(|id| tree.descendants(id))
        .filter(|&id| tree.blocks()[id].kind == "LineEdit")
        .filter_map(|id| text(id, "accessible-label"))
        .collect()
}

#[test]
fn a_field_of_the_concave_form_is_spoken_by_its_drawn_name() {
    let sample = SourceText::new(
        "sample.slint",
        "component A { FormRow { label: \"Turn\"; LineEdit { accessible-label: \"Tool Azimuth\"; } } }",
    )
    .expect("a slint sample");
    assert_eq!(spoken_names(&sample, "Turn"), ["Tool Azimuth"]);

    let form = source(CONCAVE_FORM);
    assert_eq!(spoken_names(&form, "Turn"), ["Turn, Tool Azimuth in Degrees"]);
    assert_eq!(spoken_names(&form, "Note"), ["Note, Cutting Instructions"]);
    assert_eq!(
        spoken_names(&form, "D/W"),
        ["D/W, Tool Diameter over Girdle Width"]
    );
    assert_eq!(
        spoken_names(&form, "Position"),
        [
            "Position X, Tool Displacement",
            "Position Y, Tool Displacement",
            "Position Z, Tool Displacement"
        ]
    );
    assert_eq!(spoken_names(&form, "Tool Angle"), ["Tool Angle, Included Angle in Degrees"]);
    let strings = form.code_and_strings();
    assert!(!strings.contains("Tool angle") && !strings.contains("Unticked"));
}

#[test]
fn the_draft_notices_exist_once() {
    let holders: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| file.literals().iter().any(|literal| literal.text == "Reload From Design"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(holders, ["ui/components/editor_inspector/tier_form_details.slint"]);
    assert!(!source(CONCAVE_FORM).code().contains("WarningLine"));
}

/// Whether Optimize may run, and why not, has one owner: the command table.
#[test]
fn the_optimize_tab_holds_no_rule_about_running_jobs() {
    let code = parts_text("ui/components/editor_inspector/optimize_tab.slint");
    assert!(!code.contains("busy_action"));
    assert!(!code.contains("optimize_available"));
    let button = code
        .split_once("optimize_button := R3Wide {")
        .expect("the Optimize button")
        .1;
    let button = button.split_once("clicked =>").expect("its handler").0;
    assert!(button.contains("reason: CommandModel.why_not(\"solve.optimize\");"));
}

/// The view draws the drag handles by the property the placement reads, and lists no views.
#[test]
fn the_drawing_rule_is_the_placing_rule() {
    let code = flat(&source("ui/components/solid_viewport.slint").folded());
    let statement = code
        .split_once("property <bool> handles-on:")
        .expect("the property of the handles")
        .1;
    let statement = statement.split_once(';').expect("the end of the statement").0;
    assert_eq!(
        statement.trim(),
        "ManipulateModel.handles-visible && !root.view-only && SolidPreviewModel.shows-facets"
    );
    assert!(!statement.contains("view-mode"));
}

/// The files that hold the shared controls.
const SHARED_CONTROLS: [&str; 4] = [
    "ui/components/pill_button.slint",
    "ui/components/chip_toggle.slint",
    "ui/components/compact_controls.slint",
    "ui/components/icon_button.slint",
];

/// Names of controls that the shared ones stand for.
const COPIES: [&str; 4] = ["SweepButton", "SweepCheck", "BuilderChoice", "VerdictAction"];

/// The components `file` declares.
fn declared(file: &SourceText) -> Vec<String> {
    SlintTree::new(file)
        .blocks()
        .iter()
        .filter_map(|block| block.component.clone())
        .collect()
}

/// Every file of `files` that declares a shared control a second time.
fn second_controls(files: &[(&str, &str)]) -> Vec<String> {
    let shared: Vec<String> = SHARED_CONTROLS
        .iter()
        .flat_map(|path| declared(&source(path)))
        .collect();
    let mut found = Vec::new();
    for (path, text) in files {
        if SHARED_CONTROLS.contains(path) {
            continue;
        }
        let Some(file) = SourceText::new(path, text) else {
            continue;
        };
        for name in declared(&file) {
            if shared.contains(&name) || COPIES.contains(&name.as_str()) {
                found.push(format!("{path}: {name}"));
            }
        }
    }
    found
}

#[test]
fn no_feature_file_draws_a_second_shared_control() {
    let app = sources("ui", "slint");
    let texts: Vec<(&str, String)> = app
        .iter()
        .map(|file| (file.path(), file.code_and_strings()))
        .collect();
    let files: Vec<(&str, &str)> = texts
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    assert_eq!(second_controls(&files), Vec::<String>::new());

    let found = |text: &str| second_controls(&[("ui/components/sample.slint", text)]).len();
    assert_eq!(found("component ModePill inherits Rectangle {}"), 1);
    assert_eq!(found("component SweepCheck inherits Rectangle {}"), 1);
    assert_eq!(found("import { ModePill } from \"pill_button.slint\";"), 0);
    assert_eq!(found("// SweepCheck\ncomponent Other inherits Rectangle {}"), 0);
}

#[test]
fn the_ring_of_an_action_button_is_drawn_over_its_fill() {
    let tree = folded_tree(&source("ui/components/chip_toggle.slint"));
    let button = component(&tree, "ActionButton");
    let at = |name: &str| {
        tree.descendants(button)
            .into_iter()
            .find(|&id| tree.blocks()[id].name == name)
            .expect("the part")
    };
    assert!(at("surface") < at("frame"));
    assert!(
        tree.bindings(button)
            .iter()
            .all(|binding| binding.name != "border-width")
    );
}

/// The segmented choice, the chip and the button stand for their copies.
#[test]
fn the_copies_of_shared_controls_are_gone() {
    const GONE: [&str; 3] = ["RiSourceSeg", "StripAction", "DesignLightingButton"];
    for file in sources("ui", "slint") {
        for name in declared(&file) {
            assert!(!GONE.contains(&name.as_str()), "{}: {name}", file.path());
        }
    }
}

#[test]
fn the_comments_of_the_command_bar_are_true() {
    let comments: Vec<String> = source(BAR)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    for gone in ["which have none", "shortest wording"] {
        assert!(!comments.contains(gone), "{gone}");
    }
}

/// The drawn word and both hints of the Solve button take "2 checks" from one place.
#[test]
fn the_check_count_is_worded_once() {
    let file = source("ui/components/editor_command_bar/edit_groups.slint");
    let plurals = file
        .literals()
        .iter()
        .filter(|literal| literal.text == " checks")
        .count();
    assert_eq!(plurals, 1);
    let code = flat(&file.code_and_strings());
    // The word is drawn for the eye only, so its arms are read here.
    for arm in [
        "root.needs_solve ? \"Not solved\"",
        "root.failed ? \"Failed\"",
        "root.check_chip ? \"Solved\"",
        "root.checks > 0 ? \"Solved · \" + root.check_text",
    ] {
        assert!(code.contains(arm), "{arm}");
    }
}

#[test]
fn the_dead_parts_of_the_inspector_are_gone() {
    for file in sources("ui", "slint") {
        for name in ["ResultCell", "button_row_h", "leave_hidden_tab"] {
            assert!(!file.text().contains(name), "{}: {name}", file.path());
        }
    }
}

/// The phrase for the number of changed tiers is written once, and the card draws and speaks it.
#[test]
fn the_changed_phrase_stands_once() {
    let phrases = source("ui/components/editor_inspector/candidate_row.slint")
        .literals()
        .iter()
        .filter(|literal| literal.text.contains("tiers changed"))
        .count();
    assert_eq!(phrases, 1);
}
