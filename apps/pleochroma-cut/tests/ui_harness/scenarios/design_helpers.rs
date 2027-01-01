//! What several scenarios do with an open design.
//!
//! A wait that runs out is a finding here, never ignored.

use super::{
    editor::{Card, show_edit_tab, template_design, tier_count},
    meet_pick::prepare_tier,
};
use crate::support::{Ctx, HarnessApp, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{
    BaselineModel, EditorModel, MainWindow, PreferencesModel, VerdictModel,
    harness_effects::judges::open_design, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// `EditorModel.inspector_height` that lets the inspector grow into the tall window (the stored
/// height is also the inspector's maximum, 260 px at the start).
pub(super) const TALL_INSPECTOR: f32 = 2400.0;
/// The window of the editor scenarios: tall enough that the dock shows the whole Tier form.
pub(super) const TALL_WINDOW: (u32, u32) = (1366, 3200);
/// The Tier form's Angle field. The angle cell of the tier table has the same label while it is
/// edited.
pub(super) const ANGLE_FIELD: Control<'static> =
    text_field("Angle in Degrees").inside_component("EditorInspector");

/// How long a design may take to be solved and checked.
const CHECKED_WAIT: Duration = Duration::from_secs(300);

/// The text field labelled `label`.
pub(super) const fn text_field(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::TextInput)
}

/// Types `text` into `field` without leaving it. Whether it reads back; a finding when not.
pub(super) fn type_into(ctx: &mut Ctx<'_>, field: Control<'_>, text: &str) -> bool {
    match driving::type_into(ctx.app, field, text) {
        Ok(credit) => {
            credit.verified();
            true
        }
        Err(why) => ctx.expect(false, "field-typed", why),
    }
}

/// Sets the Tier form's Angle field without giving it the keyboard and without pumping, so what
/// holds the keyboard keeps it and an answer that is out stays out. Whether the field was found.
pub(super) fn set_angle_text(app: &HarnessApp, text: &str) -> bool {
    let field = ANGLE_FIELD
        .find_all(&app.main_view())
        .into_iter()
        .next();
    field.is_some_and(|field| {
        field.set_accessible_value(text);
        true
    })
}

/// Makes the window and the inspector tall.
///
/// Slint leaves an element that is scrolled out of view out of the tree a lookup searches.
pub(super) fn raise_inspector(app: &HarnessApp) {
    app.set_size(TALL_WINDOW.0, TALL_WINDOW.1);
    let editor = app.ui().global::<EditorModel>();
    editor.set_inspector_collapsed(false);
    editor.set_inspector_height(TALL_INSPECTOR);
    pump(300);
}

/// The tier row element that reads "Tier `number`," (1-based), if it exists.
pub(super) fn tier_row(app: &HarnessApp, number: usize) -> Option<ElementHandle> {
    let prefix = format!("Tier {number},");
    app.main_view().elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::ListItem)
            && element
                .accessible_label()
                .is_some_and(|label| label.starts_with(&prefix))
    })
}

/// Activates tier table row `number` (1-based) the way a row click does.
pub(super) fn click_tier_row(app: &HarnessApp, number: usize) -> bool {
    tier_row(app, number).is_some_and(|row| {
        row.invoke_accessible_default_action();
        pump(400);
        true
    })
}

/// A template design with the Tier form open on tier 0 in a tall window; `None` when the setup
/// failed (the failure is already reported).
pub(super) fn open_tier_form(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    raise_inspector(ctx.app);
    editor.set_inspector_tab(0);
    editor.set_selected_tier_index(0);
    pump(300);
    ctx.expect(
        tier_count(&ui) >= 2,
        "two-tiers",
        format!("the template has {} tier(s)", tier_count(&ui)),
    )
    .then_some(ui)
}

/// The first flat tier whose angle is free (no relation) and not zero.
pub(super) fn free_tier(ui: &MainWindow) -> Option<usize> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    (0..tiers.row_count()).find(|&i| {
        tiers.row_data(i).is_some_and(|row| {
            row.kind == 0
                && row.relation_text.is_empty()
                && row
                    .angle_full
                    .parse::<f64>()
                    .is_ok_and(|angle| angle != 0.0)
        })
    })
}

/// Switches the interface to Advanced (the Design sheet shows its printed proportions only there).
pub(super) fn advanced_mode(ui: &MainWindow) {
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_simple_mode(false);
    prefs.invoke_simple_mode_changed(false);
    pump(150);
}

/// Whether the solved depths are those of the design as it is now.
fn depths_are_current(editor: &EditorModel<'_>) -> bool {
    open_design::solved(
        editor.get_solve_running(),
        harness_support::solved_masts_generation(),
        harness_support::editor_generation(),
    )
}

/// Waits until the depths are those of the design as it is now.
pub(super) fn wait_until_solved(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the design is solved", WORKER, || depths_are_current(&editor))
}

/// Waits for the template's actual figures and all fixture jobs before testing job admission.
pub(super) fn wait_for_tilt_fixture(ctx: &mut Ctx<'_>, ui: &MainWindow, bound: Duration) -> bool {
    let editor = ui.global::<EditorModel>();
    let baseline = ui.global::<BaselineModel>();
    let measured = || baseline.get_card_compared() && !baseline.get_card_copy().is_empty();
    let settled = reach("the template figures and jobs settle", bound, || {
        depths_are_current(&editor)
            && measured()
            && !baseline.get_stale()
            && pleochroma_cut::gui::harness_baseline_at_rest()
            && harness_support::running_jobs().is_empty()
    });
    let Err(why) = settled else {
        return true;
    };
    ctx.expect(
        false,
        "tilt-fixture",
        format!(
            "{why}; current masts {}, measured comparison {}, stale {}, at rest {}, jobs {:?}",
            depths_are_current(&editor),
            measured(),
            baseline.get_stale(),
            pleochroma_cut::gui::harness_baseline_at_rest(),
            harness_support::running_jobs(),
        ),
    )
}

/// Waits until the design is solved and the checks describe it.
pub(super) fn wait_until_checked(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for("the design is solved and checked", CHECKED_WAIT, || {
        open_design::checked(
            depths_are_current(&editor),
            verdict.get_level(),
            verdict.get_stale(),
            verdict.get_busy(),
        )
    })
}

/// Makes Deep Solve available on the open template with an authored meet and a printed Vol/W³.
pub(super) fn allow_deep_solve(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str, meets: &str) -> bool {
    let Some(row) = prepare_tier(ctx, ui, name, 1, meets) else {
        return false;
    };
    let editor = ui.global::<EditorModel>();
    let authored = usize::try_from(row).ok().and_then(|row| editor.get_tiers().row_data(row))
        .map(|tier| (tier.name, tier.constraint_kind, tier.constraint_text));
    if !ctx.expect(
        authored.as_ref().is_some_and(|(tier, kind, text)| {
            (tier.as_str(), *kind, text.as_str()) == (name, 1, meets)
        }),
        "deep-solve-meet",
        format!("the authored meet on {name:?} should be {meets:?}; found {authored:?}, form error {:?}", editor.get_tier_form_error()),
    ) {
        return false;
    }

    let refusal = editor.invoke_commit_printed_proportion("vol-w3".into(), "1.30".into());
    let printed = editor.get_printed_vol_w3_text();
    if !ctx.expect(
        refusal.is_empty() && printed == "1.3",
        "deep-solve-printed-proportion",
        format!("the printed Vol/W³ reads {printed:?}, commit reply {refusal:?}"),
    ) {
        return false;
    }
    solve_deep_solve_setup(ctx, &editor) && ctx.expect(
        editor.get_deep_solve_available(),
        "deep-solve-available",
        format!("Deep Solve on the prepared design says {:?}", editor.get_deep_solve_hint()),
    )
}

/// Lets a running ordinary solve finish, and asks for Solve once if the prepared design still
/// needs masts. The automatic time budget may have left the edit unsolved.
fn solve_deep_solve_setup(ctx: &mut Ctx<'_>, editor: &EditorModel<'_>) -> bool {
    let Some(generation) = harness_support::editor_generation() else {
        return ctx.expect(false, "deep-solve-masts", "the prepared design has no live generation");
    };
    let same_design = || harness_support::editor_generation() == Some(generation);
    let mut requested = false;
    let settled = reach("the prepared design's ordinary solve ends", WORKER, || {
        if !same_design() || depths_are_current(editor) {
            return true;
        }
        if editor.get_solve_running() {
            return false;
        }
        if !requested {
            requested = true;
            editor.invoke_solve();
        }
        !editor.get_solve_running()
    });
    ctx.expect(
        settled.is_ok() && same_design() && depths_are_current(editor),
        "deep-solve-masts",
        format!(
            "ordinary solve of generation {generation} ended with live {:?}, masts {:?}, requested {requested}, running {}, {:?}, status {:?}, last solve {} ms and auto budget {} ms ({settled:?})",
            harness_support::editor_generation(),
            harness_support::solved_masts_generation(),
            editor.get_solve_running(),
            editor.get_solve_state(),
            editor.get_status_text(),
            editor.get_last_solve_duration_ms(),
            editor.get_auto_solve_budget_ms(),
        ),
    )
}
