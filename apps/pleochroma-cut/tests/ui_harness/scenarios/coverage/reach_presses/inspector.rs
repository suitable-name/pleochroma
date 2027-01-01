//! Targeted presses of the inspector: the Optimize and Preform tabs, the tier form, the Tune
//! view and the variant menu.

use super::{
    super::{
        overlay_states::{Base, inspector, type_text},
        states_editor::meet_point_row,
        states_gaps_editor::tune_buttons,
        states_more::variants_saved,
    },
    end_step, launch, press_for, scroll_to_control, touch,
};
use crate::support::{Ctx, app::pump, driving, waits::WORKER};
use pleochroma_cut::{
    EditorModel, ManipulateModel, OptimizeModel, PreferencesModel, TuneModel, VariantsModel,
    harness_effects::judges::presses::optimize_problem, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};

/// Gives the open template one free-angle tier (`constraint_kind` 0), so Optimize and its angle
/// ranges have a movable tier. `false` when it could not.
fn free_a_tier_for_optimize(ctx: &mut Ctx<'_>, what: &str, editor: &EditorModel<'_>) -> bool {
    let free = editor
        .get_tiers()
        .iter()
        .find(|tier| {
            tier.angle_full
                .trim()
                .parse::<f64>()
                .is_ok_and(|angle| angle.abs() > f64::EPSILON)
        })
        .map(|tier| {
            (
                tier.index,
                tier.angle_full.clone(),
                tier.name.clone(),
                tier.indices_full,
            )
        });
    let Some((index, angle, name, indices)) = free else {
        return ctx.expect(
            false,
            "coverage-reach",
            format!("{what}: the template has no tier with a nonzero angle"),
        );
    };
    editor.invoke_save_tier(index, angle, 0, "".into(), name, indices);
    if !ctx.wait_for("the freed tier is solved", WORKER, || {
        !editor.get_solve_running() && editor.get_busy_action().is_empty()
    }) {
        return false;
    }
    pump(300);
    true
}

/// Opens the angle ranges table and touches its first editable Min and Max fields.
fn edit_angle_ranges(ctx: &mut Ctx<'_>, what: &str) {
    let ui = ctx.app.ui().clone_strong();
    let optimize = ui.global::<OptimizeModel>();
    if !press_for(
        ctx,
        what,
        Control::named("Edit Angle Ranges"),
        "the angle ranges are open",
        |_| optimize.get_ranges_open(),
    ) {
        return;
    }
    scroll_to_control(ctx.app, "EditorInspector", |label| {
        label.starts_with("Lowest Angle for Tier ")
    });
    let (min, max) = {
        let view = ctx.app.main_view();
        let min = view
            .controls()
            .into_iter()
            .find(|control| control.label.starts_with("Lowest Angle for Tier "))
            .map(|control| control.label);
        let max = view
            .controls()
            .into_iter()
            .find(|control| control.label.starts_with("Highest Angle for Tier "))
            .map(|control| control.label);
        (min, max)
    };
    if ctx.expect(
        min.is_some() && max.is_some(),
        "coverage-reach",
        "optimize run settings: the open angle ranges show no editable Min and Max field",
    ) {
        if let Some(label) = min {
            touch(ctx, what, &label);
        }
        if let Some(label) = max {
            touch(ctx, what, &label);
        }
    }
}

/// The Optimize tab with its "Run" fold open: Budget, Starts, Seed, Candidates and Polish, the
/// angle ranges' Min and Max fields of a free tier, and a one-evaluation Optimize run that is
/// judged by how it ended.
pub(super) fn optimize_run(ctx: &mut Ctx<'_>) {
    let what = "optimize run settings";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !free_a_tier_for_optimize(ctx, what, &editor) {
        return;
    }
    if let Err(why) = inspector(ctx.app, 2) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    if press_for(
        ctx,
        what,
        Control::named("Run Settings"),
        "the search seed is on screen",
        |app| app.main_view().has("Search Seed"),
    ) {
        for label in [
            "Search Budget",
            "Number of Starting Arrangements, 1 to 32",
            "Search Seed",
            "Number of Candidates to Keep",
        ] {
            touch(ctx, what, label);
        }
        for _ in 0..2 {
            let before = editor.get_optimize_polish_enabled();
            press_for(
                ctx,
                what,
                Control::named("Polish").kind("OptionRow"),
                "Polish changes",
                |_| editor.get_optimize_polish_enabled() != before,
            );
        }
        for label in [
            "Search Budget",
            "Number of Starting Arrangements, 1 to 32",
        ] {
            if let Err(why) = type_text(ctx.app, label, "1") {
                ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
            }
        }
    }
    edit_angle_ranges(ctx, what);
    scroll_to_control(ctx.app, "EditorInspector", |label| label == "Optimize");
    let available = editor.get_optimize_available();
    ctx.expect(
        available,
        "coverage-reach",
        format!(
            "optimize run settings: Optimize stayed unavailable ({})",
            editor.get_optimize_hint()
        ),
    );
    if available {
        // A run of one evaluation can end before anybody looks, so it is counted by its landing.
        drop(harness_support::take_optimize_landings());
        let mut landed = false;
        let ran = press_for(
            ctx,
            what,
            Control::named("Optimize").kind("R3Wide"),
            "the run lands",
            |_| {
                landed |= !harness_support::take_optimize_landings().is_empty();
                landed && !editor.get_optimize_running()
            },
        );
        if ran && let Some(why) = optimize_problem(&editor.get_optimize_status()) {
            ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
        }
    }
    end_step(ctx, "Optimize tab, Run settings and angle ranges");
}

/// Presses the "Keep the Design's Look (Angles Only)" row and waits until the choice changed.
fn press_keep_look(ctx: &mut Ctx<'_>, what: &str) {
    let ui = ctx.app.ui().clone_strong();
    let optimize = ui.global::<OptimizeModel>();
    let before = optimize.get_keep_look();
    press_for(
        ctx,
        what,
        Control::named("Keep the Design's Look (Angles Only)").kind("OptionRow"),
        "Keep the Design's Look changes",
        |_| optimize.get_keep_look() != before,
    );
}

/// The Optimize tab's "Keep the Design's Look (Angles Only)" row in both interface modes: the
/// first row of WHAT MAY CHANGE in Advanced, a row of its own above the Optimize button in
/// Simple.
pub(super) fn optimize_keep_look(ctx: &mut Ctx<'_>) {
    let what = "optimize keep the design's look";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    if let Err(why) = inspector(ctx.app, 2) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    press_keep_look(ctx, what);
    end_step(ctx, "Optimize tab, Keep the Design's Look in Advanced");
    {
        let ui = ctx.app.ui();
        let prefs = ui.global::<PreferencesModel>();
        prefs.set_simple_mode(true);
        prefs.invoke_simple_mode_changed(true);
    }
    pump(250);
    if let Err(why) = inspector(ctx.app, 2) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    press_keep_look(ctx, what);
    end_step(ctx, "Optimize tab, Keep the Design's Look in Simple");
}

/// The Preform tab with a size typed and not applied: Revert is enabled only then.
pub(super) fn preform_revert(ctx: &mut Ctx<'_>) {
    let what = "preform revert";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    if let Err(why) = inspector(ctx.app, 1) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let before = editor.get_preform_half_width();
    let typed = type_text(
        ctx.app,
        "Half-Width (Model Units, Girdle Half-Width = 1)",
        "1.3",
    );
    if let Err(why) = typed {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
    pump(300);
    press_for(
        ctx,
        what,
        Control::named("Revert").kind("KitButton"),
        "the field holds the design's value again",
        |_| editor.get_preform_half_width() == before && !editor.get_preform_edit_pending(),
    );
    end_step(ctx, "Preform tab, Revert");
}

/// The tier form's Meet Point row in pick mode (Cancel Pick), the exact scale value's "Use
/// Solved" and the two Revert buttons of a changed cheater offset and note.
///
/// "Clear Picked Meet Point" needs a real pick and is pressed by the resting ring scenario.
pub(super) fn tier_form(ctx: &mut Ctx<'_>) {
    let what = "tier form";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let picked = meet_point_row(
        ctx.app,
        1,
        "Pavilion Main \u{b7} Girdle \u{b7} Pavilion Main",
        "Lower Girdle is cut until it reaches the corner where Pavilion Main, Girdle and Pavilion Main meet.",
    );
    if let Err(why) = picked {
        ctx.expect(false, "coverage-reach", why);
        return;
    }

    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_pick_mode(true);
    manipulate.invoke_pick_toggled();
    pump(300);
    if !manipulate.get_pick_mode() {
        manipulate.set_pick_mode(true);
        pump(120);
    }
    press_for(
        ctx,
        what,
        Control::named("Cancel Pick"),
        "pick mode ends",
        |_| !manipulate.get_pick_mode(),
    );
    end_step(ctx, "Tier form, Meet Point row");

    // "Use Solved" sits beside the exact scale value (constraint kind 2) of a solved tier.
    if let Err(why) = inspector(ctx.app, 0) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    editor.set_suggested_constraint_kind(2);
    pump(400);
    let selected = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .and_then(|at| editor.get_tiers().row_data(at).map(|row| (at, row.mast_full)));
    let Some((at, mast)) = selected else {
        ctx.expect(false, "coverage-reach", "tier form: no tier is selected");
        return;
    };
    press_for(
        ctx,
        what,
        Control::named("Use Solved Mast"),
        "the row holds its solved mast",
        |_| {
            editor
                .get_tiers()
                .row_data(at)
                .is_some_and(|row| row.constraint_text == mast)
        },
    );
    end_step(ctx, "Tier form, Use Solved");
    revert_drafts(ctx, what);
}

/// A changed cheater offset and note show their Revert buttons; each puts back what the design
/// holds.
fn revert_drafts(ctx: &mut Ctx<'_>, what: &str) {
    if let Err(why) = inspector(ctx.app, 0) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    ctx.app
        .ui()
        .global::<EditorModel>()
        .set_selected_tier_index(0);
    pump(300);
    scroll_to_control(ctx.app, "EditorInspector", |label| {
        label == "Cheater Offset in Degrees"
    });
    // Leaving a field applies its draft, so each Revert is pressed before the next field.
    for (field, text, revert) in [
        (
            "Cheater Offset in Degrees",
            "0.5",
            "Revert Cheater Offset Draft",
        ),
        ("Note for This Tier", "Harness note", "Revert Note Draft"),
    ] {
        let before = driving::field_text(ctx.app, Control::named(field));
        let typed = type_text(ctx.app, field, text).is_ok();
        if !ctx.expect(
            typed && before.is_some(),
            "coverage-reach",
            format!("{what}: the field {field:?} was not found"),
        ) {
            continue;
        }
        pump(200);
        press_for(
            ctx,
            what,
            Control::named(revert),
            "the field holds the design's text again",
            |app| driving::field_text(app, Control::named(field)) == before,
        );
    }
    end_step(ctx, "Tier form, Revert drafts");
}

/// The Tune view with the second tier of the tuning order picked: its "Up" is enabled (the first
/// tier's is not).
pub(super) fn tune_order(ctx: &mut Ctx<'_>) {
    let what = "tune order";
    if !launch(ctx, Base::Edited, what) {
        return;
    }
    if let Err(why) = tune_buttons(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let tune = ui.global::<TuneModel>();
    let Some(id) = tune.get_tiers().row_data(1).map(|row| row.id) else {
        ctx.expect(
            false,
            "coverage-reach",
            "tune order: the Tune view lists fewer than two tiers",
        );
        return;
    };
    tune.invoke_select_tier(id.clone());
    pump(500);
    press_for(
        ctx,
        what,
        Control::named("Up").kind("CompactButton"),
        "the picked tier stands one place earlier",
        |_| tune.get_tiers().row_data(0).is_some_and(|row| row.id == id),
    );
    end_step(ctx, "Tune view, Up");
}

/// A saved variant's "More" menu: Rename, Note and Delete (the menu is a popup that the
/// click-through pass closes with its first press). Each opens its form, which is closed again.
pub(super) fn variant_menu(ctx: &mut Ctx<'_>) {
    let what = "variant menu";
    if !launch(ctx, Base::Edited, what) {
        return;
    }
    if let Err(why) = variants_saved(ctx.app, 0) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let variants = ui.global::<VariantsModel>();
    for (prefix, mode) in [("Rename ", 2), ("Edit the Note of ", 3), ("Delete ", 4)] {
        let item = Control::starting(prefix).kind("KitMenuItem");
        if !press_for(
            ctx,
            what,
            Control::starting("More for "),
            "the variant menu is open",
            |app| !item.find_all(&app.main_view()).is_empty(),
        ) {
            continue;
        }
        press_for(ctx, what, item, "the variant form opens", |_| {
            variants.get_form_mode() == mode
        });
        variants.invoke_cancel_form();
        pump(300);
    }
    end_step(ctx, "Variant More menu");
}
