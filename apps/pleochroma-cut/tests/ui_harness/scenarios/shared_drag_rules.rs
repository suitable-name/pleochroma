//! Scenarios: the window's handle drag follows the rules it shares with the browser and Android:
//! a click on the depth handle of a tier cut to a meet, a drag that comes back, an edit
//! under a running gesture, a value the design refuses and a release at rest. The rules
//! themselves are tested in `pleochroma-editor`; these prove the window's callbacks reach them.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install, meet_pick,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    settle_solid_view,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{EditorModel, MainWindow, ManipulateModel, RelationModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long the handles may take to be placed on one tier.
const HANDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a queued drag value may take to reach the design.
const APPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// What the cutter reads when the design changed under a running gesture.
const DESIGN_MOVED: &str = "Something else changed the design during the drag, so the drag stopped. Use Undo to step back.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "shared_drag_click_return_and_foreign_edit",
            seed: existing_install,
            run: click_return_and_foreign_edit,
        },
        Scenario {
            name: "shared_drag_refused_value_hint",
            seed: existing_install,
            run: refused_value_hint,
        },
        Scenario {
            name: "shared_drag_release_at_rest_moves_the_handles",
            seed: existing_install,
            run: release_at_rest,
        },
    ]
}

/// Where the handles are anchored.
fn anchor(ui: &MainWindow) -> (f32, f32) {
    let model = ui.global::<ManipulateModel>();
    (model.get_anchor_x(), model.get_anchor_y())
}

/// The handle's tip `tip` and the point `travel` logical pixels further from the anchor.
fn pull_from(ui: &MainWindow, tip: (f32, f32), travel: f32) -> (f32, f32) {
    let from = anchor(ui);
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let step = travel / dx.hypot(dy).max(1.0);
    (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1))
}

/// Releases the held drag and reads the anchor at once and after one more landed frame: both
/// must agree and be away from `start`.
fn release_and_compare(ctx: &mut Ctx<'_>, ui: &MainWindow, start: (f32, f32), check: &str) {
    ui.global::<ManipulateModel>().invoke_drag_end();
    let released = anchor(ui);
    if let Some(generation) = harness_support::editor_generation() {
        harness_support::land_solid_frame(ui, generation);
    }
    let landed = anchor(ui);
    let same = (released.0 - landed.0).abs() < 0.01 && (released.1 - landed.1).abs() < 0.01;
    let moved = (released.0 - start.0).hypot(released.1 - start.1) > 1.0;
    ctx.expect(
        same && moved,
        check,
        format!("pressed at {start:?}, released at {released:?}, then {landed:?}"),
    );
}

/// The handles sit on the facet after a release at rest, of a committed tier (the auto-solve
/// lands during the hold) and of the Slice tool's provisional one (where no solve does).
fn release_at_rest(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let ready = {
        let count = ui.global::<EditorModel>().get_tiers().row_count();
        (1..count).any(|row| {
            select_row(&ui, i32::try_from(row).unwrap_or(-1));
            handles_ready(&ui)
        })
    };
    if !ctx.expect(ready, "drag-release-handles", "no tier has handles to drag") {
        return;
    }
    let model = ui.global::<ManipulateModel>();
    let start = anchor(&ui);
    let tip = (model.get_angle_tip_x(), model.get_angle_tip_y());
    let pulled = pull_from(&ui, tip, 25.0);
    let before = harness_support::editor_design_dump();
    model.invoke_drag_begin(0, tip.0, tip.1);
    model.invoke_drag_move(pulled.0, pulled.1, false);
    let applied = wait_until(APPLY_TIMEOUT, || {
        harness_support::editor_design_dump() != before
            && harness_support::solved_masts_match_design()
    });
    let settled = settle_solid_view(&ui);
    if !ctx.expect(
        applied && settled.is_ok(),
        "drag-release-applied",
        format!("applied {applied}, {settled:?}"),
    ) {
        return;
    }
    release_and_compare(ctx, &ui, start, "drag-release-solve");
    release_slice_at_rest(ctx, &ui);
    ctx.check_health("release at rest");
}

/// The provisional part of [`release_at_rest`].
fn release_slice_at_rest(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<ManipulateModel>();
    if let Err(why) = settle_solid_view(ui) {
        ctx.expect(false, "drag-release-view", why);
        return;
    }
    model.set_slice_mode(true);
    model.invoke_slice_toggled();
    let Some((min_x, min_y, max_x, max_y)) = harness_support::solid_stone_bounds(ui) else {
        ctx.expect(false, "drag-release-bounds", "the stone has no picture");
        return;
    };
    let y = 0.32f32.mul_add(max_y - min_y, min_y);
    model.invoke_slice_begin(max_x + 24.0, y);
    model.invoke_slice_move(min_x - 24.0, y);
    model.invoke_slice_end(min_x - 24.0, y);
    let sliced = wait_until(HANDLE_TIMEOUT, || {
        model.get_provisional_active()
            && model.get_handles_visible()
            && model.get_depth_visible()
    });
    if !ctx.expect(sliced, "drag-release-slice", "the line made no facet with handles") {
        return;
    }
    let start = anchor(ui);
    let tip = (model.get_depth_tip_x(), model.get_depth_tip_y());
    let pulled = pull_from(ui, tip, -35.0);
    model.invoke_drag_begin(1, tip.0, tip.1);
    model.invoke_drag_move(pulled.0, pulled.1, false);
    pump(100);
    if let Err(why) = settle_solid_view(ui) {
        ctx.expect(false, "drag-release-view", why);
        return;
    }
    release_and_compare(ctx, ui, start, "drag-release-slice-anchor");
    model.invoke_slice_discard();
}

/// Waits until the angle and depth handles of the selected tier can be dragged.
fn handles_ready(ui: &MainWindow) -> bool {
    let model = ui.global::<ManipulateModel>();
    wait_until(HANDLE_TIMEOUT, || {
        model.get_handles_visible()
            && model.get_angle_visible()
            && model.get_depth_visible()
            && harness_support::solved_masts_match_design()
    })
}

fn select_row(ui: &MainWindow, row: i32) {
    ui.global::<EditorModel>().set_selected_tier_index(row);
    pump(200);
}

/// What a gesture may leave behind: the design, whether there is a step to undo, the dirty
/// marker and the toast.
fn state(ui: &MainWindow) -> (Option<String>, bool, bool, String) {
    let editor = ui.global::<EditorModel>();
    (
        harness_support::editor_design_dump(),
        editor.get_can_undo(),
        editor.get_is_dirty(),
        ui.get_toast_message().to_string(),
    )
}

/// The angle handle's tip and the point `travel` logical pixels further along the handle.
fn angle_pull(ui: &MainWindow, travel: f32) -> ((f32, f32), (f32, f32)) {
    let model = ui.global::<ManipulateModel>();
    let tip = (model.get_angle_tip_x(), model.get_angle_tip_y());
    let (dx, dy) = (tip.0 - model.get_anchor_x(), tip.1 - model.get_anchor_y());
    let step = travel / dx.hypot(dy).max(1.0);
    (tip, (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1)))
}

/// Selects the first tier cut to a meet whose handles come up.
fn select_meet_tier(ui: &MainWindow) -> bool {
    let Some(design) = harness_support::editor_design() else {
        return false;
    };
    let count = ui.global::<EditorModel>().get_tiers().row_count();
    design
        .tiers
        .iter()
        .enumerate()
        .take(count)
        .filter(|(_, tier)| {
            !matches!(tier.constraint, MeetConstraint::ScaleReference(_))
                && !tier.indices.is_empty()
        })
        .any(|(index, _)| {
            let Ok(row) = i32::try_from(index) else {
                return false;
            };
            select_row(ui, row);
            handles_ready(ui)
        })
}

/// A wobbling click on the depth handle of a tier cut to a meet changes nothing (the
/// window never pins the tier at its own mast); a drag that comes back leaves no undo step, no
/// toast and the dirty marker as it was; and an edit
/// that is not the gesture's own stops the drag.
fn click_return_and_foreign_edit(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    // The template fixes every depth, so one tier is first made to meet its neighbors. It is
    // a crown tier: handles stand on facets that face the camera, which looks at the crown.
    // The Tier form is opened tall for the edit; the dock gets its height back for the handles.
    let height = ui.global::<EditorModel>().get_inspector_height();
    let prepared = template_design(ctx, Card::First)
        && meet_pick::prepare_tier(ctx, &ui, "Crown Main", 1, "Girdle, Upper Girdle").is_some();
    ui.global::<EditorModel>().set_inspector_height(height);
    pump(300);
    let ready = prepared && select_meet_tier(&ui);
    pump(300);
    if !ctx.expect(
        ready && handles_ready(&ui),
        "drag-rules-handles",
        "no tier cut to a meet has handles to drag",
    ) {
        return;
    }
    let model = ui.global::<ManipulateModel>();
    let before = state(&ui);

    let (x, y) = (model.get_depth_tip_x(), model.get_depth_tip_y());
    model.invoke_drag_begin(1, x, y);
    let pressed = model.get_dragging();
    model.invoke_drag_move(x + 1.0, y, false);
    pump(300);
    model.invoke_drag_end();
    pump(300);
    ctx.expect(
        pressed && state(&ui) == before,
        "drag-rules-wobble",
        "a click on the depth handle changed the tier's constraint or the history",
    );

    if !ctx.expect(handles_ready(&ui), "drag-rules-handles", "no handles") {
        return;
    }
    let (tip, pulled) = angle_pull(&ui, 25.0);
    model.invoke_drag_begin(0, tip.0, tip.1);
    model.invoke_drag_move(pulled.0, pulled.1, false);
    let applied = wait_until(APPLY_TIMEOUT, || state(&ui).0 != before.0);
    model.invoke_drag_move(tip.0, tip.1, false);
    model.invoke_drag_end();
    pump(400);
    ctx.expect(
        applied && state(&ui) == before,
        "drag-rules-return",
        format!(
            "a drag that came back left an undo step {}, dirty {}, toast {:?}",
            state(&ui).1,
            state(&ui).2,
            state(&ui).3
        ),
    );

    if !ctx.expect(handles_ready(&ui), "drag-rules-handles", "no handles") {
        return;
    }
    let (tip, pulled) = angle_pull(&ui, 25.0);
    let (_, further) = angle_pull(&ui, 45.0);
    model.invoke_drag_begin(0, tip.0, tip.1);
    model.invoke_drag_move(pulled.0, pulled.1, false);
    let applied = wait_until(APPLY_TIMEOUT, || state(&ui).0 != before.0);
    ui.global::<EditorModel>().invoke_undo();
    pump(200);
    model.invoke_drag_move(further.0, further.1, false);
    let stopped = wait_until(APPLY_TIMEOUT, || !model.get_dragging());
    ctx.expect(
        applied && stopped && state(&ui).3 == DESIGN_MOVED && state(&ui).0 == before.0,
        "drag-rules-foreign-edit",
        format!(
            "an edit under the drag did not stop it: toast {:?}",
            state(&ui).3
        ),
    );
    ctx.check_health("shared drag rules");
}

/// A linked ladder `Step1`, `Step2 = Step1 + 4`, `Step3 = Step1 + 8` on a template design, with
/// `Step1` selected and its handles up.
fn ladder_with_handles(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !template_design(ctx, Card::First) {
        return false;
    }
    ui.global::<RelationModel>()
        .invoke_generate_step_series_linked(
            "Step".into(),
            "30".into(),
            "4".into(),
            "3".into(),
            "0:12:96".into(),
            "".into(),
        );
    pump(500);
    let first = ui
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .find(|row| row.name == "Step1")
        .map(|row| row.index);
    first.is_some_and(|row| {
        select_row(ui, row);
        handles_ready(ui)
    })
}

/// The angle of the tier called `Step1` as the design holds it.
fn first_step_angle() -> Option<f64> {
    harness_support::editor_design()?
        .tiers
        .iter()
        .find(|tier| tier.name == "Step1")
        .map(|tier| tier.angle_deg)
}

/// A value the design refuses (a follower would leave 0-90 degrees) is not in the hint,
/// which keeps the angle the design holds. Fails when the window shows the value the pointer
/// asked for.
fn refused_value_hint(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let handles_up = ladder_with_handles(ctx, &ui);
    if !ctx.expect(
        handles_up,
        "drag-refused-handles",
        "the ladder's first step has no handles to drag",
    ) {
        return;
    }
    let model = ui.global::<ManipulateModel>();
    let start = first_step_angle();
    let (tip, small) = angle_pull(&ui, 10.0);
    let (_, far) = angle_pull(&ui, 4000.0);
    let mark = harness_support::message_mark();
    model.invoke_drag_begin(0, tip.0, tip.1);
    model.invoke_drag_move(small.0, small.1, false);
    let applied = wait_until(APPLY_TIMEOUT, || first_step_angle() != start);
    let quiet_after_small = harness_support::messages_since(mark).is_empty();
    let far_mark = harness_support::message_mark();
    model.invoke_drag_move(far.0, far.1, false);
    let refused = wait_until(APPLY_TIMEOUT, || {
        model.get_hint_text().contains("would come out at")
    });
    let quiet_after_far = harness_support::messages_since(mark).is_empty();
    let stored = first_step_angle().unwrap_or_default();
    let hint = model.get_hint_text().to_string();
    ctx.expect(
        applied && refused && hint.starts_with(&format!("Step1 -> {stored:.1} deg")),
        "drag-refused-hint",
        format!("applied {applied}, refused {refused}, design {stored}, hint {hint:?}"),
    );
    ctx.expect(
        quiet_after_small && quiet_after_far,
        "drag-refused-quiet",
        "a message appeared while the pointer was down",
    );
    model.invoke_drag_end();
    pump(300);
    let told = harness_support::messages_since(mark);
    ctx.expect(
        told.iter().filter(|message| message.kind == "error").count() == 1,
        "drag-refused-told-once",
        format!("messages after the release: {told:?}"),
    );
    // The followers are computed in tier order, so the second step is the first one refused.
    ctx.expect_message(far_mark, "error", "Step2 would come out at");
}
