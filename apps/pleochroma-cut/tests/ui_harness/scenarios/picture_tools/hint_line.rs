//! Scenarios: the hint line, its buttons and the facet readout of the wired window, as the
//! picture changes and as the tools and the crystal axis take the pointer.

use super::{component, solved_template};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving, settle_solid_view,
};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, MainWindow, ManipulateModel, PreferencesModel,
    SettingsModel, SolidPreviewModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::manipulate::{crystal_axis::AXIS_HANDLE_HINT, text};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

use super::super::{
    Scenario, existing_install,
    meet_pick::{new_brilliant, prepare_tier},
    shared_browser_rules::design_in,
};

/// How long a step of a journey may take.
const BOUND: Duration = Duration::from_secs(30);
/// The buttons of a facet that is not kept, without Keep, whose label names the facet.
const BUTTONS: [&str; 3] = ["Discard", "Flip", "Symmetric"];

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_clean_picture_says_nothing_about_a_waiting_slice",
            seed: existing_install,
            run: waiting_slice,
        },
        Scenario {
            name: "leaving_the_axis_handle_gives_the_hint_back",
            seed: existing_install,
            run: axis_hint_comes_back,
        },
        Scenario {
            name: "the_axis_handle_is_dead_while_slice_is_on",
            seed: existing_install,
            run: axis_dead_under_slice,
        },
        Scenario {
            name: "pick_meet_shows_no_facet_readout",
            seed: existing_install,
            run: no_readout_in_pick_meet,
        },
        Scenario {
            name: "the_viewport_cancel_leaves_pick_meet_without_editing",
            seed: existing_install,
            run: cancel_pick_from_viewport,
        },
    ]
}

/// Where the picture stands in the window: left, top, width, height.
fn picture(ctx: &mut Ctx<'_>) -> Option<(f32, f32, f32, f32)> {
    let found = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(view) = found else {
        ctx.expect(false, "hint-viewport", "no viewport on screen");
        return None;
    };
    let (at, size) = (view.absolute_position(), view.size());
    Some((at.x, at.y, size.width, size.height))
}

fn event(ui: &MainWindow, event: WindowEvent) {
    ui.window().dispatch_event(event);
    pump(100);
}

fn move_to(ui: &MainWindow, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    event(ui, WindowEvent::PointerMoved { position });
}

fn press(ui: &MainWindow, (x, y): (f32, f32)) {
    move_to(ui, (x, y));
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    event(ui, WindowEvent::PointerPressed { position, button });
}

fn release(ui: &MainWindow, (x, y): (f32, f32)) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    event(ui, WindowEvent::PointerReleased { position, button });
    pump(600);
}

/// Draws a line across the upper part of the stone and cuts the new facet in, so that Keep
/// takes it.
fn slice_the_stone(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<ManipulateModel>();
    model.set_slice_mode(true);
    model.invoke_slice_toggled();
    pump(600);
    let Some((left, top, width, _)) = picture(ctx) else {
        return false;
    };
    let Some((min_x, min_y, max_x, max_y)) = harness_support::solid_stone_bounds(ui) else {
        return ctx.expect(false, "slice-stone", "the stone has no bounds on screen");
    };
    let y = 0.32_f32.mul_add(max_y - min_y, top + min_y);
    let from = (left + (max_x + 24.0).min(width - 4.0), y);
    let to = (left + (min_x - 24.0).max(4.0), y);
    press(ui, from);
    move_to(ui, to);
    release(ui, to);
    if !ctx.wait_for("the line makes a facet", BOUND, || {
        model.get_provisional_active() && model.get_depth_visible()
    }) {
        return false;
    }
    let tip = (model.get_depth_tip_x(), model.get_depth_tip_y());
    let (dx, dy) = (model.get_anchor_x() - tip.0, model.get_anchor_y() - tip.1);
    let step = 35.0 / dx.hypot(dy).max(1.0);
    model.invoke_drag_begin(1, tip.0, tip.1);
    model.invoke_drag_move(dx.mul_add(step, tip.0), dy.mul_add(step, tip.1), false);
    pump(100);
    model.invoke_drag_end();
    ctx.wait_for("the facet can be kept", BOUND, || {
        model.get_provisional_keep_enabled()
    })
}

/// The traced views and the Diagram show nothing of a waiting facet, and Solid has it back.
fn waiting_slice(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1920, 1200);
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    solid.set_view_mode(0);
    pump(600);
    if !slice_the_stone(ctx, &ui) {
        return;
    }
    let tiers = editor.get_tiers().row_count();
    for mode in [1, 4, 3] {
        // As the view switch does: the property, then the callback that follows the picture.
        solid.set_view_mode(mode);
        solid.invoke_view_mode_changed(mode);
        pump(600);
        let hint = model.get_hint_text();
        let shown: Vec<&str> = BUTTONS
            .into_iter()
            .filter(|&label| component(ctx, "HintButton", label).is_some())
            .collect();
        ctx.expect(
            hint.is_empty() && shown.is_empty(),
            "waiting-slice-hidden",
            format!("view {mode}: hint {hint:?}, buttons {shown:?}"),
        );
        driving::stroke(ui.window(), "f");
        driving::stroke(ui.window(), Key::Return);
        pump(200);
        ctx.expect(
            model.get_provisional_active() && editor.get_tiers().row_count() == tiers,
            "waiting-slice-untouched",
            format!("view {mode}: a key reached the hidden facet"),
        );
    }
    solid.set_view_mode(0);
    solid.invoke_view_mode_changed(0);
    pump(600);
    ctx.expect(
        component(ctx, "HintButton", "Discard").is_some(),
        "waiting-slice-back",
        "Solid does not bring the facet's buttons back",
    );
    ctx.wait_for("the facet can be kept again", BOUND, || {
        model.get_provisional_keep_enabled()
    });
    driving::stroke(ui.window(), Key::Return);
    ctx.wait_for("Enter keeps the facet", BOUND, || {
        editor.get_tiers().row_count() == tiers + 1
    });
    ctx.check_health("a waiting slice and the views");
}

/// A sapphire in the Solid view with the crystal axis drawn; where its handle and a point away
/// from it are in the window.
fn axis_setup(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<((f32, f32), (f32, f32))> {
    ctx.app.set_size(1920, 1200);
    if let Err(reason) = design_in(ctx.app, "sapphire") {
        ctx.expect(false, "axis-hint-setup", reason);
        return None;
    }
    ui.global::<PreferencesModel>().set_large_handles(true);
    let solid = ui.global::<SolidPreviewModel>();
    if solid.get_view_mode() != 0 {
        solid.set_view_mode(0);
        solid.invoke_view_mode_changed(0);
    }
    let settings = ui.global::<SettingsModel>();
    settings.set_c_axis_override_enabled(true);
    settings.invoke_c_axis_override_changed(true);
    settings.set_c_axis_tilt_deg(50.0);
    settings.set_c_axis_azimuth_deg(60.0);
    settings.invoke_c_axis_angles_changed(50.0, 60.0);
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_show_axis(true);
    axis.invoke_overlay_changed();
    let settled = settle_solid_view(ui);
    if !ctx.expect(settled.is_ok(), "axis-hint-frame", format!("{settled:?}"))
        || !ctx.wait_for("sapphire shows its primary axis handle", BOUND, || {
            axis.get_overlay_visible()
                && !axis.get_biaxial()
                && !axis.get_second_visible()
                && axis.invoke_hit_test(axis.get_axis_tip_x(), axis.get_axis_tip_y()) == 0
        })
    {
        return None;
    }
    let (left, top, width, height) = picture(ctx)?;
    let tip = (left + axis.get_axis_tip_x(), top + axis.get_axis_tip_y());
    let away = (left + width - 40.0, height.mul_add(0.6, top));
    Some((tip, away))
}

/// Leaving the handle, after a hover and after a drag, brings the selected tier's hint back; S
/// under a lit handle brings the Slice hint.
fn axis_hint_comes_back(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some((tip, away)) = axis_setup(ctx, &ui) else {
        return;
    };
    let model = ui.global::<ManipulateModel>();
    let editor = ui.global::<EditorModel>();
    let Some(crown) = editor.get_tiers().iter().find(|row| row.name == "Crown Main") else {
        ctx.expect(false, "axis-hint-noted", "the sapphire design has no Crown Main");
        return;
    };
    move_to(&ui, away);
    editor.invoke_pick_tier(crown.index);
    if !ctx.wait_for("the selected Crown Main has its angle and depth handles and hint", BOUND, || {
        editor.get_selected_tier_index() == crown.index
            && model.get_handles_visible() && model.get_angle_visible() && model.get_depth_visible()
            && model.get_hint_text().starts_with("Crown Main")
    }) {
        ctx.expect(false, "axis-hint-noted", format!(
            "selected {}, hint {:?}, handles: {}",
            editor.get_selected_tier_index(), model.get_hint_text(), harness_support::handles_hidden_reason(&ui),
        ));
        return;
    }
    let noted = model.get_hint_text();
    let expect_hint = |ctx: &mut Ctx<'_>, wanted: &str, step: &str| {
        let got = model.get_hint_text();
        ctx.expect(
            got.as_str() == wanted,
            "axis-hint",
            format!("{step}: {got:?}, expected {wanted:?}"),
        );
    };
    let axis = ui.global::<CrystalAxisModel>();
    move_to(&ui, tip);
    ctx.expect(axis.get_hovered() == 0, "axis-hint-hover", "the primary handle did not light");
    expect_hint(ctx, AXIS_HANDLE_HINT, "on the tip");
    move_to(&ui, away);
    expect_hint(ctx, &noted, "after the hover");
    press(&ui, tip);
    let moved = (tip.0 + 10.0, tip.1);
    move_to(&ui, moved);
    release(&ui, moved);
    move_to(&ui, away);
    expect_hint(ctx, &noted, "after the drag");

    let Some((left, top, ..)) = picture(ctx) else {
        return;
    };
    let tip = (left + axis.get_axis_tip_x(), top + axis.get_axis_tip_y());
    move_to(&ui, tip);
    driving::stroke(ui.window(), "s");
    pump(300);
    let slice_hint = text::slice_mode_hint(model.get_slice_symmetric(), text::InputStyle::Pointer);
    ctx.expect(
        axis.get_hovered() == -1,
        "axis-hint-dark",
        "the handle stayed lit under the Slice tool",
    );
    expect_hint(ctx, &slice_hint, "after S");
    ctx.check_health("the hint line and the axis handle");
}

/// While Slice is on the axis handle neither lights nor takes a press.
fn axis_dead_under_slice(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some((tip, _)) = axis_setup(ctx, &ui) else {
        return;
    };
    let model = ui.global::<ManipulateModel>();
    let axis = ui.global::<CrystalAxisModel>();
    move_to(&ui, tip);
    if !ctx.expect(axis.get_hovered() == 0, "axis-dead-setup", "the handle could not be hovered before Slice") {
        return;
    }
    model.set_slice_mode(true);
    model.invoke_slice_toggled();
    pump(600);
    let hint = model.get_hint_text();
    move_to(&ui, tip);
    ctx.expect(
        model.get_slice_mode()
            && axis.get_hovered() == -1
            && hint == text::slice_mode_hint(model.get_slice_symmetric(), text::InputStyle::Pointer)
            && model.get_hint_text() == hint,
        "axis-dead-hover",
        format!("hovering gave {:?}", model.get_hint_text()),
    );
    press(&ui, tip);
    ctx.expect(
        !axis.get_dragging(),
        "axis-dead-press",
        "the press grabbed the axis",
    );
    release(&ui, tip);
    ctx.check_health("the axis handle under the Slice tool");
}

/// The facet readout is empty from the arming of pick mode until the pointer moves after it.
fn no_readout_in_pick_meet(ctx: &mut Ctx<'_>) {
    let Some(ui) = new_brilliant(ctx) else {
        return;
    };
    if prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle").is_none() {
        return;
    }
    let solid = ui.global::<SolidPreviewModel>();
    let model = ui.global::<ManipulateModel>();
    ctx.wait_for("Lower Girdle can take a pick", BOUND, || {
        model.get_pick_available()
    });
    let Some((left, top, ..)) = picture(ctx) else {
        return;
    };
    let Some((min_x, min_y, max_x, max_y)) = harness_support::solid_stone_bounds(&ui) else {
        ctx.expect(false, "readout-stone", "the stone has no bounds on screen");
        return;
    };
    let at = (
        left + f32::midpoint(min_x, max_x),
        top + f32::midpoint(min_y, max_y),
    );
    move_to(&ui, at);
    let read = wait_until(BOUND, || {
        pump(100);
        !solid.get_hover_text().is_empty()
    });
    ctx.expect(read, "readout-before", "no readout over the stone");
    model.set_pick_mode(true);
    model.invoke_pick_toggled();
    pump(300);
    let armed = solid.get_hover_text();
    if let Some(generation) = harness_support::editor_generation() {
        harness_support::land_solid_frame(&ui, generation);
    }
    pump(300);
    let landed = solid.get_hover_text();
    move_to(&ui, (at.0 + 5.0, at.1));
    let moved = solid.get_hover_text();
    ctx.expect(
        armed.is_empty() && landed.is_empty() && moved.is_empty(),
        "readout-during-pick",
        format!("armed {armed:?}, frame {landed:?}, move {moved:?}"),
    );
    driving::stroke(ui.window(), Key::Escape);
    ctx.wait_for("Escape leaves pick mode", BOUND, || !model.get_pick_mode());
    pump(600);
    move_to(&ui, at);
    let back = wait_until(BOUND, || {
        pump(100);
        !solid.get_hover_text().is_empty()
    });
    ctx.expect(back, "readout-after", "no readout after pick mode");
    ctx.check_health("the facet readout and pick mode");
}

/// Cancelling a real visible pick restores the slider and the ordinary viewport without an edit.
fn cancel_pick_from_viewport(ctx: &mut Ctx<'_>) {
    let Some(ui) = new_brilliant(ctx) else {
        return;
    };
    let Some(row) = prepare_tier(ctx, &ui, "Lower Girdle", 1, "Pavilion Main, Girdle") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<ManipulateModel>();
    let solid = ui.global::<SolidPreviewModel>();
    if !ctx.wait_for("the selected tier can take a pick", BOUND, || {
        editor.get_selected_tier_index() == row && model.get_pick_available()
    }) {
        return;
    }
    let before = harness_support::editor_design_dump();
    let cutoff = solid.get_tier_cutoff();
    let arm = Control::named("Pick Meet Point in View").inside_component("TierMeetPick");
    let start = match driving::scroll_to(ctx.app, "EditorView", arm)
        .and_then(|()| driving::pointer_press(ctx.app, arm))
    {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "hint-bar-pick", why);
            return;
        }
    };
    let cancel = Control::named("Cancel").kind("HintButton").inside_component("ManipulateHintBar");
    let cancel_count = || {
        let view = crate::support::WindowView::of("MainWindow", &ui);
        cancel.find_all(&view).len()
    };
    let armed = ctx.wait_for("the viewport opens a real pick with rings and its own Cancel", BOUND, || {
        model.get_pick_mode()
            && !model.get_provisional_active()
            && solid.get_tier_cutoff() != cutoff
            && model.get_pick_rings().iter().any(|ring| ring.kind == 0)
            && cancel_count() == 1
    });
    start.judge(armed);
    if !armed {
        return;
    }
    let press = match driving::pointer_press(ctx.app, cancel) {
        Ok(credit) => credit.drives("ManipulateModel.pick_toggled"),
        Err(why) => {
            ctx.expect(false, "hint-bar-cancel", why);
            return;
        }
    };
    let ended = ctx.wait_for("Cancel drops the rings and restores the original Cut slider", BOUND, || {
        !model.get_pick_mode()
            && model.get_pick_rings().row_count() == 0
            && model.get_pick_lit() == -1
            && solid.get_tier_cutoff() == cutoff
            && cancel_count() == 0
    });
    let unchanged = before.is_some()
        && harness_support::editor_design_dump() == before
        && editor.get_selected_tier_index() == row;
    press.judge(ended && unchanged);
    ctx.expect(unchanged, "hint-bar-keeps-design", "viewport Cancel changed the open design or selected tier");
    ctx.check_health("Cancel from the Pick Meet hint bar");
}
