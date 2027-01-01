//! Every action of the Rough Planner applies what is typed before it starts.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::SourceText;

use super::body;

/// A function or handler of the Rough Planner and the call that applies what is typed there.
struct PlannerAction {
    file: &'static str,
    item: &'static str,
    call: &'static str,
}

const fn planner(file: &'static str, item: &'static str, call: &'static str) -> PlannerAction {
    PlannerAction { file, item, call }
}

const INPUTS: &str = "settle_inputs(";
const ANSWER: &str = "settle_or_answer(";
const PANEL: &str = "gui/rough_plan/axis/panel.rs";
const EDITING: &str = "gui/rough_plan/editing.rs";
const INTERACTION: &str = "gui/rough_plan/view/interaction.rs";

/// Every function of the Rough Planner that applies the typed text before it starts.
const PLANNER_ACTIONS: &[PlannerAction] = &[
    planner("gui/rough_plan/run/start.rs", "fn prepare(", INPUTS),
    planner("gui/rough_plan/saved/save/window.rs", "fn begin_save(", INPUTS),
    planner("gui/rough_plan/saved/save/window.rs", "fn confirm_save(", INPUTS),
    planner("gui/rough_plan/carat.rs", "fn fit_to_weight(", INPUTS),
    planner(EDITING, "fn add_cut(", ANSWER),
    planner(EDITING, "fn cut_faces_changed(", ANSWER),
    planner(EDITING, "fn undo_shape(", ANSWER),
    planner(EDITING, "fn redo_shape(", ANSWER),
    planner(EDITING, "fn set_base(", ANSWER),
    planner(EDITING, "fn new_model(", ANSWER),
    planner(EDITING, "fn remove_cut(", "settle_typed_leaving("),
    planner("gui/rough_plan/obj_import.rs", "fn start(", ANSWER),
    planner("gui/rough_plan/obj_import.rs", "fn rescan(", ANSWER),
    planner("gui/rough_plan/inclusions.rs", "fn start_add(", ANSWER),
    planner("gui/rough_plan/inclusions.rs", "fn remove(", ANSWER),
    planner(PANEL, "fn make_set(", ANSWER),
    planner(PANEL, "fn make_unknown(", ANSWER),
    planner(PANEL, "fn pick_start(", ANSWER),
    planner(PANEL, "fn fit_length(", ANSWER),
    planner(PANEL, "fn from_zones(", ANSWER),
    planner("gui/rough_plan/axis/rules.rs", "fn rule_edit(", ANSWER),
    planner("gui/rough_plan/axis/stone.rs", "fn stone_action(", ANSWER),
    planner(
        "gui/rough_plan/view/mod.rs",
        "model.on_select_result(",
        ANSWER,
    ),
    planner(
        "gui/rough_plan/view/mod.rs",
        "model.on_select_group(",
        ANSWER,
    ),
    planner(INTERACTION, "fn perform_add(", ANSWER),
    planner(INTERACTION, "fn select_stone(", ANSWER),
    planner(INTERACTION, "fn clear_group(", ANSWER),
    planner("gui/rough_plan/saved/open.rs", "fn open_saved(", ANSWER),
    planner(
        "gui/rough_plan/saved/transfer.rs",
        "fn import_saved(",
        ANSWER,
    ),
    planner(
        "gui/rough_plan/editor_link.rs",
        "fn open_in_editor(",
        ANSWER,
    ),
];

#[test]
fn every_action_of_the_planner_applies_the_typed_text_first() {
    let missing: Vec<String> = PLANNER_ACTIONS
        .iter()
        .filter(|row| {
            !body(&source(&format!("src/{}", row.file)), row.item)
                .is_some_and(|body| body.contains(row.call))
        })
        .map(|row| format!("{}: {}", row.file, row.item))
        .collect();
    assert_eq!(missing, Vec::<String>::new());

    let sample = SourceText::new("a.rs", "fn a() {\n    // settle_or_answer(host)\n    b();\n}")
        .unwrap_or_else(|| panic!("read sample"));
    assert!(!body(&sample, "fn a(").is_some_and(|body| body.contains(ANSWER)));
}
