//! What is written about rows has one home: the filter, the row height, the change note, the
//! push of the tier table, the ticks, the results of a solve and the lists of a section.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText};

use crate::keyboard_home::function_bodies;

/// Which rows a filter shows is decided in Rust alone, and a hidden row takes no room.
#[test]
fn the_filter_rule_has_one_home() {
    for path in [
        "ui/components/cutting_table.slint",
        "ui/components/library_tiers_view.slint",
    ] {
        let code = source(path).code();
        for copy in ["row.side < 0)", "row.side > 0)"] {
            assert!(!code.contains(copy), "{path}: {copy}");
        }
    }
    let page = source("ui/components/cutting_table.slint").code();
    let layout = page
        .split_once("table_scroll := ScrollView")
        .and_then(|(_, rest)| rest.split_once("for row[pos]"))
        .map(|(layout, _)| layout)
        .expect("the layout of the rows");
    assert!(layout.contains("spacing: 0px;"), "{layout}");
}

/// The pixels of a length literal, `None` for anything else.
fn length_px(text: &str) -> Option<f32> {
    text.trim()
        .trim_end_matches(';')
        .strip_suffix("px")?
        .parse()
        .ok()
}

/// The table brings a chosen row into view with the height of the kit's row.
#[test]
fn the_reveal_counts_with_the_real_row_height() {
    assert_eq!(length_px("30px;"), Some(30.0));
    assert_eq!(length_px("root.h;"), None);

    let height = |path: &str, component: &str, name: &str| {
        let tree = SlintTree::new(&source(path));
        let id = tree
            .blocks()
            .iter()
            .position(|block| block.component.as_deref() == Some(component))
            .unwrap_or_else(|| panic!("{path}: no {component}"));
        tree.bindings(id)
            .into_iter()
            .find(|binding| binding.name == name)
            .and_then(|binding| length_px(&binding.value))
    };
    let page = "ui/components/material_reference/ref_table.slint";
    let kit = "../../crates/pleochroma-ui-kit/ui/components/kit/table.slint";
    assert_eq!(height(page, "ReferencePage", "row-h"), Some(30.0));
    assert_eq!(height(kit, "KitTableRow", "height"), Some(30.0));
}

/// The places that write the list of changed tiers write the reason beside it, and no app
/// turns the refusal of an outcome into an empty list.
#[test]
fn the_change_note_is_cleared_with_the_rows() {
    let mut files = sources("src/gui/editor", "rs");
    let mut writers = 0;
    let mut silent = Vec::new();
    for file in &files {
        let code = file.without_test_items(&[]).code();
        for (name, body) in function_bodies(&code) {
            if body.contains("set_optimize_change_rows(") || name == "clear_results_ui" {
                writers += 1;
                if !body.contains("set_change_note(") {
                    silent.push(format!("{}: {name}", file.path()));
                }
            }
        }
    }
    assert_eq!(silent, Vec::<String>::new());
    assert_eq!(writers, 4, "the push, the two clearings and the start of a run");

    files.push(source("../pleochroma-web/src/editor/optimize/mod.rs"));
    for file in &files {
        let code = file.without_test_items(&[]).code();
        let dropped = code
            .split("optimize_change_rows(")
            .skip(1)
            .filter_map(|rest| rest.split(';').next())
            .any(|statement| statement.contains("unwrap_or_default()"));
        assert!(!dropped, "{}", file.path());
    }
}

/// The files of `shipped` that call one of `forms`, once per call, the definitions left out.
fn callers(shipped: &[SourceText], forms: &[&str]) -> Vec<String> {
    shipped
        .iter()
        .flat_map(|file| crate::hits("ONE_PUSH", file, forms))
        .filter(|hit| {
            !forms
                .iter()
                .any(|form| hit.text.contains(&format!("fn {form}")))
        })
        .map(|hit| hit.path)
        .collect()
}

/// The body of the function that `item` names in `path`.
fn body_in(path: &str, item: &str) -> String {
    crate::settle::body(&source(path), item).unwrap_or_else(|| panic!("{path}: no {item}"))
}

/// The rows of the tier table are pushed with their ticks and proposed angles in one place,
/// and a plan that is filed without being drawn keeps its way to that push. The tests of the
/// view folder share one fixture of named tiers.
#[test]
fn the_tier_table_is_pushed_in_one_place() {
    let shipped = production_sources();
    let allowed = [
        "src/gui/editor/state/row_format.rs",
        "src/gui/editor/view/tier_rows.rs",
        "src/gui/editor/tune_panel/mod.rs",
        "src/gui/editor/tune_panel/present.rs",
    ];
    let elsewhere: Vec<String> = callers(&shipped, &["push_tiers("])
        .into_iter()
        .filter(|path| !allowed.contains(&path.as_str()))
        .collect();
    assert_eq!(elsewhere, Vec::<String>::new());

    let gone = [
        "apply_pending_optimize_ghost",
        "apply_pending_optimize_angles",
        "repaint_ghost_angles",
        "apply_proposed_angles",
        "reapply_live_selection",
        "live_multi_selection",
    ];
    let back: Vec<_> = shipped
        .iter()
        .flat_map(|file| crate::hits("ONE_PUSH", file, &gone))
        .map(|hit| format!("{}:{}: {}", hit.path, hit.line, hit.text))
        .collect();
    assert_eq!(back, Vec::<String>::new());

    let landing = "src/gui/solid_sink/landing.rs";
    assert!(body_in(landing, "fn file(").contains("file_frame_masts("));
    assert!(body_in(landing, "fn file_frame_masts(").contains("push_committed_rows("));
    let filed: Vec<String> = shipped
        .iter()
        .filter(|file| {
            file.path() == "src/gui/solid_sink.rs"
                || file.path().starts_with("src/gui/solid_sink/")
        })
        .flat_map(|file| crate::hits("FILED_ROWS", file, &["push_committed_rows("]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(filed.len(), 2, "the definition and one call: {filed:?}");

    let results = "src/gui/editor/optimize_panel/results.rs";
    let shown = body_in(results, "fn show_run(");
    assert!(shown.contains(".with_proposal("), "{shown}");
    assert!(shown.contains("refresh_row_marks("), "{shown}");
    assert!(body_in(results, "fn select_candidate(").contains("refresh_row_marks("));

    let fixtures: Vec<String> = sources("src/gui/editor/view", "rs")
        .iter()
        .flat_map(|file| crate::hits("ONE_FIXTURE", file, &["fn design_with_named_tiers("]))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(fixtures, ["src/gui/editor/view/test_designs.rs"]);
}

/// The ticks are read where the rows are marked: no request, stash or result carries a copy.
#[test]
fn no_request_carries_the_ticks() {
    let shipped = production_sources();
    let mut marking = callers(&shipped, &["apply_multi_selection("]);
    marking.dedup();
    assert_eq!(marking, ["src/gui/editor/view/tier_rows.rs"]);

    let carriers: Vec<String> = shipped
        .iter()
        .filter(|file| {
            let path = file.path();
            path.starts_with("src/gui/editor/auto_solve/")
                || [
                    "src/gui/editor/view/viewport/replan.rs",
                    "src/gui/editor/view/viewport.rs",
                    "src/gui/editor/frame_landing.rs",
                    "src/gui/editor/late_findings.rs",
                ]
                .contains(&path)
        })
        .filter(|file| file.code().contains("multi_selected"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(carriers, Vec::<String>::new());

    let kept_alive: Vec<String> = sources("tests/ui_harness", "rs")
        .iter()
        .filter(|file| file.code().contains("GROUP_KEEPER"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(kept_alive, Vec::<String>::new());
}

/// What one solve decides reaches the panel through one function, and the dashes of a design
/// that does not solve through another.
#[test]
fn the_results_of_a_solve_are_pushed_by_one_function() {
    let shipped = production_sources();
    let files = |form: &str| {
        let mut found = callers(&shipped, &[form]);
        found.sort();
        found.dedup();
        found
    };
    let panel = "src/gui/editor/view/panel.rs";
    let apply = "src/gui/editor/auto_solve/apply.rs";
    assert_eq!(
        files("push_solved_fields("),
        [panel, "src/gui/editor/view/solved_panel.rs"]
    );
    assert_eq!(files("push_unsolved_fields("), [apply, panel]);
    assert_eq!(
        callers(&shipped, &["set_preform_mm_texts("]),
        [panel, panel]
    );
    for item in ["fn push_solved_fields(", "fn push_unsolved_fields("] {
        assert!(body_in(panel, item).contains("set_preform_mm_texts("), "{item}");
    }
    let applied = source(apply).without_test_items(&[]).code();
    for again in ["proportions_texts(design)", "girdle_and_ratio_texts(design)"] {
        assert!(!applied.contains(again), "{again}");
    }
}

/// The Physics color section brings its lists up to date with the shared helper. The one model
/// it builds itself holds the host names.
#[test]
fn the_section_builds_no_list_of_its_own() {
    let file = source("src/gui/optics/physics_ui.rs");
    let built = crate::hits("ONE_SYNC", &file, &["ModelRc::new(VecModel::from("]);
    assert!(built.len() <= 1, "{built:?}");
    let helper = crate::hits("ONE_SYNC", &file, &["fn sync_model"]);
    assert!(helper.is_empty(), "{helper:?}");
}

/// What is wrong with the loop over the chart's levels in `file`: not exactly one loop, a loop
/// inside another one, or an element that is hidden by the column it belongs to.
fn level_loop_faults(file: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(file);
    let code = file.code();
    let lines: Vec<&str> = code.lines().collect();
    let blocks = tree.blocks();
    let header = |id: usize| {
        lines
            .get(blocks[id].line - 1)
            .map_or("", |line| line.trim_start())
    };
    let repeats = |id: usize| header(id).starts_with("for ");
    let over_levels: Vec<usize> = (0..blocks.len())
        .filter(|&id| repeats(id) && header(id).contains("in root.levels"))
        .collect();
    let mut faults = Vec::new();
    if over_levels.len() != 1 {
        faults.push(format!("{} loops over the levels", over_levels.len()));
    }
    for &id in &over_levels {
        if tree.ancestors(id).into_iter().any(repeats) {
            faults.push("the loop over the levels stands inside a loop".to_owned());
        }
    }
    for id in 0..blocks.len() {
        for binding in tree.bindings(id) {
            if binding.name == "visible" && binding.value.contains("column") {
                faults.push(format!("line {}: hidden by its column", binding.line));
            }
        }
    }
    faults
}

/// One element per level: the loop over the levels stands beside the loop over the columns.
#[test]
fn no_level_is_built_for_another_column() {
    let nested = "export component Old {\n    for col[i] in root.columns : Rectangle {\n        \
                  for lv in root.levels : Rectangle {\n            \
                  visible: lv.column == i;\n        }\n    }\n}\n";
    let sample = SourceText::new("ui/sample.slint", nested).expect("a Slint sample");
    assert_eq!(level_loop_faults(&sample).len(), 2);

    let chart = source("ui/components/material_editor/fermi_chart.slint");
    assert_eq!(level_loop_faults(&chart), Vec::<String>::new());
}
