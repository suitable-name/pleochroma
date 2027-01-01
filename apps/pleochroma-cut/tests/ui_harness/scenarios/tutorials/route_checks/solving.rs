//! The solving and stone routes, each run on the running app: a control that does nothing makes
//! its route fail with the control's name.

use super::{Hands, Mute, Muted, Scenario, at_step, end_presses, run_titled, run_with, tell_ledger};
use crate::support::{Ctx, effects, wait_real};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, ManipulateModel, RawTextModel, SettingsModel, TrialsModel,
    VariantsModel,
    harness_effects::route_rules::solving::axis_turned,
    harness_routes::{
        control::Control,
        cutting::{self, Gesture},
        scroll::{self, Area},
        solving::{history, tuning::pick_trial},
        table::Key,
    },
    harness_support,
};
use pleochroma_editor::guide::{
    solving_events::{
        RAW_TEXT_DIFF_SHOWN, SNAPSHOT_TAKEN, TRIAL_RESTORED, TUNE_NUDGED, VARIANTS_COMPARED,
    },
    viewing_events::CRYSTAL_AXIS_DRAG_CANCELLED,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The check name of these runs.
const CHECK: &str = "tutorial-route-check";

/// The angle (its size) the tier table shows for the tier called `name`.
fn angle_of(ctx: &Ctx<'_>, name: &str) -> Option<f64> {
    ctx.app
        .ui()
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .find(|row| row.name.as_str() == name)
        .and_then(|row| row.angle_full.trim().parse::<f64>().ok())
        .map(f64::abs)
}

/// Whether the tier called `name` shows `wanted` degrees.
fn shows_angle(ctx: &Ctx<'_>, name: &str, wanted: f64) -> bool {
    angle_of(ctx, name).is_some_and(|angle| (angle - wanted).abs() < 0.001)
}

/// Fails if a trials route takes an old Baseline for its own press, un-picks a picked trial or
/// does not notice a dead row.
fn a_trial_route_looks_at_its_own_press(ctx: &mut Ctx<'_>) {
    const TRIALS_LESSON: &str = "solving-trials";
    const TITLE: &str = "Make a trial the Baseline";
    if at_step(ctx, TRIALS_LESSON, TITLE).is_none() {
        return;
    }
    let key = Key::Event(SNAPSHOT_TAKEN);
    let mute = Some(Mute::Press("Set as Baseline"));
    let (dead, _) = run_with(ctx, key, TRIALS_LESSON, mute);
    ctx.expect(
        dead.as_ref().is_err_and(|why| {
            why.contains("did not make Trial 2 the Baseline; the app said nothing")
        }),
        CHECK,
        format!("a dead Set as Baseline button gave {dead:?}"),
    );
    let mark = harness_support::message_mark();
    let (set, _) = run_with(ctx, key, TRIALS_LESSON, None);
    let said = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.text == "Baseline set: \"Trial 2\".");
    ctx.expect(
        set.is_ok() && said,
        CHECK,
        format!("Set as Baseline: {set:?}, the message was sent: {said}"),
    );
    let (again, _) = run_titled(ctx, key, TRIALS_LESSON, TITLE, None);
    let selected = ctx.app.ui().global::<TrialsModel>().get_selected();
    if !ctx.expect(
        again.is_ok() && selected == 2,
        CHECK,
        format!("a picked trial: {again:?}, selected {selected}"),
    ) || !restore_second_trial(ctx, TRIALS_LESSON) {
        return;
    }
    let mark = harness_support::tutorial_event_count(TRIAL_RESTORED);
    let restore = Key::Event(TRIAL_RESTORED);
    let (restored, _) = run_with(ctx, restore, TRIALS_LESSON, None);
    if !ctx.expect(
        restored.is_ok() && shows_angle(ctx, "Crown Main", 34.5)
            && harness_support::tutorial_event_count(TRIAL_RESTORED) == mark + 1,
        CHECK,
        format!("Restore gave {restored:?}; Crown Main is {:?}", angle_of(ctx, "Crown Main")),
    ) {
        return;
    }
    // Restoring relinquishes the preview. Pick the actual Trial 1 row again so a muted Trial 2
    // press must leave exactly Trial 1 picked.
    let mut hands = Hands::new(ctx, TRIALS_LESSON);
    let picked = pick_trial(&mut hands, 1);
    end_presses(hands.take().0, picked.is_ok(), false);
    let selected = ctx.app.ui().global::<TrialsModel>().get_selected();
    if !ctx.expect(picked.is_ok() && selected == 1, CHECK, format!("Trial 1 pick: {picked:?}; selected {selected}")) {
        return;
    }
    let mute = Some(Mute::Press("Trial 2,"));
    let (unpicked, _) = run_titled(ctx, key, TRIALS_LESSON, TITLE, mute);
    ctx.expect(
        unpicked.as_ref().is_err_and(|why| {
            why.as_str() == "the press on the row of Trial 2 did not pick it; Trial 1 is picked"
        }),
        CHECK,
        format!("a dead trial row gave {unpicked:?}"),
    );
}

/// The baseline step starts after the guide already restored Trial 1. Restore the selected
/// Trial 2 through its real button to establish a changed design for the route under test.
fn restore_second_trial(ctx: &mut Ctx<'_>, lesson: &str) -> bool {
    if !ctx.expect(shows_angle(ctx, "Crown Main", 34.5), CHECK, "Trial 1's crown did not start at 34.5°") {
        return false;
    }
    let mark = harness_support::tutorial_event_count(TRIAL_RESTORED);
    let before = harness_support::design_revision();
    let mut hands = Hands::new(ctx, lesson);
    let result = scroll::press(
        &mut hands,
        Control::named("Restore").inside_component("TrialsView").role(AccessibleRole::Button),
        Area::Inspector(Some("TrialsView")),
    );
    let credits = hands.take().0;
    let changed = result.is_ok() && wait_real(Duration::from_secs(10), || {
        shows_angle(ctx, "Crown Main", 36.0)
            && before.zip(harness_support::design_revision()).is_some_and(|(before, after)| {
                after.0 == before.0 && after.1 > before.1
            })
            && harness_support::tutorial_event_count(TRIAL_RESTORED) == mark + 1
    });
    end_presses(credits, changed, false);
    ctx.expect(changed, CHECK, format!(
        "Trial 2 did not restore the changed 36° crown: {result:?}, angle {:?}", angle_of(ctx, "Crown Main"),
    ))
}

/// Fails if the step for the crown picks its row by a click and so hides a dead Next Tier.
fn the_crown_is_picked_with_next_tier(ctx: &mut Ctx<'_>) {
    const TUNE_LESSON: &str = "optimizing-tune-by-hand";
    if at_step(ctx, TUNE_LESSON, "Go on to the crown").is_none() {
        return;
    }
    let key = Key::Event(TUNE_NUDGED);
    let mute = Some(Mute::Press("Next Tier"));
    let (dead, _) = run_with(ctx, key, TUNE_LESSON, mute);
    let untouched = shows_angle(ctx, "Crown Main", 34.5);
    ctx.expect(
        dead.as_ref().is_err_and(|why| {
            why.starts_with("Next Tier did not pick Crown Main; the title reads ")
        }) && untouched,
        CHECK,
        format!("a dead Next Tier gave {dead:?}, the crown untouched: {untouched}"),
    );
    let (nudged, _) = run_with(ctx, key, TUNE_LESSON, None);
    let moved = shows_angle(ctx, "Crown Main", 34.6);
    ctx.expect(
        nudged.is_ok() && moved,
        CHECK,
        format!("Next Tier and +0.1 gave {nudged:?}, the crown at 34.6: {moved}"),
    );
}

/// Fails if an open text comparison hides the variants from a route that says it shows them.
fn an_open_comparison_does_not_hide_the_variants(ctx: &mut Ctx<'_>) {
    const VARIANTS_LESSON: &str = "solving-variants";
    if at_step(ctx, VARIANTS_LESSON, "Compare two designs").is_none() {
        return;
    }
    let key = Key::Event(VARIANTS_COMPARED);
    let mute = Some(Mute::Press("Back to Variants"));
    let (dead, _) = run_with(ctx, key, VARIANTS_LESSON, mute);
    let open = ctx.app.ui().global::<VariantsModel>().get_diff_open();
    ctx.expect(
        dead.as_ref()
            .is_err_and(|why| why.as_str() == "Back to Variants did not close the comparison")
            && open,
        CHECK,
        format!("a dead Back to Variants gave {dead:?}, the comparison open: {open}"),
    );
    let mut hands = Hands::new(ctx, VARIANTS_LESSON);
    let shown = history::show_variants(&mut hands);
    end_presses(hands.take().0, shown.is_ok(), false);
    let open = ctx.app.ui().global::<VariantsModel>().get_diff_open();
    ctx.expect(
        shown.is_ok() && !open,
        CHECK,
        format!("showing the variants gave {shown:?}, the comparison open: {open}"),
    );
    let mut hands = Hands::new(ctx, VARIANTS_LESSON);
    let deleted = history::delete_variant(&mut hands, "Steeper crown");
    end_presses(hands.take().0, deleted.is_ok(), false);
    let listed = ctx
        .app
        .ui()
        .global::<VariantsModel>()
        .get_rows()
        .iter()
        .any(|row| row.name.as_str() == "Steeper crown");
    ctx.expect(
        deleted.is_ok() && !listed,
        CHECK,
        format!("deleting a variant gave {deleted:?}, still listed: {listed}"),
    );
}

/// Fails if the raw text route waits for a change in a design that has the new angle already.
fn a_design_with_the_new_angle_is_refused_at_once(ctx: &mut Ctx<'_>) {
    const RAW_LESSON: &str = "solving-raw-text";
    if at_step(ctx, RAW_LESSON, "Edit the instructions as text").is_none() {
        return;
    }
    let key = Key::Event(RAW_TEXT_DIFF_SHOWN);
    let (shown, _) = run_with(ctx, key, RAW_LESSON, None);
    let (applied, _) = run_with(ctx, Key::Goal("TierMatches"), RAW_LESSON, None);
    let at_new = shows_angle(ctx, "Crown Main", 36.0);
    ctx.expect(
        shown.is_ok() && applied.is_ok() && at_new,
        CHECK,
        format!("compare {shown:?}, apply {applied:?}, the crown at 36: {at_new}"),
    );
    let (again, missed) = run_with(ctx, key, RAW_LESSON, None);
    // The refusal is what this run asks for, and so are its failed presses.
    drop(effects::take_findings());
    let open = ctx.app.ui().global::<RawTextModel>().get_is_open();
    ctx.expect(
        again.as_ref().is_err_and(|why| {
            why.as_str() == "Crown Main is at 36 degrees already, so the text has no change to show"
        }) && missed == 0
            && !open,
        CHECK,
        format!("no change to show: {again:?}, {missed} waits in vain, dialog open: {open}"),
    );
}

/// The stone's own tilt and azimuth.
fn axis_angles(ctx: &Ctx<'_>) -> (f32, f32) {
    let ui = ctx.app.ui();
    let settings = ui.global::<SettingsModel>();
    (
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
    )
}

/// The part of [`a_drag_without_moves_is_no_cancelled_drag`] for the Crystal Axis handle.
fn a_dead_axis_drag_is_named(ctx: &mut Ctx<'_>) {
    const AXIS_LESSON: &str = "materials-set-crystal-axis";
    if at_step(ctx, AXIS_LESSON, "Escape puts it back").is_none() {
        return;
    }
    let before = axis_angles(ctx);
    let key = Key::Event(CRYSTAL_AXIS_DRAG_CANCELLED);
    let mute = Some(Mute::Moves);
    let (dead, _) = run_with(ctx, key, AXIS_LESSON, mute);
    let held = ctx.app.ui().global::<CrystalAxisModel>().get_dragging();
    ctx.expect(
        dead.as_ref().is_err_and(|why| {
            why.as_str()
                == "dragging the handle did not turn the axis, so Escape had nothing to take back"
        }) && !held,
        CHECK,
        format!("an axis drag without moves gave {dead:?}, still held: {held}"),
    );
    let (cancelled, _) = run_with(ctx, key, AXIS_LESSON, None);
    let after = axis_angles(ctx);
    ctx.expect(
        cancelled.is_ok() && !axis_turned(before, after),
        CHECK,
        format!("the cancelled axis drag: {cancelled:?}, {before:?} then {after:?}"),
    );
}

/// The angle text of the selected tier.
fn selected_angle(ctx: &Ctx<'_>) -> Option<String> {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    let row = usize::try_from(editor.get_selected_tier_index()).ok()?;
    editor
        .get_tiers()
        .row_data(row)
        .map(|tier| tier.angle_full.to_string())
}

/// The part of [`a_drag_without_moves_is_no_cancelled_drag`] for the angle handle.
fn a_dead_facet_drag_is_named(ctx: &mut Ctx<'_>) {
    const DRAG_LESSON: &str = "viewing-drag-handles";
    if at_step(ctx, DRAG_LESSON, "Drag the angle handle").is_none() {
        return;
    }
    tell_ledger(ctx);
    let mut hands = Hands::new(ctx, DRAG_LESSON);
    let mut muted = Muted::new(&mut hands, Some(Mute::Moves));
    let dead = cutting::drag_handle(&mut muted, cutting::ANGLE, 40.0, Gesture::Cancelled);
    end_presses(hands.take().0, dead.is_ok(), true);
    let held = ctx.app.ui().global::<ManipulateModel>().get_dragging();
    ctx.expect(
        dead.as_ref().is_err_and(|why| {
            why.as_str() == "dragging handle 0 changed no tier, so Escape had nothing to take back"
        }) && !held,
        CHECK,
        format!("a facet drag without moves gave {dead:?}, still held: {held}"),
    );
    let before = selected_angle(ctx);
    let mut hands = Hands::new(ctx, DRAG_LESSON);
    let cancelled = cutting::drag_handle(&mut hands, cutting::ANGLE, 40.0, Gesture::Cancelled);
    end_presses(hands.take().0, cancelled.is_ok(), false);
    let after = selected_angle(ctx);
    let angle_restored = matches!(
        (before.as_deref(), after.as_deref()),
        (Some(original), Some(final_angle)) if original == final_angle
    );
    ctx.expect(
        cancelled.is_ok() && angle_restored,
        CHECK,
        format!("the cancelled facet drag: {cancelled:?}, {before:?} then {after:?}"),
    );
}

/// Fails if a drag whose moves do not arrive passes as a cancelled drag.
fn a_drag_without_moves_is_no_cancelled_drag(ctx: &mut Ctx<'_>) {
    a_dead_axis_drag_is_named(ctx);
    if ctx.relaunch_seeded("the drag handles", |_| Ok(())) {
        a_dead_facet_drag_is_named(ctx);
    }
}

/// The runs of this file, each in a fresh app.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "tutorial:route_check_trials",
            seed: super::super::existing_install,
            run: a_trial_route_looks_at_its_own_press,
        },
        Scenario {
            name: "tutorial:route_check_tune",
            seed: super::super::existing_install,
            run: the_crown_is_picked_with_next_tier,
        },
        Scenario {
            name: "tutorial:route_check_variants",
            seed: super::super::existing_install,
            run: an_open_comparison_does_not_hide_the_variants,
        },
        Scenario {
            name: "tutorial:route_check_raw_text",
            seed: super::super::existing_install,
            run: a_design_with_the_new_angle_is_refused_at_once,
        },
        Scenario {
            name: "tutorial:route_check_drag",
            seed: super::super::existing_install,
            run: a_drag_without_moves_is_no_cancelled_drag,
        },
    ]
}
