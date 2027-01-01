//! Scenario: Meet Point pick mode on the Standard Round Brilliant.
//!
//! Lower Girdle is made to meet the named facets Pavilion Main and Girdle, which gives it corners to
//! pick from. The journey arms pick mode from the tier form's `Pick Meet Point in View` button, waits for the
//! rings, picks one through `ManipulateModel.pick_click`, checks the row (state, chip, note) and the
//! History tab (one new step), takes the pick back with Undo, arms again from the toolbar's
//! `Pick Meet` pill and leaves with Escape.
//!
//! Two more journeys use the Table set to "Unspecified Vertex": the ring of a stored pick stays
//! on screen with the mode off and is hidden in every view without an editable stone, and
//! the desktop's mode ends and accepts by the editor's rules.

mod rings;

use self::rings::{
    move_cut_slider, plates, ready_to_clear, ring_kinds, select_row, table_has_pick,
};
use super::{
    Scenario,
    design_helpers::TALL_INSPECTOR,
    editor::{Card, expect_template_replacement, show_edit_tab, template_design, undo},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;

/// `EditorModel.inspector_tab` of the Tier form.
const TIER_TAB: i32 = 0;
/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// `EditorModel.meet_pick_state` of a tier without a pick.
const STATE_NONE: i32 = 0;
/// `EditorModel.meet_pick_state` of a pick that holds.
const STATE_MET: i32 = 1;

/// A tall window, so the whole Tier form is inside the dock, and wide enough that the viewport
/// keeps the toolbar's Pick Meet pill (not the Show menu).
const WIDE: u32 = 2400;
const TALL: u32 = 3200;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "meet_pick_mode",
            seed: existing_install,
            run: meet_pick_mode,
        },
        Scenario {
            name: "meet_pick_resting_ring",
            seed: existing_install,
            run: resting_ring,
        },
        Scenario {
            name: "meet_pick_lifecycle",
            seed: existing_install,
            run: mode_lifecycle,
        },
    ]
}

/// Shows the inspector tab `tab`, opened and tall enough to hold its body.
fn show_inspector_tab(ui: &MainWindow, tab: i32) {
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(tab);
    editor.set_inspector_height(TALL_INSPECTOR);
    pump(150);
}

/// The number of History rows once the History tab is showing (the list is filled only while the
/// tab is on screen), with the Tier form shown again afterwards. `None` records the finding.
fn history_rows(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<usize> {
    let history = ui.global::<HistoryModel>();
    show_inspector_tab(ui, HISTORY_TAB);
    let listed = ctx.wait_for(
        "the History tab lists its steps",
        Duration::from_secs(3),
        || history.get_rows().row_count() >= 1,
    );
    let rows = history.get_rows().row_count();
    show_inspector_tab(ui, TIER_TAB);
    listed.then_some(rows)
}

/// The centre of the first ring a click can pick (`kind` 0), in the viewport's logical pixels.
fn first_valid_ring(ui: &MainWindow) -> Option<(f32, f32)> {
    ui.global::<ManipulateModel>()
        .get_pick_rings()
        .iter()
        .find(|ring| ring.kind == 0)
        .map(|ring| (ring.x, ring.y))
}

/// Puts the window back at the scenario's wide, tall size: `sweep_main_at_sizes` ends at the
/// harness default size, where the toolbar folds the Pick Meet pill into the Show menu.
fn restore_size(ctx: &Ctx<'_>) {
    ctx.app.set_size(WIDE, TALL);
    pump(200);
}

/// Waits until pick mode shows at least one pickable ring.
fn wait_for_rings(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str) -> bool {
    let shown = ctx.wait_for(label, Duration::from_secs(30), || {
        first_valid_ring(ui).is_some()
    });
    if !shown {
        let report = harness_support::meet_pick_report(ui);
        ctx.expect(false, "pick-rings-state", format!("{label}: {report}"));
    }
    shown
}

/// Presses Escape in the main window.
fn press_escape(ui: &MainWindow) {
    driving::stroke_for(ui.window(), Key::Escape, 150);
}

/// The row of the tier called `name`.
fn row_named(ui: &MainWindow, name: &str) -> Option<i32> {
    let tiers = ui.global::<EditorModel>().get_tiers();
    let index = (0..tiers.row_count()).find(|&i| {
        tiers
            .row_data(i)
            .is_some_and(|row| row.name.as_str() == name)
    })?;
    i32::try_from(index).ok()
}

/// The row of the tier called `name`, or a finding: the template changed.
fn expect_row(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> Option<i32> {
    let row = row_named(ui, name);
    ctx.expect(
        row.is_some(),
        "pick-tier",
        format!("the Standard Round Brilliant has no tier named {name}"),
    );
    row
}

/// Makes the tier called `name` meet as `kind` and `meets` say (the Meets choice and its
/// text), selects it, waits for the solve and returns its row.
pub(super) fn prepare_tier(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    name: &str,
    kind: i32,
    meets: &str,
) -> Option<i32> {
    let editor = ui.global::<EditorModel>();
    let row = expect_row(ctx, ui, name)?;
    let item = editor.get_tiers().row_data(usize::try_from(row).ok()?)?;
    editor.set_selected_tier_index(row);
    show_inspector_tab(ui, TIER_TAB);
    editor.invoke_save_tier(
        row,
        item.angle_full,
        kind,
        meets.into(),
        item.name,
        item.indices_full,
    );
    pump(300);
    ctx.wait_for("the Facets edit solves", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    Some(row)
}

/// Arms pick mode and waits for the rings. `press` is the label of the control clicked. A
/// missing control is a finding, never replaced by the two setter writes
/// it would make, so a removed or unreachable Meet Pick button fails the scenario. Returns
/// whether the mode is armed with a pickable ring in view.
fn arm(ctx: &mut Ctx<'_>, ui: &MainWindow, press: &str) -> bool {
    let manipulate = ui.global::<ManipulateModel>();
    let credit = match driving::press(ctx.app, Control::named(press)) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(
                false,
                "pick-button-missing",
                format!("no control labelled {press:?} could be pressed to arm pick mode: {why}"),
            );
            return false;
        }
    };
    pump(150);
    let armed = ctx.wait_for(
        &format!("{press} arms pick mode"),
        Duration::from_secs(5),
        || manipulate.get_pick_mode(),
    );
    credit.judge(armed);
    armed && wait_for_rings(ctx, ui, &format!("{press} shows rings"))
}

/// A new Standard Round Brilliant, solved, in a window that keeps the Pick Meet pill.
pub(super) fn new_brilliant(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    // Tall enough that the dock shows the whole Tier form, including its Meet Point row, and
    // wide enough that the viewport keeps the toolbar's Pick Meet pill (not the Show menu).
    ctx.app.set_size(WIDE, TALL);
    pump(200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    Some(ui)
}

/// Arm, rings, pick, row states, History, Undo, arm again, Escape.
fn meet_pick_mode(ctx: &mut Ctx<'_>) {
    let Some(ui) = new_brilliant(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let available = ctx.wait_for(
        "Lower Girdle can take a pick",
        Duration::from_secs(10),
        || manipulate.get_pick_available(),
    );
    if !available {
        ctx.report.note(format!(
            "meet_pick_mode: pick_blocked_reason = {:?}",
            manipulate.get_pick_blocked_reason()
        ));
        return;
    }
    ctx.expect(
        editor.get_meet_pick_state() == STATE_NONE,
        "pick-row-none",
        format!(
            "a tier without a pick reports row state {}",
            editor.get_meet_pick_state()
        ),
    );
    let Some(rows_before) = history_rows(ctx, &ui) else {
        return;
    };
    if pick_a_corner(ctx, &ui, rows_before) {
        undo_and_leave(ctx, &ui);
    }
}

/// Arms pick mode from the tier form, picks the first ring and checks the row and the History
/// tab. Returns whether a corner was picked and checked.
fn pick_a_corner(ctx: &mut Ctx<'_>, ui: &MainWindow, rows_before: usize) -> bool {
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    // Arm from the tier form's button.
    if !arm(ctx, ui, "Pick Meet Point in View") {
        ctx.check_health("pick mode armed");
        return false;
    }
    pump(300);
    ctx.check_health("pick mode armed");
    ctx.sweep_main_at_sizes("Design place in pick mode");
    restore_size(ctx);
    wait_for_rings(ctx, ui, "rings after the size sweep");
    // The sweep resized the window and the picture; the rings are placed again as the frames for
    // the restored size land. Move the pointer over the first ring as a moving pointer would,
    // until one lights.
    let mut hovered = None;
    let lit = wait_until(Duration::from_secs(10), || {
        let Some((x, y)) = first_valid_ring(ui) else {
            return false;
        };
        manipulate.invoke_pick_hover(x, y);
        hovered = Some((x, y));
        manipulate.get_pick_lit() >= 0
    });
    let Some((x, y)) = hovered else {
        manipulate.set_pick_mode(false);
        manipulate.invoke_pick_toggled();
        return false;
    };
    if !ctx.expect(
        lit,
        "pick-ring-lights",
        format!(
            "the ring at ({x}, {y}) did not light under the pointer: pick_lit={}, pick_mode={}, pick_available={}, rings={}",
            manipulate.get_pick_lit(),
            manipulate.get_pick_mode(),
            manipulate.get_pick_available(),
            manipulate.get_pick_rings().row_count()
        ),
    ) {
        manipulate.set_pick_mode(false);
        manipulate.invoke_pick_toggled();
        return false;
    }

    // Pick the ring.
    manipulate.invoke_pick_click(x, y);
    ctx.wait_for("the pick ends pick mode", Duration::from_secs(10), || {
        !manipulate.get_pick_mode()
    });
    ctx.wait_for("the row holds the pick", Duration::from_secs(30), || {
        editor.get_meet_pick_state() == STATE_MET
    });
    ctx.expect(
        editor.get_meet_pick_chip().contains('\u{b7}') && !editor.get_meet_pick_note().is_empty(),
        "pick-row-names",
        format!(
            "chip {:?}, note {:?}",
            editor.get_meet_pick_chip(),
            editor.get_meet_pick_note()
        ),
    );
    ctx.check_health("corner picked");
    ctx.sweep_main_at_sizes("Tier form with a picked corner");
    restore_size(ctx);
    let Some(rows_after) = history_rows(ctx, ui) else {
        return false;
    };
    ctx.expect(
        rows_after == rows_before + 1,
        "pick-one-history-step",
        format!("History held {rows_before} row(s) before the pick and {rows_after} after"),
    );
    true
}

/// Undo takes the pick back, the toolbar's pill arms again and Escape leaves without an edit.
fn undo_and_leave(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    // Undo takes the pick back.
    if !undo(ctx, || editor.get_meet_pick_state() == STATE_NONE) {
        return;
    }
    // Without a pick the chip says who chooses the corner: the tier still meets its two names.
    ctx.expect(
        editor.get_meet_pick_chip() == "Shallowest of the names",
        "pick-undo-chip",
        format!(
            "the chip reads {:?} after Undo",
            editor.get_meet_pick_chip()
        ),
    );

    // Arm from the toolbar's pill, leave with Escape; no edit is made.
    if arm(ctx, ui, "Pick Meet") {
        press_escape(ui);
        let left = ctx.wait_for("Escape leaves pick mode", Duration::from_secs(3), || {
            !manipulate.get_pick_mode()
        });
        if !left {
            manipulate.set_pick_mode(false);
            manipulate.invoke_pick_toggled();
        }
        ctx.expect(
            editor.get_can_redo() && editor.get_meet_pick_state() == STATE_NONE,
            "pick-escape-no-edit",
            "leaving pick mode with Escape changed the design",
        );
    }
    ctx.check_health("pick mode left");
}

/// A valid ring under the pointer that lights, so a click there reaches it on this frame.
fn lit_valid_ring(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(f32, f32)> {
    let manipulate = ui.global::<ManipulateModel>();
    let mut at = None;
    let lit = wait_until(Duration::from_secs(30), || {
        let Some((x, y)) = first_valid_ring(ui) else {
            return false;
        };
        manipulate.invoke_pick_hover(x, y);
        at = Some((x, y));
        manipulate.get_pick_lit() >= 0
    });
    if ctx.expect(
        lit,
        "pick-ring-lights",
        "no pickable ring lit under the pointer",
    ) {
        at
    } else {
        None
    }
}

/// The Table of a new brilliant set to "Unspecified Vertex" and able to take a pick.
fn table_to_pick(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    let ui = new_brilliant(ctx)?;
    let row = prepare_tier(ctx, &ui, "Table", 0, "")?;
    let manipulate = ui.global::<ManipulateModel>();
    ctx.wait_for("the Table can take a pick", Duration::from_secs(10), || {
        manipulate.get_pick_available()
    })
    .then_some((ui, row))
}

/// After a pick the mode is off, and exactly the picked corner's
/// ring and its plate stay on screen; every view without an editable stone, a deselection, a
/// tier without a pick and Clear take them away. Fails if the overlay needs pick mode again.
fn resting_ring(ctx: &mut Ctx<'_>) {
    let picking = table_to_pick(ctx);
    ctx.expect(
        picking.is_some(),
        "resting-table",
        "the Table of the new brilliant could not be made ready for a pick",
    );
    let Some((ui, row)) = picking else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    ctx.expect(
        ring_kinds(&ui).is_empty(),
        "resting-without-pick",
        "a tier without a pick shows a ring",
    );
    if !arm(ctx, &ui, "Pick Meet") {
        return;
    }
    let Some((x, y)) = lit_valid_ring(ctx, &ui) else {
        return;
    };
    let lit = usize::try_from(manipulate.get_pick_lit()).ok();
    let Some(corner) = lit.and_then(|i| manipulate.get_pick_rings().row_data(i)) else {
        ctx.expect(
            false,
            "pick-ring-corner",
            format!(
                "the lit ring {lit:?} is not in the list of {} rings",
                manipulate.get_pick_rings().row_count()
            ),
        );
        return;
    };
    // The plate of a stored pick: the corner's tier names, then "Table meets here".
    let title = format!("{}. Table meets here", corner.label);
    manipulate.invoke_pick_click(x, y);
    let resting = wait_until(Duration::from_secs(30), || {
        !manipulate.get_pick_mode()
            && editor.get_meet_pick_state() == STATE_MET
            && ring_kinds(&ui) == [2]
            && plates(ctx.app, &title) == 1
    });
    if !ctx.expect(
        resting,
        "resting-ring-drawn",
        format!(
            "after the pick: mode={}, rings={:?}, plates {title:?}={}",
            manipulate.get_pick_mode(),
            ring_kinds(&ui),
            plates(ctx.app, &title)
        ),
    ) {
        return;
    }
    suppressed_views_hide_the_ring(ctx, &ui, &title);
    leave_and_return(ctx, &ui, row, &title);
    ctx.check_health("resting pick ring");
}

/// A traced picture without the Solid layer, another design's picture and the Diagram show no
/// ring plate. In the first two the ring data stays, so it is the view's guard that hides it;
/// a landed Diagram frame takes the data away (`rings::refresh_resting`), so it comes last.
fn suppressed_views_hide_the_ring(ctx: &mut Ctx<'_>, ui: &MainWindow, title: &str) {
    let solid = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    // The solve of the pick rebuilds the ring data, which is empty for a moment.
    let check = |ctx: &mut Ctx<'_>, view: &str, kept: &[i32]| {
        pump(200);
        let hidden = wait_until(Duration::from_secs(10), || {
            plates(ctx.app, title) == 0 && ring_kinds(ui) == kept
        });
        ctx.expect(
            hidden,
            "resting-ring-suppressed",
            format!(
                "{view}: {} plate(s), rings {:?}; {}",
                plates(ctx.app, title),
                ring_kinds(ui),
                harness_support::meet_pick_report(ui)
            ),
        );
    };
    solid.set_view_mode(1);
    check(ctx, "traced picture without the Solid layer", &[2]);
    solid.set_view_mode(0);
    viewport.set_view_owner(2);
    check(ctx, "another design's picture", &[2]);
    viewport.set_view_owner(1);
    solid.set_view_mode(3);
    solid.invoke_tier_cutoff_changed();
    check(ctx, "Diagram", &[]);
    solid.set_view_mode(0);
    solid.invoke_tier_cutoff_changed();
    let back = wait_until(Duration::from_secs(10), || plates(ctx.app, title) == 1);
    ctx.expect(
        back,
        "resting-ring-back",
        "the ring does not come back with the editable stone",
    );
}

/// Deselection, a tier without a pick, pick mode (which shows candidates) and Clear.
fn leave_and_return(ctx: &mut Ctx<'_>, ui: &MainWindow, row: i32, title: &str) {
    let manipulate = ui.global::<ManipulateModel>();
    let gone = |ctx: &mut Ctx<'_>, when: &str| {
        let held = wait_until(Duration::from_secs(10), || {
            ring_kinds(ui).is_empty() && plates(ctx.app, title) == 0
        });
        ctx.expect(
            held,
            "resting-ring-gone",
            format!("{when}: rings {:?}", ring_kinds(ui)),
        )
    };
    let back = |ctx: &mut Ctx<'_>| {
        let held = wait_until(Duration::from_secs(10), || {
            ring_kinds(ui) == [2] && plates(ctx.app, title) == 1
        });
        ctx.expect(
            held,
            "resting-ring-back",
            "reselecting the Table shows no ring",
        );
    };
    select_row(ui, -1);
    gone(ctx, "nothing selected");
    select_row(ui, row);
    back(ctx);
    let Some(other) = expect_row(ctx, ui, "Crown Main") else {
        return;
    };
    select_row(ui, other);
    gone(ctx, "a tier without a pick");
    select_row(ui, row);
    back(ctx);
    if arm(ctx, ui, "Pick Meet") {
        ctx.expect(
            ring_kinds(ui).contains(&0),
            "rearm-candidates",
            format!("arming again offers no candidate: {:?}", ring_kinds(ui)),
        );
        press_escape(ui);
        ctx.wait_for("Escape leaves pick mode", Duration::from_secs(3), || {
            !manipulate.get_pick_mode()
        });
    }
    show_inspector_tab(ui, TIER_TAB);
    if !ready_to_clear(ctx, ui, row) {
        return;
    }
    let clear = Control::named("Clear Picked Meet Point").inside_component("EditorInspector");
    let pressed = driving::scroll_to(ctx.app, "EditorInspector", clear)
        .and_then(|()| driving::press(ctx.app, clear));
    match pressed {
        Ok(credit) => {
            let removed = gone(ctx, "after Clear");
            let stored_pick_gone = ctx.expect(
                table_has_pick(row) == Some(false),
                "clear-pick-stored",
                "Clear did not remove the Table's stored Meet Point",
            );
            credit.judge(removed && stored_pick_gone);
        }
        Err(why) => {
            ctx.expect(false, "clear-pick-missing", why);
        }
    }
}

/// The desktop's mode parks and restores the Cut slider, outlives a
/// stale and a current frame, ends for a selection change, a hand-moved slider, an edit and a
/// replaced design, and only a ring of the world as it was armed cuts the tier.
fn mode_lifecycle(ctx: &mut Ctx<'_>) {
    let Some((ui, row)) = table_to_pick(ctx) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    // The Table is cut last, so "before the Table" is the next-to-last Cut position.
    let parked = solid.get_cut_step_count() - 2;
    move_cut_slider(&ui, 2);
    if !arm(ctx, &ui, "Pick Meet") {
        return;
    }
    await_parked_frame(ctx, &ui, parked);
    frames_keep_the_mode(ctx, &ui, parked);
    exits_restore_the_slider(ctx, &ui, row, parked);
    only_the_armed_world_accepts(ctx, &ui, row);
    ctx.check_health("pick mode lifecycle");
}

/// Waits for the frame of the parked cut. The rings of `arm` come from the frame on screen,
/// and the frames of slider 2 and of the parking are still being drawn on the worker threads.
fn await_parked_frame(ctx: &mut Ctx<'_>, ui: &MainWindow, parked: i32) {
    let tiers = usize::try_from(parked + 1).ok();
    let landed = wait_until(Duration::from_secs(30), || {
        harness_support::shown_cut_tiers() == tiers
    });
    ctx.expect(
        landed,
        "pick-parked-frame",
        format!(
            "no frame of the parked cut landed: {}",
            harness_support::meet_pick_report(ui)
        ),
    );
}

/// A late frame of an older generation and the current frame both leave the mode armed.
fn frames_keep_the_mode(ctx: &mut Ctx<'_>, ui: &MainWindow, parked: i32) {
    let manipulate = ui.global::<ManipulateModel>();
    let solid = ui.global::<SolidPreviewModel>();
    ctx.expect(
        solid.get_tier_cutoff() == parked,
        "pick-parks",
        format!(
            "arming parked the slider on {} instead of {parked}",
            solid.get_tier_cutoff()
        ),
    );
    let Some(generation) = harness_support::editor_generation() else {
        ctx.expect(false, "pick-generation", "no live design");
        return;
    };
    for stamp in [generation.saturating_sub(1), generation] {
        let before = harness_support::meet_pick_report(ui);
        harness_support::land_solid_frame(ui, stamp);
        let landed = harness_support::meet_pick_report(ui);
        pump(100);
        ctx.expect(
            manipulate.get_pick_mode() && first_valid_ring(ui).is_some(),
            "pick-outlives-frame",
            format!(
                "the frame of generation {stamp} ended the mode or its rings. Before: {before}. \
                 Right after: {landed}. Then: {}",
                harness_support::meet_pick_report(ui)
            ),
        );
    }
}

/// Selection, hand-moved slider and edit end the mode; only the hand-moved slider stays where
/// it is.
fn exits_restore_the_slider(ctx: &mut Ctx<'_>, ui: &MainWindow, row: i32, parked: i32) {
    let manipulate = ui.global::<ManipulateModel>();
    let solid = ui.global::<SolidPreviewModel>();
    let ends = |ctx: &mut Ctx<'_>, why: &str, cutoff: i32| {
        let held = wait_until(Duration::from_secs(10), || {
            !manipulate.get_pick_mode() && solid.get_tier_cutoff() == cutoff
        });
        ctx.expect(
            held,
            "pick-exit",
            format!(
                "{why}: mode={}, slider={} (expected {cutoff})",
                manipulate.get_pick_mode(),
                solid.get_tier_cutoff()
            ),
        );
    };
    let Some(other) = expect_row(ctx, ui, "Crown Main") else {
        return;
    };
    select_row(ui, other);
    ends(ctx, "another tier selected", 2);
    select_row(ui, row);
    if arm(ctx, ui, "Pick Meet") {
        ctx.expect(
            solid.get_tier_cutoff() == parked,
            "pick-parks-again",
            "arming again did not park the slider",
        );
        move_cut_slider(ui, 1);
        ends(ctx, "slider moved by hand", 1);
    }
    move_cut_slider(ui, 2);
    if arm(ctx, ui, "Pick Meet") {
        let editor = ui.global::<EditorModel>();
        editor.invoke_undo();
        ends(ctx, "Undo", 2);
        editor.invoke_redo();
        pump(300);
        ctx.wait_for("Redo solves", Duration::from_secs(30), || {
            !editor.get_solve_running()
        });
        select_row(ui, row);
    }
}

/// A click that outlived its slider cuts nothing; a current one cuts once; a design replaced
/// while armed takes the mode and its rings with it.
fn only_the_armed_world_accepts(ctx: &mut Ctx<'_>, ui: &MainWindow, row: i32) {
    let manipulate = ui.global::<ManipulateModel>();
    let solid = ui.global::<SolidPreviewModel>();
    move_cut_slider(ui, 2);
    if !arm(ctx, ui, "Pick Meet") {
        return;
    }
    let Some((x, y)) = lit_valid_ring(ctx, ui) else {
        return;
    };
    let before = harness_support::design_revision();
    // No frame lands between the slider move and the click.
    solid.set_tier_cutoff(1);
    manipulate.invoke_pick_click(x, y);
    ctx.expect(
        !manipulate.get_pick_mode()
            && harness_support::design_revision() == before
            && solid.get_tier_cutoff() == 1,
        "stale-click-cuts-nothing",
        "a click after the slider moved cut the tier or restored the slider",
    );
    solid.invoke_tier_cutoff_changed();
    pump(300);
    if !arm(ctx, ui, "Pick Meet") {
        return;
    }
    let Some((x, y)) = lit_valid_ring(ctx, ui) else {
        return;
    };
    manipulate.invoke_pick_click(x, y);
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the current ring cuts the Table",
        Duration::from_secs(30),
        || editor.get_meet_pick_state() == STATE_MET,
    );
    let after = harness_support::design_revision();
    ctx.expect(
        before
            .zip(after)
            .is_some_and(|((epoch, was), (same, now))| epoch == same && now == was + 1),
        "pick-applies-once",
        format!("one pick moved the design from {before:?} to {after:?}"),
    );
    select_row(ui, row);
    if arm(ctx, ui, "Pick Meet") {
        if !expect_template_replacement(ctx, Card::First, "replace-design") {
            return;
        }
        let gone = wait_until(Duration::from_secs(10), || {
            !manipulate.get_pick_mode()
                && ring_kinds(ui).is_empty()
                && solid.get_tier_cutoff() == -1
        });
        ctx.expect(
            gone,
            "replaced-design-ends-the-pick",
            format!(
                "mode={}, rings={:?}, slider={}",
                manipulate.get_pick_mode(),
                ring_kinds(ui),
                solid.get_tier_cutoff()
            ),
        );
    }
}
