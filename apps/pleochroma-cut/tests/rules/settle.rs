//! An action of the cutter settles the waiting edits before it reads the design, work nobody
//! asked for takes the quiet step only, the unsaved-changes question has one opener, and every
//! typed draft has an owner.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};

use crate::hits;

mod planner;
mod typed_drafts;
mod variant_forms;

/// One function or handler: its file below `src/` and the text its body starts after.
struct Action {
    file: &'static str,
    item: &'static str,
}

const fn action(file: &'static str, item: &'static str) -> Action {
    Action { file, item }
}

/// The calls of the full step.
const CALLS: &[&str] = &["drain_pending_edits(", "settle_edits(", "settle_in_place("];

const SETTLE: &str = "gui/editor/callbacks/tier_actions/settle.rs";
const MATERIALS: &str = "gui/editor/callbacks/tier_actions/materials_symmetry.rs";
const MATERIAL_ROW: &str = "gui/editor/callbacks/tier_actions/materials_symmetry/material_row.rs";
const SUGGESTION: &str = "gui/editor/callbacks/tier_actions/material_suggestion.rs";

/// Every function or handler that takes the full step.
const ACTIONS: &[Action] = &[
    action("gui/commands/run.rs", "fn copy_cutting_instructions("),
    action("gui/window_close.rs", "fn drained_document("),
    action("gui/tilt/video_export/direct.rs", "fn handle_start_video_export("),
    action("gui/tilt/video_export/mod.rs", "fn prepare_queued_video("),
    action("gui/render/render_export/wiring/start.rs", "fn start("),
    action("gui/render/render_export/wiring/start.rs", "fn folder_chosen("),
    action("gui/render_jobs/check_set.rs", "fn queue_check_set("),
    action("gui/render_jobs/capture_still.rs", "fn add_still_jobs("),
    action("gui/render_jobs/capture_still.rs", "fn folder_chosen("),
    action("gui/render_jobs/view/load.rs", "fn load_job_view("),
    action("gui/editor/stone_pattern.rs", ".on_edit_stone_pattern("),
    action("gui/editor/stone_pattern.rs", ".on_reset_stone_pattern("),
    action("gui/editor/stone_pattern.rs", ".on_apply_typical_pattern("),
    action("gui/editor/tier_table_model.rs", "fn offset_ticked("),
    action("gui/editor/explore/actions.rs", "fn start_run_with("),
    action("gui/editor/explore/apply.rs", "fn apply_selected("),
    action("gui/editor/explore/apply.rs", "fn keep_as_trial("),
    action("gui/editor/verdict/apply.rs", "fn fix_reason("),
    action("gui/editor/variants/actions.rs", "fn save("),
    action("gui/editor/variants/actions.rs", "fn open_variant("),
    action("gui/editor/variants/comparing.rs", "fn start_of("),
    action("gui/editor/render_color/lch.rs", "fn apply_design_color("),
    action("gui/editor/render_color/color_variants.rs", ".on_update_body_color_variant("),
    action("gui/editor/render_color/color_variants.rs", ".on_convert_to_nearest_variant("),
    action("gui/editor/render_color/color_variants/save.rs", "fn save_design_variant("),
    action("gui/editor/native_io/export.rs", "fn export_cutting_sheet("),
    action("gui/editor/native_io/export.rs", ".on_export_diagram("),
    action("gui/editor/native_io/export.rs", "fn export_edited_schedule("),
    action("gui/editor/native_io/save.rs", ".on_save_native("),
    action("gui/editor/native_io/save.rs", ".on_save_native_as("),
    action("gui/editor/native_io/save.rs", "fn save_to_approved("),
    action("gui/editor/native_io/open_native.rs", ".on_open_native("),
    action("gui/editor/native_io/open_native.rs", "fn open_recent_native_path("),
    action("gui/editor/native_io/open_commit.rs", "fn allows_replace("),
    action("gui/editor/native_io/save_finish.rs", "fn finish_save_decision("),
    action("gui/editor/manipulate/drag.rs", "fn begin("),
    action("gui/editor/manipulate/slice/keep.rs", "fn keep("),
    action("gui/editor/manipulate/meet_pick/input.rs", "fn accept_ring("),
    action("gui/editor/manipulate/meet_pick/input.rs", "fn clear_pick("),
    action("gui/editor/relation_ui/mod.rs", ".on_remove_relation("),
    action("gui/editor/cutting_mode/mod.rs", "fn open("),
    action("gui/editor/raw_text/mod.rs", "fn open("),
    action("gui/editor/raw_text/mod.rs", ".on_apply("),
    action("gui/editor/raw_text/mod.rs", ".on_revert("),
    action("gui/editor/trials/actions.rs", "fn keep_trial("),
    action("gui/editor/trials/actions.rs", "fn restore("),
    action("gui/editor/trials/actions.rs", "fn measure_pattern("),
    action("gui/editor/trials/actions.rs", "fn rescore_trials("),
    action("gui/editor/trials/actions.rs", "fn select("),
    action("gui/editor/trials/actions.rs", "fn compare("),
    action("gui/editor/trials/actions.rs", "fn set_as_baseline("),
    action("gui/editor/trials/actions.rs", "fn save_as_variant("),
    action("gui/editor/tune_panel/actions.rs", "fn nudge("),
    action("gui/editor/tune_panel/actions.rs", "fn jump_to_best("),
    action("gui/editor/tune_panel/actions.rs", "fn chart_clicked("),
    action("gui/editor/tune_panel/actions.rs", "fn pair_chosen("),
    action("gui/editor/tune_panel/actions.rs", "fn accept("),
    action("gui/editor/tune_panel/actions.rs", "fn revert_tier("),
    action("gui/editor/history_panel/mod.rs", "fn jump("),
    action("gui/editor/sweep/mod.rs", "fn open("),
    action("gui/editor/sweep/mod.rs", "fn run("),
    action("gui/editor/sweep/mod.rs", "fn use_selected("),
    action("gui/editor/sweep/control2d.rs", "fn run_2d("),
    action("gui/editor/sweep/control2d.rs", "fn use_cells("),
    action("gui/editor/sweep/control2d.rs", "fn refine("),
    action("gui/editor/compare/entries.rs", "fn try_open("),
    action("gui/editor/guide/perform/tier_action.rs", "fn drain("),
    action("gui/editor/callbacks/retarget_actions/apply.rs", ".on_apply("),
    action("gui/editor/callbacks/retarget_actions/proposal.rs", ".on_open("),
    action("gui/editor/callbacks/retarget_actions/snapshot.rs", ".on_snapshot_design("),
    action("gui/editor/callbacks/retarget_actions/snapshot.rs", ".on_compare_to_snapshot("),
    action("gui/editor/callbacks/solve_actions/adopt.rs", ".on_adopt_meet("),
    action("gui/editor/callbacks/solve_actions/batch_tilt.rs", "fn begin_batch_tilt_for_open_design("),
    action("gui/editor/callbacks/solve_actions/deep_solve_pin.rs", ".on_pin_verified_mast("),
    action("gui/editor/callbacks/solve_actions/deep_solve_run.rs", "fn begin_deep_solve_run("),
    action("gui/editor/callbacks/solve_actions/optimize_outcome.rs", ".on_optimize_apply("),
    action("gui/editor/callbacks/solve_actions/optimize_run.rs", "fn begin_tier_optimize_run("),
    action("gui/editor/callbacks/tier_actions/gear_remap.rs", ".on_gear_apply("),
    action("gui/editor/callbacks/tier_actions/gear_remap.rs", ".on_gear_remap_confirm("),
    action("gui/editor/callbacks/tier_actions/lifecycle.rs", ".on_solve("),
    action("gui/editor/callbacks/tier_actions/lifecycle.rs", "fn ready_to_apply("),
    action("gui/editor/callbacks/tier_actions/lifecycle.rs", ".on_unsaved_dialog_save("),
    action("gui/editor/callbacks/tier_actions/lifecycle/selection.rs", ".on_load_selected("),
    action("gui/editor/callbacks/tier_actions/lifecycle/selection.rs", "let open: OpenSelection"),
    action("gui/editor/callbacks/tier_actions/new_design.rs", "fn create_or_ask("),
    action("gui/editor/callbacks/tier_actions/nudge.rs", ".on_inline_set_angle("),
    action("gui/editor/callbacks/tier_actions/preform_forms.rs", "fn still_current("),
    action("gui/editor/callbacks/tier_actions/preform_forms.rs", "fn submit("),
    action("gui/editor/callbacks/tier_actions/surface.rs", "fn apply("),
    action("gui/editor/callbacks/tier_actions/surface.rs", ".on_facet_option_chosen("),
    action("gui/editor/callbacks/tier_actions/frosting.rs", "fn apply_finish_edit("),
    action("gui/editor/callbacks/tier_actions/frosting.rs", ".on_toggle_facet_frosted("),
    action("gui/editor/callbacks/tier_actions/facet_editing.rs", ".on_facet_remove("),
    action("gui/editor/callbacks/tier_actions/facet_editing.rs", ".on_facet_toggle_detach("),
    action("gui/editor/callbacks/tier_actions/facet_editing.rs", "fn add_facet("),
    action("gui/editor/callbacks/tier_actions/facet_editing.rs", "fn rotate_tier("),
    action("gui/editor/callbacks/tier_actions/facet_editing.rs", "fn setup_tier_mirror_indices_callback("),
    action("gui/editor/callbacks/tier_actions/adopt.rs", "fn setup_adopt_all_callback("),
    action("gui/editor/callbacks/tier_actions/adopt.rs", "fn setup_adopt_selected_callback("),
    action("gui/editor/callbacks/tier_actions/adopt.rs", "fn setup_pin_to_mast_callback("),
    action("gui/editor/callbacks/tier_actions/explore_commands/update.rs", "fn apply_now("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_remove_tier("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", "fn allows("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_duplicate_tier("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_move_tier("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_remove_multi_selected("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_toggle_detach("),
    action("gui/editor/callbacks/tier_actions/tier_crud.rs", ".on_complete_orbit("),
    action("gui/editor/callbacks/tier_actions/tier_generation.rs", "fn generate_series_now("),
    action(
        "gui/editor/callbacks/tier_actions/tier_generation.rs",
        ".on_mirror_tier_to_other_block(",
    ),
    action("gui/editor/callbacks/tier_actions/history.rs", ".on_undo("),
    action("gui/editor/callbacks/tier_actions/history.rs", ".on_redo("),
    action("gui/editor/ri_range/field.rs", "fn on_source_chosen("),
    action(MATERIAL_ROW, "fn setup_material_row_callbacks("),
    action(MATERIALS, "fn setup_apply_named_material_callback("),
    action(MATERIALS, "fn register_reference_variant("),
    action(MATERIALS, "fn setup_material_guess_set_callback("),
    action(MATERIALS, "fn setup_apply_symmetry_callback("),
    action(SUGGESTION, "fn setup_material_suggestion_accept_callback("),
    action("gui/render/stone_pose.rs", "fn setup_face_camera("),
    action("gui/render/stone_pose.rs", "fn setup_product_shot("),
    action("gui/render/design_lighting/writes.rs", "fn use_lighting_for_design("),
    action("gui/render/lighting_presets.rs", "fn setup_save_lighting_callback("),
];

/// Every action of the Color Pattern window that applies the open rename first.
const WINDOW_ACTIONS: &[Action] = &[
    action("gui/color_pattern/actions.rs", "fn act("),
    action("gui/color_pattern/actions.rs", "fn act_on_layer("),
    action("gui/color_pattern/actions.rs", "fn cancel("),
    action("gui/color_pattern/gallery_actions.rs", "fn open_gallery("),
    action("gui/color_pattern/gallery_actions.rs", "fn save_preset("),
    action("gui/color_pattern/save.rs", "fn store_pattern("),
    action("gui/color_pattern/picker.rs", "fn open("),
    action("gui/color_pattern/pointer_actions.rs", "fn pointer_down("),
    action("gui/color_pattern/wiring.rs", "fn work_at_risk("),
];

/// Whether the first call of `body` that reads or changes the session is preceded by the one
/// that applies the open rename.
fn renames_first(body: &str) -> bool {
    [
        "settle_typed(",
        "apply(",
        "act(",
        "with_session(",
        "present(",
    ]
    .iter()
    .filter_map(|call| {
        body.match_indices(call)
            .find(|&(at, _)| !body[..at].ends_with("fn "))
            .map(|(at, _)| (at, *call))
    })
    .min()
    .is_some_and(|(_, call)| call == "settle_typed(")
}

fn rename_faults(rows: &[Action]) -> Vec<String> {
    rows.iter()
        .filter(|row| {
            !body(&source(&format!("src/{}", row.file)), row.item)
                .is_some_and(|body| renames_first(&body))
        })
        .map(|row| format!("{}: {}", row.file, row.item))
        .collect()
}

#[test]
fn every_action_of_the_pattern_window_settles_the_open_rename_first() {
    assert_eq!(rename_faults(WINDOW_ACTIONS), Vec::<String>::new());
    assert!(!renames_first("{ present(host); settle_typed(host); }"));
    assert!(renames_first("{ rename::settle_typed(host); apply(host, a) }"));
    let gone = [action("gui/color_pattern/actions.rs", "fn nothing_here(")];
    assert_eq!(
        rename_faults(&gone),
        ["gui/color_pattern/actions.rs: fn nothing_here("]
    );
}

/// Every function that takes the quiet step: work nobody asked for at this moment, the commit
/// callbacks of typed fields, and the "Discard" answer.
const QUEUED_ONLY: &[Action] = &[
    action("gui/editor/native_io/autosave.rs", "fn due_now("),
    action("gui/editor/compare/entries.rs", "fn try_open("),
    action("gui/editor/native_io/save_finish.rs", "fn finish_save_decision("),
    action("gui/editor/callbacks/tier_actions/tier_form.rs", "fn allow_tier_form_commit("),
    action("gui/editor/callbacks/tier_actions/tier_annotations.rs", "fn commit_annotation("),
    action("gui/editor/callbacks/tier_actions/nudge.rs", "fn commit_tier_angle("),
    action(SETTLE, "fn discard_then_drain("),
    action("gui/editor/tune_panel/actions.rs", "fn commit_angle("),
    action("gui/editor/callbacks/tier_actions/viewport_material.rs", "fn setup_stone_width_callback("),
    action("gui/editor/callbacks/tier_actions/design_forms.rs", "fn setup_commit_specific_gravity_callback("),
    action(MATERIAL_ROW, "fn setup_commit_ri_override_callback("),
    action("gui/library/detail/planes.rs", "fn apply_reconstructed_planes("),
    action("gui/editor/callbacks/tier_actions/planned_stone.rs", "fn land_adoption("),
    action("gui/editor/callbacks/tier_actions/printed_proportions.rs", "fn commit_figure("),
    action("gui/editor/callbacks/tier_actions/design_sheet.rs", "fn commit_details("),
    action("gui/editor/ri_range/field.rs", "fn commit_end("),
    action("gui/render/look_angles.rs", "fn setup_look_angle_callbacks("),
    action("gui/render_jobs/view/load.rs", "fn land_load("),
];

/// Bodies in which `borrow` stands before the step and is not the editor state: file, item and
/// what is borrowed. Only the call is checked there.
const OTHER_BORROW: &[(&str, &str, &str)] = &[
    (
        "gui/editor/history_panel/mod.rs",
        "fn jump(",
        "the panel's own cell: the design of the row as the cutter saw it, read before the flush",
    ),
    (
        "gui/editor/raw_text/mod.rs",
        "fn open(",
        "the dialog's own cell: is it open already",
    ),
    (
        "gui/render_jobs/check_set.rs",
        "fn queue_check_set(",
        "the thread-local handles of the queue",
    ),
    (
        "gui/editor/sweep/mod.rs",
        "fn run(",
        "the dialog's own cell: whether a sweep is running",
    ),
    (
        "gui/editor/sweep/control2d.rs",
        "fn run_2d(",
        "the dialog's own cell: whether a sweep is running",
    ),
    (
        "gui/editor/sweep/control2d.rs",
        "fn refine(",
        "the dialog's own cell: whether a sweep is running",
    ),
];

/// Where the body of `item` starts in `code` and how many characters it has.
fn span(code: &str, item: &str) -> Option<(usize, usize)> {
    let at = code.find(item)?;
    let start = code[..at].chars().count();
    let mut depth = 0_usize;
    for (length, ch) in code[at..].chars().enumerate() {
        match ch {
            '{' => depth += 1,
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return Some((start, length + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// The code of `source` from the text `item` to the brace that closes the first `{` behind it;
/// comments and strings are blank. `None`: no such text.
#[must_use]
pub fn body(source: &SourceText, item: &str) -> Option<String> {
    let code = source.code();
    let (start, length) = span(&code, item)?;
    Some(code.chars().skip(start).take(length).collect())
}

/// The same characters with their strings.
#[must_use]
pub fn spoken_body(source: &SourceText, item: &str) -> Option<String> {
    let (start, length) = span(&source.code(), item)?;
    Some(source.code_and_strings().chars().skip(start).take(length).collect())
}

fn settles(body: &str) -> bool {
    CALLS.iter().any(|call| body.contains(call))
}

fn settles_first(body: &str) -> Result<(), &'static str> {
    let Some(at) = CALLS.iter().filter_map(|call| body.find(call)).min() else {
        return Err("never settles");
    };
    if body[..at].contains("borrow") {
        Err("borrows first")
    } else {
        Ok(())
    }
}

/// The shipped and unshipped modules of `src/` that are not test files of their own.
fn product_sources() -> Vec<SourceText> {
    sources("src", "rs")
        .into_iter()
        .filter(|file| {
            let path = file.path();
            !path.ends_with("tests.rs") && !path.contains("/tests/") && !path.ends_with("test_window.rs")
        })
        .collect()
}

/// The names of the functions in which `call` stands, without the definition of `call`.
fn enclosing(code: &str, call: &str) -> Vec<String> {
    code.match_indices(call)
        .filter_map(|(at, _)| {
            let before = &code[..at];
            if before.ends_with("fn ") {
                return None;
            }
            let name = &before[before.rfind("fn ")? + 3..];
            Some(
                name.chars()
                    .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn every_design_action_settles_before_it_borrows() {
    let sample = SourceText::new("a.rs", "fn a() { let s = \"}\"; b(); } fn c() {}")
        .unwrap_or_else(|| panic!("read sample"));
    let cut = body(&sample, "fn a(").expect("a is there");
    assert!(cut.contains("b();") && !cut.contains("\"}\""), "{cut}");
    let spoken = spoken_body(&sample, "fn a(").expect("a is there");
    assert!(spoken.contains("b();") && spoken.contains("\"}\""), "{spoken}");
    assert_eq!(body(&sample, "fn c(").as_deref(), Some("fn c() {}"));
    assert_eq!(body(&sample, "fn d("), None);
    assert_eq!(spoken_body(&sample, "fn d("), None);

    let samples = [
        ("{ if !drain_pending_edits(&ui) { return; } state.borrow(); }", Ok(()), true),
        ("{ match settle_edits(&ui) {} }", Ok(()), true),
        ("{ state.borrow(); drain_pending_edits(&ui); }", Err("borrows first"), true),
        ("{ state.try_borrow_mut(); drain_pending_edits(&ui); }", Err("borrows first"), true),
        ("{ weak.upgrade(); drain_pending_edits(&ui); state.borrow_mut(); }", Ok(()), true),
        ("{ state.borrow(); }", Err("never settles"), false),
    ];
    for (text, first, any) in samples {
        assert_eq!(settles_first(text), first, "{text}");
        assert_eq!(settles(text), any, "{text}");
    }

    let mut faults = Vec::new();
    for row in ACTIONS {
        let file = source(&format!("src/{}", row.file));
        let other = OTHER_BORROW
            .iter()
            .any(|&(name, item, _)| name == row.file && item == row.item);
        let fault = match body(&file, row.item) {
            None => Some("not found"),
            Some(body) if other => (!settles(&body)).then_some("never settles"),
            Some(body) => settles_first(&body).err(),
        };
        if let Some(fault) = fault {
            faults.push(format!("{}: {}: {fault}", row.file, row.item));
        }
    }
    for &(file, item, reason) in OTHER_BORROW {
        if reason.is_empty() || !ACTIONS.iter().any(|row| row.file == file && row.item == item) {
            faults.push(format!("{file}: {item}: a row of OTHER_BORROW without an action or a reason"));
        }
    }
    assert_eq!(faults, Vec::<String>::new());

    // These handlers can be asked while the editor state is held: none may panic on it.
    for file in [MATERIALS, MATERIAL_ROW, SUGGESTION] {
        let code = source(&format!("src/{file}")).code();
        assert!(!code.contains(".borrow_mut()"), "{file}: borrow_mut()");
    }

    let mut quiet = BTreeSet::new();
    let mut openers = BTreeSet::new();
    for file in product_sources() {
        let code = file.code();
        for name in enclosing(&code, "drain_queued_edits(") {
            quiet.insert((file.path().to_owned(), name));
        }
        for gone in ["try_drain_pending_edits", "CommitEffects"] {
            assert!(!code.contains(gone), "{}: {gone}", file.path());
        }
        if !hits("SETTLE", &file, &["set_unsaved_dialog_open(true)"]).is_empty() {
            openers.insert(file.path().to_owned());
        }
    }
    let allowed: BTreeSet<_> = QUEUED_ONLY
        .iter()
        .map(|row| {
            let name = row.item.trim_start_matches("fn ").trim_end_matches('(');
            (format!("src/{}", row.file), name.to_owned())
        })
        .collect();
    assert_eq!(quiet, allowed, "who takes the quiet step");
    assert_eq!(openers, BTreeSet::from([format!("src/{SETTLE}")]), "who opens the question");
}

/// A comparison settles the edits in its one door, and the callers name the open design
/// instead of copying it.
#[test]
fn only_the_door_of_a_comparison_settles_and_no_caller_copies_the_design() {
    for file in [
        "src/gui/editor/trials/actions.rs",
        "src/gui/editor/explore/actions.rs",
    ] {
        let compare = body(&source(file), "fn compare(").expect("compare is there");
        assert!(!compare.contains("state.design.clone()"), "{file}: {compare}");
    }
    let drains: Vec<String> = product_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/gui/editor/compare/"))
        .filter(|file| {
            let code = file.code();
            ["drain_pending_edits(", "drain_queued_edits("]
                .iter()
                .any(|drain| code.contains(drain))
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(drains, ["src/gui/editor/compare/entries.rs"]);
}

/// A change of place applies typed text itself, and the side panel's comments claim no
/// hand-over of their own.
#[test]
fn no_comment_promises_that_the_panel_hands_the_width_over() {
    let comments: Vec<String> = source("ui/components/design_panel.slint")
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let joined = comments.join(" ");
    let folded = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    for promise in ["by any way", "handed over"] {
        assert!(!folded.contains(promise), "{promise}: {folded}");
    }

    let state = source("ui/components/app/window_state.slint");
    let handler = body(&state, "changed active_tab").expect("the handler is there");
    assert!(handler.contains("TypedDrafts.settle_removed()"), "{handler}");
}

/// The offset, the note and the design details leave the panel and the picture to one function.
#[test]
fn only_the_shared_function_asks_for_the_picture() {
    for (name, item) in [
        ("tier_annotations", "fn commit_annotation("),
        ("design_sheet", "fn commit_details("),
    ] {
        let file = source(&format!("src/gui/editor/callbacks/tier_actions/{name}.rs"))
            .without_test_items(&[]);
        let cut = body(&file, item).unwrap_or_else(|| panic!("{item} is not there"));
        assert!(cut.contains("apply_and_refresh("), "{item}: {cut}");
        for own in ["submit_preview_replan(", "refresh_editor_panel"] {
            assert!(!cut.contains(own), "{item}: {own}");
        }
    }
}

/// The items of Trials and of the Tune view whose answer to the drain must end them.
const DRAINED_BY_TRIALS_AND_TUNE: &[(&str, &str)] = &[
    ("gui/editor/trials/actions.rs", "fn restore("),
    ("gui/editor/trials/actions.rs", "fn keep_trial("),
    ("gui/editor/trials/actions.rs", "fn measure_pattern("),
    ("gui/editor/trials/actions.rs", "fn rescore_trials("),
    ("gui/editor/trials/actions.rs", "fn select("),
    ("gui/editor/trials/actions.rs", "fn compare("),
    ("gui/editor/trials/actions.rs", "fn set_as_baseline("),
    ("gui/editor/trials/actions.rs", "fn save_as_variant("),
    ("gui/editor/tune_panel/actions.rs", "fn nudge("),
    ("gui/editor/tune_panel/actions.rs", "fn jump_to_best("),
    ("gui/editor/tune_panel/actions.rs", "fn chart_clicked("),
    ("gui/editor/tune_panel/actions.rs", "fn pair_chosen("),
    ("gui/editor/tune_panel/actions.rs", "fn accept("),
    ("gui/editor/tune_panel/actions.rs", "fn revert_tier("),
];

/// Whether the drain's answer ends the action of `item`.
fn a_refusal_ends(body: &str, item: &str) -> bool {
    let end = if item == "fn accept(" {
        "{ return false;"
    } else {
        "{ return;"
    };
    flat(body).contains(&format!(
        "if !crate::gui::editor::drain_pending_edits(ui) {end}"
    ))
}

#[test]
fn a_refused_settle_ends_the_tune_and_trial_actions() {
    let reports: Vec<String> = DRAINED_BY_TRIALS_AND_TUNE
        .iter()
        .filter(|&&(file, item)| {
            !body(&source(&format!("src/{file}")), item)
                .is_some_and(|body| a_refusal_ends(&body, item))
        })
        .map(|(file, item)| format!("{file}: {item}"))
        .collect();
    assert_eq!(reports, Vec::<String>::new());

    let ignored = "{ let _ = crate::gui::editor::drain_pending_edits(ui); }";
    assert!(!a_refusal_ends(ignored, "fn nudge("));
}

/// Whether `body` reads the partner, resets the combo, settles and looks the picked tier up, in
/// this order.
fn partner_is_read_first(body: &str) -> bool {
    let at: Vec<Option<usize>> = [
        ".partner(",
        "set_pair_index(0)",
        "drain_pending_edits(",
        "picked_now(",
    ]
    .iter()
    .map(|needle| body.find(needle))
    .collect();
    at.iter().all(Option::is_some) && at.is_sorted()
}

#[test]
fn the_partner_is_read_before_the_waiting_edits_are_applied() {
    let actions = source("src/gui/editor/tune_panel/actions.rs");
    let pair = body(&actions, "fn pair_chosen(").expect("pair_chosen is there");
    assert!(partner_is_read_first(&pair), "{pair}");

    let early = "{ drain_pending_edits(ui); hub.partner(0); set_pair_index(0); picked_now(ui); }";
    assert!(!partner_is_read_first(early));
}

/// What the actions of the trial card read the picked trial, the list and the open design's
/// identity with.
const TRIAL_READS: &[&str] = &["selected_trial(", "trial_of(", "choice(", "design_now("];

/// The entries of [`TRIAL_READS`] that stand in `body` before the typed note and the queued
/// edits were applied; every one that occurs when they never are.
fn reads_before_settle(body: &str) -> Vec<&'static str> {
    let settled = body.find("drain_pending_edits(").unwrap_or(usize::MAX);
    TRIAL_READS
        .iter()
        .copied()
        .filter(|read| body.find(read).is_some_and(|at| at < settled))
        .collect()
}

#[test]
fn the_trial_actions_settle_before_they_read_the_trial() {
    let actions = source("src/gui/editor/trials/actions.rs");
    for item in [
        "fn select(",
        "fn restore(",
        "fn compare(",
        "fn set_as_baseline(",
        "fn save_as_variant(",
    ] {
        let body = body(&actions, item).unwrap_or_else(|| panic!("{item} is not there"));
        assert_eq!(reads_before_settle(&body), Vec::<&str>::new(), "{item}");
    }

    let after = "{ if !drain_pending_edits(ui) { return; } let trial = selected_trial(ui); }";
    assert_eq!(reads_before_settle(after), Vec::<&str>::new());
    let before = "{ let trial = selected_trial(ui); if !drain_pending_edits(ui) { return; } }";
    assert_eq!(reads_before_settle(before), ["selected_trial("]);
    let never = "{ let over = design_now(&deps.state); hub.choice(1); }";
    assert_eq!(reads_before_settle(never), ["choice(", "design_now("]);
}

/// The settle calls of the Variants view and of the verdict's Fix, with what follows a refusal.
mod variants_and_fix {
    use super::body;
    use pleochroma_cut_test_support::app_source::source;
    use pleochroma_rules::flat;

    const ALWAYS: &str = "if !crate::gui::editor::drain_pending_edits(ui) { return; }";
    const WHEN_SHOWN: &str =
        "if shows_current && !crate::gui::editor::drain_pending_edits(ui) { return None; }";

    fn of(file: &str, item: &str) -> String {
        flat(&body(&source(file), item).expect("the function is in its file"))
    }

    /// The places among `bodies` that do not hold their line.
    fn missing<'a>(bodies: &[(&'a str, String, &str)]) -> Vec<&'a str> {
        bodies
            .iter()
            .filter(|(_, body, line)| !body.contains(line))
            .map(|(name, _, _)| *name)
            .collect()
    }

    #[test]
    fn a_comparison_of_two_saved_variants_settles_nothing() {
        let actions = "src/gui/editor/variants/actions.rs";
        let comparing = "src/gui/editor/variants/comparing.rs";
        let apply = "src/gui/editor/verdict/apply.rs";
        let found = missing(&[
            ("start_of", of(comparing, "fn start_of("), WHEN_SHOWN),
            ("open_variant", of(actions, "fn open_variant("), ALWAYS),
            ("save", of(actions, "fn save("), ALWAYS),
            ("fix_reason", of(apply, "fn fix_reason("), ALWAYS),
        ]);
        assert_eq!(found, Vec::<&str>::new());
        for item in ["fn fix_reason(", "fn start("] {
            assert!(!of(apply, item).contains(".borrow()"), "{item}");
        }

        let without_condition =
            "if !crate::gui::editor::drain_pending_edits(ui) { return None; }".to_owned();
        let answer_thrown_away = "crate::gui::editor::drain_pending_edits(ui);".to_owned();
        assert_eq!(
            missing(&[
                ("condition", without_condition, WHEN_SHOWN),
                ("answer", answer_thrown_away, ALWAYS),
            ]),
            vec!["condition", "answer"]
        );
    }
}
