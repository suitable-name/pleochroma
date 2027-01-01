//! Click-through passes of the secondary windows: the Rough Planner, the Rig and Locate windows
//! and the Compare window. It also registers the `states_more.rs` states. The Rough Color wizard
//! states are in `windows_reach.rs`.
//!
//! Proves: in each state every enabled control of the window is pressed once and every field
//! touched, without a panic, an unexpected file dialog or an error toast. The Rough Planner
//! states are a finished plan, saved plans, the question rows, the excluded list, a mesh-like
//! rough and a block with typed inclusions; the Rig and Locate states a stored rig (the Rig and
//! Calibrate tabs); the Compare state the split view with the Zones (ASET-style) row.
//!
//! The engine is the overlay one with `smoke::COMMON_DENY`, so the destructive pills (Delete, Remove,
//! Replace, Discard) are pressed too: the profile is rebuilt after every visible change. A press
//! that closes the window is the control doing its job (`scope_may_close`, views named
//! `Window/<state>`).

use super::{
    super::{Piece, existing_install, planner_runs::open_ready_planner},
    overlay_states::{press_until, shows, strings},
    overlays, setups, state_pieces, states_more,
    windows_reach::{WindowScope, plan_block, press_to_show, run_window, run_window_scoped, save_plan},
};
use crate::{
    scenarios::compare_windows::comparison_shown,
    support::{
        Ctx, HarnessApp, Profile, SecondaryWindow, SettingsSeed,
        app::{pump, wait_until},
        driving, reach,
        smoke::DenyRule,
    },
};
use pleochroma_cut::{
    BaselineModel, CompareModel, RoughFinding, RoughPlanModel,
    harness_effects::judges::baseline::baseline_was_set,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::backend::wait_until_labeled;

/// The pieces of this file: one `overlay:more-*:<state>` piece per main-window state and one
/// `window:<name>:<state>` piece per secondary-window state.
pub fn pieces() -> Vec<Piece> {
    let mut all = Vec::new();
    all.extend(state_pieces(
        "more-dialogs",
        existing_install,
        states_more::dialog_states,
    ));
    all.extend(state_pieces(
        "more-library",
        existing_install,
        states_more::library_states,
    ));
    all.extend(state_pieces(
        "more-panels",
        existing_install,
        states_more::panel_states,
    ));
    for (index, label) in PLANNER_STEP_LABELS.iter().enumerate() {
        all.push(Piece::new(
            format!("window:planner:{label}"),
            existing_install,
            move |ctx| planner_step_pass(ctx, index),
        ));
    }
    all.push(Piece::new(
        format!("window:planner:{PLANNER_MESH_LABEL}"),
        existing_install,
        planner_mesh_pass,
    ));
    all.push(Piece::new(
        format!("window:planner:{PLANNER_BLOCK_INCLUSIONS_LABEL}"),
        existing_install,
        planner_block_inclusions_pass,
    ));
    for (index, (label, _, _, _)) in RIG_PASSES.iter().enumerate() {
        all.push(Piece::new(
            format!("window:rig-locate:{label}"),
            existing_install,
            move |ctx| rig_pass(ctx, index),
        ));
    }
    all.push(Piece::new(
        "window:compare:split view",
        existing_install,
        compare_split,
    ));
    all
}

/// Presses `button` in the Rough Planner and waits until the control `then` is on screen.
fn press_planner(app: &HarnessApp, button: &str, then: &str) -> Result<(), String> {
    press_to_show(
        app,
        SecondaryWindow::RoughPlanner,
        Control::named(button),
        then,
    )
}

// ---------------------------------------------------------------------------------------------
// Rough Planner
// ---------------------------------------------------------------------------------------------

/// The library, then the planner open with its materials listed.
fn planner_ready(app: &mut HarnessApp, profile: &Profile) -> Result<(), String> {
    let seed = SettingsSeed::ExistingInstall;
    overlays::launch_library(app, profile, &seed)?;
    open_ready_planner(app)?;
    Ok(())
}

/// The first planner step that needs no plan (see [`planner_step`]).
const PLAN_FREE_FROM: u8 = 10;

/// The name of the first design of layout `result`, which names the design card's menu button
/// ("Menu of <name>").
fn first_design_name(model: &RoughPlanModel<'_>, result: usize) -> Option<String> {
    model
        .get_results()
        .row_data(result)
        .and_then(|layout| layout.groups.row_data(0))
        .map(|group| group.name.to_string())
}

/// The name of the first saved plan.
fn first_saved_plan(model: &RoughPlanModel<'_>) -> Result<String, String> {
    model
        .get_saved_plans()
        .row_data(0)
        .map(|plan| plan.name.to_string())
        .ok_or_else(|| "no saved plan is listed".to_owned())
}

/// Saves every planner result and shows the Saved Plans tab once it lists the plan.
fn saved_plans_tab(model: &RoughPlanModel<'_>) -> Result<(), String> {
    save_plan()?;
    model.set_results_tab(1);
    // The list is read back from the library on a worker after the save.
    reach(
        "the saved plans list shows the plan",
        Duration::from_secs(10),
        || model.get_saved_plans().row_count() > 0,
    )?;
    pump(250);
    Ok(())
}

/// Presses the "..." menu button of the first saved plan, then the entry `entry` of its menu.
///
/// `then` is the control that entry brings (the rename field, the delete question). With `None`
/// the entry opens the plan, and the opened plan's banner is waited for.
fn saved_plan_menu(
    app: &HarnessApp,
    model: &RoughPlanModel<'_>,
    entry: &str,
    then: Option<&str>,
) -> Result<(), String> {
    let plan = first_saved_plan(model)?;
    press_planner(app, &format!("Menu of {plan}"), entry)?;
    if let Some(then) = then {
        press_planner(app, entry, then)
    } else {
        let button = Control::named(entry).in_window(SecondaryWindow::RoughPlanner);
        let credit = driving::press(app, button)?;
        let opened = reach(
            "the opened plan shows its banner",
            Duration::from_secs(15),
            || !model.get_loaded_banner().is_empty(),
        );
        credit.judge(opened.is_ok());
        opened
    }
}

/// The Plan Settings step with a mesh-like rough's "Scan Plan Time Limit" field shown (set
/// directly: Rust pushes the flags after a mesh file dialog, which has no file here).
fn scan_time_limit(model: &RoughPlanModel<'_>) -> Result<(), String> {
    model.set_locate_possible(true);
    model.set_time_limit_applies(true);
    model.set_open_step(3);
    reach(
        "the Scan Plan Time Limit field is shown",
        Duration::from_secs(5),
        || {
            overlays::secondary_view(SecondaryWindow::RoughPlanner)
                .is_some_and(|view| view.has("Scan Plan Time Limit (s)"))
        },
    )
}

/// The planner states 10 to 13, none of which needs a plan.
fn plan_free_step(
    app: &HarnessApp,
    model: &RoughPlanModel<'_>,
    step: u8,
) -> Result<(), String> {
    match step {
        10 => scan_time_limit(model),
        // The Crystal Axis step of a sapphire block with its axis set, and the Find the Axis menu.
        11 => {
            super::planner_axis::axis_set(model)?;
            model.set_open_step(1);
            pump(250);
            press_planner(app, "Find the Axis", "Align to Face")
        }
        // The Shape Cuts step with one edge cut, and the menu of the edge it sits on.
        12 => {
            model.invoke_set_base(0);
            model.set_rough_x("40".into());
            model.set_rough_y("30".into());
            model.set_rough_z("25".into());
            model.invoke_base_field_committed();
            if model.get_open_step() != 2 {
                let step = if model.get_axis_available() { "Step 3: Shape Cuts" } else { "Step 2: Shape Cuts" };
                press_planner(app, step, "+Edge")?;
            }
            press_planner(app, "+Edge", "Edge of the Cut")?;
            if model.get_selected_cut() != 0
                || model.get_cuts().row_data(0).is_none_or(|cut| cut.kind != 0)
            {
                return Err("Add Edge did not select the new edge cut".to_owned());
            }
            let edge = model.get_edge_options().row_data(1)
                .ok_or("the cut offers no second edge")?;
            press_planner(app, "Edge of the Cut", &edge)
        }
        // A scan card with an import report (set directly: the file dialog has no file here),
        // the layer toggles of the scan and the scan's "..." menu.
        _ => scan_card(app, model),
    }
}

/// Opens the rule of the design in the selected planner result.
fn open_design_rule(app: &HarnessApp, model: &RoughPlanModel<'_>) -> Result<(), String> {
    const DONE: &str = "Done with the Orientation Rule of This Design";
    const KIND: &str = "Kind of Orientation Rule";
    let name = super::planner_axis::design_selected_with_axis(model)?;
    let entry = model.get_design_rule_entry();
    let menu = format!("Menu of {name}");
    press_planner(app, &menu, "Orientation Rule...")?;
    press_planner(app, "Orientation Rule...", DONE)?;
    press_to_show(
        app,
        SecondaryWindow::RoughPlanner,
        Control::named("Set")
            .role(uiprobe::AccessibleRole::RadioButton)
            .inside_component("DesignRule"),
        KIND,
    )?;
    if model.get_design_rule_entry() != entry || model.get_design_rule_choice() != 2 {
        return Err(format!("the new rule does not belong to {name:?} (entry {entry})"));
    }
    let which = SecondaryWindow::RoughPlanner;
    let done = driving::press(app, Control::named(DONE).inside_component("DesignRule").in_window(which))?;
    let closed = reach("Done closes this design's rule", Duration::from_secs(5), || {
        overlays::secondary_view(which).is_some_and(|view| !view.has(DONE))
    });
    done.judge(closed.is_ok());
    closed?;
    // The pass sees the actual open editor with its custom rule controls.
    press_planner(app, &menu, "Orientation Rule...")?;
    press_planner(app, "Orientation Rule...", KIND)
}

/// What `step` of the planner states does. Steps before [`PLAN_FREE_FROM`] and the saved-plan
/// step first plan a block; the others need no plan. Folded parts of the window (a closed step, a
/// menu) build no controls, so the states open them: a step with `open_step`, a menu with a press
/// of its button.
fn planner_step(app: &mut HarnessApp, profile: &Profile, step: u8) -> Result<(), String> {
    let needs_plan = step < PLAN_FREE_FROM || step == SAVED_OPEN_STEP;
    planner_ready(app, profile)?;
    if needs_plan {
        plan_block(2)?;
    }
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    match step {
        // The result list with one layout selected (the view toggles, the legend).
        1 => {
            model.invoke_select_result(0);
            model.set_view_mode(1);
            reach("the first layout is selected", Duration::from_secs(5), || {
                model.get_selected_result() == 0
            })?;
        }
        // Cuts of every kind, one undone so Redo is enabled; the Shape Cuts step is open.
        2 => {
            model.set_open_step(2);
            for kind in 0..4 {
                model.invoke_add_cut(kind);
                pump(150);
            }
            model.invoke_undo_shape();
            if !model.get_can_undo() {
                return Err("four cuts and one Undo leave nothing to undo".to_owned());
            }
        }
        // Planning again over results that were not saved asks whether to replace them.
        3 => {
            model.invoke_plan();
            reach("the replace question opens", Duration::from_secs(10), || {
                model.get_confirm_replace_open()
            })?;
        }
        // The name row of a save.
        4 => {
            model.invoke_begin_save(false);
            reach("the name row is open", Duration::from_secs(5), || {
                model.get_save_name_open()
            })?;
        }
        // The replace-saved-plan question.
        5 => overwrite_question(&window)?,
        // The Saved Plans tab, plain / with Rename open / with the Delete question asking.
        6..=8 => {
            saved_plans_tab(&model)?;
            if step == 7 {
                let field = format!("New Name of {}", first_saved_plan(&model)?);
                saved_plan_menu(app, &model, "Rename", Some(&field))?;
            } else if step == 8 {
                saved_plan_menu(app, &model, "Delete", Some("Yes, Delete"))?;
            }
        }
        // The "..." menu of a design card: the layout is selected and its menu is open.
        9 => {
            // With a stored rough color the menu also offers Use Color.
            window
                .global::<pleochroma_cut::Zoning>()
                .set_colour_available(true);
            model.invoke_select_result(0);
            pump(300);
            let name = first_design_name(&model, 0)
                .ok_or("the plan's first layout names no design")?;
            press_planner(app, &format!("Menu of {name}"), "Orientation Rule...")?;
        }
        // The states from the Plan Settings step to the scan card need no plan.
        10..=13 => plan_free_step(app, &model, step)?,
        // The Saved Plans tab with the "Open" entry of the first plan's menu pressed (it opens the
        // plan and brings the Layouts tab back).
        SAVED_OPEN_STEP => {
            saved_plans_tab(&model)?;
            saved_plan_menu(app, &model, "Open", None)?;
        }
        // A sapphire block planned with its axis set and a design selected: the design card
        // menu with "Orientation Rule..." enabled, pressed (the design's rule editor opens).
        DESIGN_RULE_STEP => {
            open_design_rule(app, &model)?;
        }
        _ => {}
    }
    pump(300);
    Ok(())
}

/// A scan whose convex outline the planner works on, with a repaired hole that has a place, a
/// problem that has none, the layer toggles of a scan and the card's menu open. Set directly,
/// because Rust pushes these after a mesh file dialog, which has no file here.
fn scan_card(app: &HarnessApp, model: &RoughPlanModel<'_>) -> Result<(), String> {
    model.set_base_kind(3);
    model.set_scan_card_shown(true);
    model.set_scan_can_reread(true);
    model.set_scan_file("harness_scan.stl".into());
    model.set_scan_stats("48,212 triangles \u{b7} 1 cavity".into());
    model.set_scan_size_text("30.1 \u{d7} 58.7 \u{d7} 21.4 mm".into());
    model.set_scan_verdict(1);
    model.set_scan_verdict_text("its convex outline".into());
    model.set_scan_refusal_file("other_scan.stl".into());
    model.set_scan_refusal_text("The file has no triangles.".into());
    model.set_scan_findings(ModelRc::new(VecModel::from(vec![
        RoughFinding {
            level: 2,
            text: "Filled 2 holes".into(),
            detail: "The planner works on the repaired mesh.".into(),
            has_place: true,
        },
        RoughFinding {
            level: 3,
            text: "The scan crosses itself".into(),
            detail: "The planner uses its convex outline instead.".into(),
            has_place: false,
        },
    ])));
    model.set_show_outline(true);
    harness_support::queue_picker_cancel();
    harness_support::queue_picker_cancel();
    pump(300);
    press_planner(app, "Scan Menu", "Re-read")
}

/// Saves a plan, then saves again under the same name until the replace question is open.
/// A missing saved row or a replace question that never opened is the state's failure, not a
/// pass.
fn overwrite_question(window: &pleochroma_cut::RoughPlannerWindow) -> Result<(), String> {
    save_plan()?;
    let model = window.global::<RoughPlanModel>();
    // The list is read back from the library on a worker after the save.
    reach(
        "the saved plans list shows the plan",
        Duration::from_secs(10),
        || model.get_saved_plans().row_count() > 0,
    )?;
    let Some(taken) = model.get_saved_plans().row_data(0).map(|row| row.name) else {
        return Err(
            "the plan was not saved: the saved plans list shows no row to replace".to_owned(),
        );
    };
    model.invoke_begin_save(false);
    pump(150);
    model.set_save_name(taken);
    model.invoke_confirm_save();
    if !wait_until_labeled("planner-overwrite", Duration::from_secs(10), || {
        model.get_confirm_overwrite_open()
    }) {
        return Err(
            "the replace question did not open within 10 s after saving under the same name"
                .to_owned(),
        );
    }
    Ok(())
}

/// A mesh-like rough without an inclusion: an inclusion there needs a mesh file.
///
/// The controls of an imported mesh (inclusions, the scan time limit, locate) are set directly,
/// because Rust pushes these flags after the mesh file dialog, which has no file here. The
/// excluded list and the weighed cylinder are states of `windows_reach.rs`.
fn planner_mesh(app: &mut HarnessApp, profile: &Profile) -> Result<(), String> {
    planner_ready(app, profile)?;
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    model.set_inclusions_possible(true);
    model.set_locate_possible(true);
    harness_support::queue_picker_cancel();
    harness_support::queue_picker_cancel();
    pump(300);
    Ok(())
}

/// A block with a sphere in it and the form open on Ellipsoid.
///
/// The sphere is added the way Add Inclusion does. The Locate controls stay hidden: a block has
/// no mesh to trace photos through. Add with the Y and Z sizes empty is refused on the error line
/// and changes nothing; a mesh file kind would open the file dialog, which is cancelled.
fn planner_block_inclusions(app: &mut HarnessApp, profile: &Profile) -> Result<(), String> {
    planner_ready(app, profile)?;
    let window =
        harness_support::rough_planner_window().ok_or("the Rough Planner window is not there")?;
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    pump(250);
    overlays::passes::add_sphere(&model)?;
    model.set_inclusion_kind_index(2);
    harness_support::queue_picker_cancel();
    pump(300);
    // The new-inclusion form (its kind box and Position X/Y/Z) folds open from this button.
    press_planner(app, "Add an Inclusion", "Position X (mm)")
}

/// The planner states (`planner_step`) by step number. Steps from `PLAN_FREE_FROM` on need no
/// plan, except the saved-plan step.
const PLANNER_STEP_LABELS: [&str; 16] = [
    "result list",
    "layout selected",
    "cuts of every kind",
    "replace question",
    "save name row",
    "replace saved plan question",
    "saved plans",
    "saved plan, rename",
    "saved plan, delete",
    "design card menu",
    "plan settings step",
    "crystal axis step, find menu",
    "shape cuts step, edge menu",
    "scan card and report",
    "saved plan, open entry",
    "design card menu, orientation rule",
];

/// The step of the state that presses the saved plan menu's "Open" (it needs a plan, though it
/// sits after the plan-free steps).
const SAVED_OPEN_STEP: u8 = 14;

/// The step of the state that sets the crystal axis, plans and presses a design card menu's
/// "Orientation Rule..." (it plans by itself, after the axis).
const DESIGN_RULE_STEP: u8 = 15;

/// The planner state that needs no plan (`planner_mesh`).
const PLANNER_MESH_LABEL: &str = "mesh-like rough";

/// The planner state of a block with the typed-inclusion controls (`planner_block_inclusions`).
const PLANNER_BLOCK_INCLUSIONS_LABEL: &str = "block with typed inclusions";

/// The pass of `PLANNER_STEP_LABELS[index]`.
fn planner_step_pass(ctx: &mut Ctx<'_>, index: usize) {
    let profile: &Profile = ctx.profile;
    let step = u8::try_from(index).expect("the label list is far shorter than 256 entries");
    let mut prepare = |app: &mut HarnessApp| planner_step(app, profile, step);
    let scope = match step {
        9 => WindowScope::Menu("Design Menu"),
        13 => WindowScope::Menu("Scan Menu"),
        _ => WindowScope::Window,
    };
    run_window_scoped(
        ctx,
        SecondaryWindow::RoughPlanner,
        PLANNER_STEP_LABELS[index],
        false,
        &[],
        scope,
        &mut prepare,
    );
}

/// The pass of the mesh-like rough.
fn planner_mesh_pass(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let mut prepare = |app: &mut HarnessApp| planner_mesh(app, profile);
    run_window(
        ctx,
        SecondaryWindow::RoughPlanner,
        PLANNER_MESH_LABEL,
        false,
        &[],
        &mut prepare,
    );
}

/// The pass of the block with typed inclusions.
fn planner_block_inclusions_pass(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let mut prepare = |app: &mut HarnessApp| planner_block_inclusions(app, profile);
    run_window(
        ctx,
        SecondaryWindow::RoughPlanner,
        PLANNER_BLOCK_INCLUSIONS_LABEL,
        false,
        &[],
        &mut prepare,
    );
}

// ---------------------------------------------------------------------------------------------
// Rig and Locate
// ---------------------------------------------------------------------------------------------

/// Locate window from the planner, then the Rig window from Locate with one rig stored.
fn rig_prepare(app: &HarnessApp, tab: i32, ortho: bool) -> Result<(), String> {
    overlays::open_planner(app)?;
    pump(300);
    harness_support::rough_planner_window()
        .ok_or("the Rough Planner window is not there")?
        .global::<RoughPlanModel>()
        .invoke_locate_inclusion();
    if !overlays::wait_open(SecondaryWindow::Locate) {
        return Err("the Locate window did not open".to_owned());
    }
    harness_support::locate_window()
        .ok_or("the Locate window is not there")?
        .invoke_edit_rigs();
    if !overlays::wait_open(SecondaryWindow::Rig) {
        return Err("the Rig window did not open".to_owned());
    }
    let rig = harness_support::rig_window().ok_or("the Rig window is not there")?;
    rig.invoke_new_rig();
    pump(200);
    rig.set_name_text("Harness rig".into());
    rig.invoke_save_rig();
    // An earlier pass stored the rig of this name: "Replace Rig".
    if rig.get_question_open() {
        rig.invoke_question_no();
    }
    if !wait_until(Duration::from_secs(10), || {
        rig.get_rig_names().row_count() > 0
    }) {
        return Err("the rig was not stored within 10 s".to_owned());
    }
    rig.set_tab(tab);
    rig.set_gen_ortho(ortho);
    harness_support::queue_picker_cancel();
    harness_support::queue_picker_cancel();
    pump(250);
    Ok(())
}

/// The Rig / Locate passes: label, window, Rig tab, parallel projection.
const RIG_PASSES: [(&str, SecondaryWindow, i32, bool); 4] = [
    ("rig tab, one rig", SecondaryWindow::Rig, 0, false),
    (
        "rig tab, parallel projection",
        SecondaryWindow::Rig,
        0,
        true,
    ),
    ("calibrate tab", SecondaryWindow::Rig, 1, false),
    ("one rig stored", SecondaryWindow::Locate, 0, false),
];

/// The pass of `RIG_PASSES[index]`.
fn rig_pass(ctx: &mut Ctx<'_>, index: usize) {
    let (label, which, tab, ortho) = RIG_PASSES[index];
    let mut prepare = |app: &mut HarnessApp| rig_prepare(app, tab, ortho);
    run_window(ctx, which, label, true, &[], &mut prepare);
}

// ---------------------------------------------------------------------------------------------
// Compare
// ---------------------------------------------------------------------------------------------

fn compare_split(ctx: &mut Ctx<'_>) {
    let profile: &Profile = ctx.profile;
    let none: &'static [DenyRule] = &[];
    let mut prepare = |app: &mut HarnessApp| -> Result<(), String> {
        let seed = SettingsSeed::ExistingInstall;
        overlays::launch_library(app, profile, &seed)?;
        let ui = app.ui().clone_strong();
        let editor = ui.global::<pleochroma_cut::EditorModel>();
        editor.invoke_load_selected();
        if !wait_until(Duration::from_secs(10), || editor.get_has_design()) {
            return Err("the selected design did not load within 10 s".to_owned());
        }
        setups::wait_compare_source(&ui)?;
        let baseline = ui.global::<BaselineModel>();
        let opened_label = baseline.get_label();
        let set = Control::named("Set as Baseline").inside_labelled("Baseline Menu");
        press_until(app, Control::named("Baseline"), "the Baseline menu is open", || shows(app, set))?;
        press_until(app, set, "the baseline just set replaced the opening baseline", || {
            let label = baseline.get_label();
            label != opened_label && baseline_was_set(&label, editor.get_has_snapshot())
        })?;
        setups::open_held_comparison(&ui)
            .map_err(|message| format!("the compare window did not open: {message}"))?;
        let window = harness_support::compare_window().ok_or("the Compare window is not there")?;
        let compare = window.global::<CompareModel>();
        // The background solve lands later and rewrites `can_keep`, the figures and the tilt
        // flags; the properties below are set only after its result is shown, or they would be
        // overwritten (the strip, hence the tilt button, shows only with figure rows). A
        // comparison that does not solve is a fault of the app.
        reach("the current comparison solves both sides of the same stone", Duration::from_secs(40), || {
            comparison_shown() && harness_support::comparison_unsettled().is_none()
                && compare.get_before_image().to_rgba8()
                    .zip(compare.get_after_image().to_rgba8())
                    .is_some_and(|(before, after)| before.as_bytes() == after.as_bytes())
        })?;
        // The Zones (ASET-style) row sits under the figure rows; it holds two bars and the
        // change, no control, and a lighting footnote joins the table with it.
        compare.set_has_aset(true);
        compare.set_aset_before(ModelRc::new(VecModel::from(vec![44.0, 19.0, 33.0, 4.0])));
        compare.set_aset_after(ModelRc::new(VecModel::from(vec![44.0, 19.0, 16.0, 21.0])));
        compare.set_aset_change("Blue -17, Dark +17".into());
        // Retarget and Optimize alone offer to apply, so the reason is cleared here. The window
        // offers only Close: the pane of the main window alone reads the property, and
        // setting it here must add no control.
        compare.set_keep_problem("".into());
        compare.set_tilt_done(false);
        compare.set_mode_index(1);
        compare.set_reference_options(strings(&["Current design", "Harness variant"]));
        compare.set_reference_available(true);
        compare.set_tilt_available(true);
        compare.set_tilt_running(true);
        compare.set_tilt_progress(0.4);
        pump(300);
        Ok(())
    };
    run_window(
        ctx,
        SecondaryWindow::Compare,
        "split view, flags of the main window, tilt running",
        false,
        none,
        &mut prepare,
    );
}

