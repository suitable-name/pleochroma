//! Refused background jobs of the Rough Planner and of the Locate and Rig windows it opens.

use super::fixtures::{CUBE, material_index, round_lesson_fixture, set_block_sizes};
use super::super::{CAUSE, Row, STEP_BOUND, run_row};
use crate::support::Ctx;
use pleochroma_cut::{
    EditorModel, MainWindow, MessageModel, RoughPlanModel, RoughPlannerWindow, ViewportModel,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::{
    cell::Cell,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
};

pub(super) fn planner_window(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<RoughPlannerWindow> {
    ui.global::<RoughPlanModel>().invoke_open();
    ctx.wait_for("the Rough Planner opens", STEP_BOUND, || {
        harness_support::rough_planner_window().is_some()
    })
    .then(harness_support::rough_planner_window)
    .flatten()
}

pub(super) fn a_refused_planner_setup_can_be_retried(ctx: &mut Ctx<'_>) {
    const MATERIAL: &str = "Refusal Test Quartz";
    const WARNING: &str = "The designs could not be counted, because the library could not be read. They are counted again with the next search of the library and when you plan.";
    if !ctx.relaunch_with_library(&[round_lesson_fixture()]) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        crate::support::material_editor::save_new(
            &ui,
            MATERIAL,
            &crate::support::material_editor::Values {
                ri: 1.55,
                birefringence: 0.009,
                system: 3,
                character: 1,
                gravity: 2.65,
                ..Default::default()
            },
        ),
        "planner-material-fixture",
        "the test Quartz could not be saved",
    ) || !ctx.wait_for("the test Quartz is stored", STEP_BOUND, || {
        viewport.get_material_options().iter().any(|name| name.as_str() == MATERIAL)
    }) {
        return;
    }

    let main = ui.global::<RoughPlanModel>();
    let catalogue_missing = || harness_support::rough_planner_window().is_some_and(|window| {
        let model = window.global::<RoughPlanModel>();
        model.get_materials().row_count() > 0 && material_index(&model, MATERIAL).is_none()
    });
    let counted = || harness_support::rough_planner_window().map(|window| {
        let model = window.global::<RoughPlanModel>();
        (model.get_filter_count(), model.get_library_count())
    });
    if !run_row(ctx, &Row {
        thread: "rough-materials",
        start: &|| main.invoke_open(),
        told: &|| planner_error("The materials of the library could not be read"),
        free: &catalogue_missing,
        again: &|| harness_support::rough_planner_window().is_some_and(|window| {
            material_index(&window.global::<RoughPlanModel>(), MATERIAL).is_some()
        }),
    }) {
        return;
    }

    if !ctx.wait_for("the opening count settles", STEP_BOUND, || {
        counted().is_some_and(|(_, library)| library > 0)
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    let counted_again = run_row(ctx, &Row {
        thread: "rough-plan-count",
        start: &|| main.invoke_open(),
        told: &|| harness_support::rough_planner_window().is_some_and(|window| {
            let message = window.global::<MessageModel>();
            message.get_text() == WARNING
                && message.get_kind() == "warning"
                && window.global::<RoughPlanModel>().get_library_count_text() == "not counted"
        }),
        free: &|| {
            let warnings = harness_support::messages_since(mark)
                .into_iter()
                .filter(|message| message.kind == "warning")
                .count();
            counted() == Some((-2, -2)) && warnings == 1
        },
        again: &|| counted().is_some_and(|(filtered, library)| filtered > 0 && library > 0),
    });
    let warned = super::super::expect_exact_message(ctx, mark, "warning", WARNING);
    if !counted_again || !warned {
        return;
    }

    let Some(window) = harness_support::rough_planner_window() else {
        ctx.expect(false, "planner-window", "the Rough Planner disappeared");
        return;
    };
    axis_material_lookup(ctx, &window.global::<RoughPlanModel>(), MATERIAL);
}

/// Whether the planner's newest message starts its sentence with `what` and names the cause.
fn planner_says(what: &str) -> bool {
    harness_support::rough_planner_window().is_some_and(|window| {
        let message = window.global::<MessageModel>().get_text();
        message.contains(what) && message.contains(CAUSE)
    })
}

pub(super) fn planner_error(prefix: &str) -> bool {
    harness_support::rough_planner_window().is_some_and(|window| {
        let error = window.global::<RoughPlanModel>().get_error_text();
        error.starts_with(prefix) && error.contains(CAUSE)
    })
}

fn axis_material_lookup(
    ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>, name: &str,
) {
    let Some(index) = material_index(model, name) else {
        ctx.expect(false, "planner-material-fixture", "the planner does not list the test Quartz");
        return;
    };
    model.invoke_set_base(0);
    set_block_sizes(model, 40);
    model.invoke_base_field_committed();
    let landed = Arc::new(AtomicBool::new(false));
    let attempt = Cell::new(0);
    run_row(ctx, &Row {
        thread: "rough-axis-material",
        start: &|| {
            landed.store(false, Ordering::Relaxed);
            let next = attempt.get() + 1;
            attempt.set(next);
            model.set_material_index(index);
            set_block_sizes(model, 40 + next);
            model.invoke_base_field_committed();
            // The marker follows the refused lookup's reply onto the event queue.
            let landed = Arc::clone(&landed);
            let _ = slint::invoke_from_event_loop(move || landed.store(true, Ordering::Release));
        },
        told: &|| {
            landed.load(Ordering::Acquire)
                && !model.get_axis_available()
                && planner_says("The material could not be read from the library")
        },
        free: &|| model.get_material_index() == index && !model.get_axis_available(),
        again: &|| landed.load(Ordering::Acquire) && model.get_axis_available(),
    });
}

pub(super) fn a_refused_planner_result_action_leaves_the_result_available(ctx: &mut Ctx<'_>) {
    use pleochroma_editor::rough_planner::axis::stone::{ACTION_REFIT, FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE};

    if !ctx.relaunch_with_library(&[round_lesson_fixture()]) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(window) = planner_window(ctx, &ui) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !plan_for_refusal(ctx, &model) {
        return;
    }

    let starting = Cell::new(false);
    let stone = || model.get_stone_rows().row_data(0).unwrap_or_default();
    if !run_row(ctx, &Row {
        thread: "rough-axis-stone",
        start: &|| {
            model.invoke_stone_action(0, ACTION_REFIT, "".into());
            starting.set(stone().note == FITTING_AGAIN_NOTE);
        },
        told: &|| {
            let note = stone().note;
            starting.get() && note.starts_with("The stone could not be worked on") && note.contains(CAUSE)
        },
        free: &|| stone().note_level == 3 && !stone().working && model.get_results().row_count() > 0,
        again: &|| starting.get() && stone().note == FITTED_AGAIN_NOTE,
    }) {
        return;
    }

    let editor = ui.global::<EditorModel>();
    if !ctx.expect(!editor.get_has_design(), "handoff-fixture", "the editor already holds a design") {
        return;
    }
    run_row(ctx, &Row {
        thread: "rough-editor-handoff",
        start: &|| model.invoke_open_in_editor(0, 0),
        told: &|| planner_says("Could not open the stone in the editor"),
        free: &|| !editor.get_has_design() && model.get_results().row_count() > 0,
        again: &|| editor.get_has_design(),
    });
}

pub(super) fn plan_for_refusal(ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>) -> bool {
    if !ctx.wait_for("the planner reads the library", STEP_BOUND, || model.get_library_count() > 0) {
        return false;
    }
    let Some(sapphire) = material_index(model, "Sapphire") else {
        return ctx.expect(false, "planner-material-fixture", "the planner does not list Sapphire");
    };
    model.invoke_set_base(0);
    model.set_material_index(sapphire);
    set_block_sizes(model, 40);
    model.set_max_stones(1);
    model.set_max_designs(1);
    model.set_use_filter(false);
    model.invoke_base_field_committed();
    let sapphire_selected = || material_index(model, "Sapphire") == Some(model.get_material_index());
    if !ctx.wait_for("the Sapphire rough offers a crystal axis", STEP_BOUND, || {
        sapphire_selected() && model.get_axis_available()
    }) {
        return false;
    }
    model.invoke_axis_fit_length();
    if !ctx.wait_for("the Sapphire rough has a crystal axis", STEP_BOUND, || {
        sapphire_selected() && model.get_axis_set()
    }) {
        return false;
    }
    model.invoke_plan();
    if !ctx.wait_for("the plan has a result", STEP_BOUND, || {
        !model.get_running() && model.get_results().row_count() > 0
    }) {
        return false;
    }
    model.invoke_select_result(0);
    model.invoke_select_group(0, 0);
    true
}

pub(super) fn a_refused_mesh_or_locate_job_leaves_its_window_free(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some(window) = planner_window(ctx, &ui) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !a_refused_mesh_import_can_be_retried(ctx, &model) {
        return;
    }
    model.invoke_locate_inclusion();
    if !ctx.wait_for("the Locate window opens", STEP_BOUND, || harness_support::locate_window().is_some()) {
        return;
    }
    let Some(locate) = harness_support::locate_window() else {
        ctx.expect(false, "locate-fixture", "the Locate window disappeared");
        return;
    };
    locate.invoke_edit_rigs();
    if !ctx.wait_for("the Rig window opens", STEP_BOUND, || harness_support::rig_window().is_some()) {
        return;
    }
    let Some(rig) = harness_support::rig_window() else {
        ctx.expect(false, "rig-fixture", "the Rig window disappeared");
        return;
    };
    a_refused_calibration_can_be_retried(ctx, &rig);
}

fn a_refused_mesh_import_can_be_retried(
    ctx: &mut Ctx<'_>, model: &RoughPlanModel<'_>,
) -> bool {
    let mesh = ctx.scratch_file("refusal-mesh.obj");
    if let Err(error) = std::fs::write(&mesh, CUBE) {
        return ctx.expect(false, "mesh-fixture", format!("Could not write the test cube: {error}"));
    }
    let done = run_row(ctx, &Row {
        thread: "rough-mesh",
        start: &|| {
            harness_support::queue_picker_path(mesh.clone());
            model.invoke_import_obj();
        },
        told: &|| {
            let error = model.get_error_text();
            error.contains("The mesh job stopped") && error.contains(CAUSE)
        },
        free: &|| !model.get_mesh_busy() && model.get_scan_file().is_empty(),
        again: &|| {
            !model.get_mesh_busy() && model.get_base_kind() == 3 && model.get_scan_file() == "refusal-mesh.obj"
        },
    });
    harness_support::clear_picker_answers();
    done
}

fn a_refused_calibration_can_be_retried(ctx: &mut Ctx<'_>, rig: &pleochroma_cut::RigWindow) {
    rig.invoke_new_rig();
    rig.set_gen_width("64".into());
    rig.set_gen_height("48".into());
    rig.invoke_fill_layout();
    let photo = ctx.scratch_file("refusal-calibration.png");
    if let Err(error) = image::RgbImage::new(64, 48).save(&photo) {
        ctx.expect(false, "calibration-fixture", format!("Could not write the calibration photo: {error}"));
        return;
    }
    harness_support::queue_picker_path(photo);
    rig.invoke_load_photo(0);
    if !ctx.wait_for("the calibration photo is shown", STEP_BOUND, || rig.get_has_photo()) {
        return;
    }

    // One zero-length marked edge reaches the worker, which should report no usable edge.
    rig.set_mode_index(0);
    rig.invoke_canvas_clicked(0.5, 0.5);
    rig.invoke_canvas_clicked(0.5, 0.5);
    let started = Cell::new(false);
    run_row(ctx, &Row {
        thread: "locate-job",
        start: &|| {
            rig.invoke_calibrate();
            started.set(rig.get_busy());
        },
        told: &|| {
            let text = rig.get_error_text();
            started.get() && text.starts_with("Calibration failed: The step could not be finished")
                && text.contains(CAUSE)
        },
        free: &|| !rig.get_busy(),
        again: &|| {
            started.get() && !rig.get_busy()
                && rig.get_error_text() == "Calibration failed: no edge line could be matched to a cube edge"
        },
    });
}
