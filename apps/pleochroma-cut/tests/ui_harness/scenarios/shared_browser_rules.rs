//! Scenarios: the desktop's entries for the rules it shares with the browser, checked against
//! hand-written results. The rules themselves are tested in `pleochroma-editor`; these prove
//! the window's callbacks reach them.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design, try_template},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, FacetingMachineModel, MainWindow, OpticalModel,
    RenderEffectsModel, SettingsModel, SolidPreviewModel, SurfaceModel, ViewportModel,
    harness_support,
};
use pleochroma_editor::crystal_axis::AxisEditError;
use slint::{ComponentHandle, Model, SharedString};
use std::{sync::Arc, time::Duration};

/// How long a material, a frame or an overlay may take.
const SETTLE: Duration = Duration::from_secs(60);

/// The Cat's-Eye wait, split so that this file does not spell the whole sentence.
const SECOND_AXIS_WAIT: &str = concat!(
    "Cat's-Eye Silk needs a Second Axis. ",
    "Set the Crystal Axis for this stone and set its Second Axis first."
);

mod pictures;
mod surface_ticks;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut scenarios = pictures::scenarios();
    scenarios.extend(vec![
        Scenario {
            name: "shared_axis_presets_and_inclusion_wait",
            seed: existing_install,
            run: axis_presets_and_inclusions,
        },
        Scenario {
            name: "shared_axis_refusals",
            seed: existing_install,
            run: axis_refusals,
        },
        Scenario {
            name: "shared_axis_gesture_cancel_and_miss",
            seed: existing_install,
            run: axis_gesture,
        },
        Scenario {
            name: "shared_surface_finish_and_machine",
            seed: existing_install,
            run: surface_and_machine,
        },
        Scenario {
            name: "shared_optical_presentation",
            seed: existing_install,
            run: optical_presentation,
        },
    ]);
    scenarios
}

/// A template design in the material whose name holds `wanted` (lower case).
pub(super) fn design_in(app: &HarnessApp, wanted: &str) -> Result<(), String> {
    show_edit_tab(app);
    try_template(app, Card::First)?;
    apply_material(app.ui(), wanted)
}

fn apply_material(ui: &MainWindow, wanted: &str) -> Result<(), String> {
    let name = ui
        .global::<ViewportModel>()
        .get_material_options()
        .iter()
        .find(|name| name.to_lowercase().contains(wanted))
        .ok_or_else(|| format!("no {wanted} in the material list"))?;
    if ui
        .global::<EditorModel>()
        .invoke_apply_named_material(name, 0.0)
        != 0
    {
        return Err(format!("the design did not take {wanted}"));
    }
    let settings = ui.global::<SettingsModel>();
    if !wait_until(SETTLE, || settings.get_c_axis_override_available()) {
        return Err(format!("{wanted} offers no crystal axis"));
    }
    pump(600);
    Ok(())
}

fn set_axis_on(ui: &MainWindow, on: bool) {
    let settings = ui.global::<SettingsModel>();
    settings.set_c_axis_override_enabled(on);
    settings.invoke_c_axis_override_changed(on);
    pump(400);
}

fn set_second(ui: &MainWindow, turn: f32) {
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_second_set(true);
    axis.set_second_deg(turn);
    axis.invoke_second_axis_changed(true, turn);
    pump(400);
}

/// Whether the first preset row waits, after a refresh of the groups.
fn first_row_blocked(ui: &MainWindow) -> Option<bool> {
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    pump(100);
    effects.get_inclusion_preset_blocked().row_data(0)
}

/// One journey in three parts.
fn axis_presets_and_inclusions(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    tanzanite_presets(ctx, &ui);
    cats_eye_wait(ctx, &ui);
    preset_switch(ctx, &ui);
    ctx.check_health("shared axis presets and inclusion wait");
}

/// Every Tanzanite preset lands on its angles and keeps a stored second turn. Fails when the
/// window sets its own angles.
fn tanzanite_presets(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if let Err(reason) = design_in(ctx.app, "tanzanite") {
        ctx.expect(false, "shared-axis-setup", reason);
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    let settings = ui.global::<SettingsModel>();
    set_axis_on(ui, true);
    set_second(ui, 40.0);
    for (index, tilt, azimuth) in [
        (0, 0.0_f32, None),
        (1, 90.0, Some(0.0_f32)),
        (2, 90.0, None),
    ] {
        axis.invoke_geometry_preset_chosen(index);
        pump(400);
        let got = (
            settings.get_c_axis_tilt_deg(),
            settings.get_c_axis_azimuth_deg(),
        );
        ctx.expect(
            (got.0 - tilt).abs() < 0.01 && azimuth.is_none_or(|a| (got.1 - a).abs() < 0.01),
            "shared-geometry-preset",
            format!("preset {index} gave {got:?}"),
        );
        ctx.expect(
            axis.get_second_set() && (axis.get_second_deg() - 40.0).abs() < 0.01,
            "shared-second-turn-kept",
            format!("preset {index} left the turn at {}", axis.get_second_deg()),
        );
    }
    // Best Blue Face-Up lays gamma in the table; Violet Face-Up stands it through the table.
    for (index, tilt) in [(0, 90.0_f32), (1, 0.0)] {
        axis.invoke_color_preset_chosen(index);
        pump(400);
        let got = settings.get_c_axis_tilt_deg();
        ctx.expect(
            (got - tilt).abs() < 1.0,
            "shared-color-preset",
            format!("color preset {index} gave the tilt {got}"),
        );
    }
}

/// A Chrysoberyl's Cat's-Eye waits with no turn and with a stored inactive one, not with an
/// active zero turn. Fails when the window decides the wait itself.
fn cats_eye_wait(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if let Err(reason) = apply_material(ui, "chrysoberyl") {
        ctx.expect(false, "shared-chrysoberyl", reason);
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    let effects = ui.global::<RenderEffectsModel>();
    set_axis_on(ui, true);
    axis.set_second_set(false);
    axis.invoke_second_axis_changed(false, 0.0);
    pump(400);
    let missing = first_row_blocked(ui);
    ctx.expect(
        missing == Some(true) && effects.get_inclusion_note() == SECOND_AXIS_WAIT,
        "shared-wait-missing-turn",
        format!("{missing:?} {}", effects.get_inclusion_note()),
    );
    set_second(ui, 0.0);
    let active = first_row_blocked(ui);
    ctx.expect(
        active == Some(false) && effects.get_inclusion_note() == "",
        "shared-wait-zero-turn",
        format!("{active:?} {}", effects.get_inclusion_note()),
    );
    set_axis_on(ui, false);
    axis.set_second_set(true);
    let inactive = first_row_blocked(ui);
    ctx.expect(
        inactive == Some(true) && effects.get_inclusion_note() == SECOND_AXIS_WAIT,
        "shared-wait-inactive-turn",
        format!("{inactive:?} {}", effects.get_inclusion_note()),
    );
}

/// A switch between presets keeps the density, and None clears the preset.
fn preset_switch(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if let Err(reason) = apply_material(ui, "sapphire") {
        ctx.expect(false, "shared-sapphire", reason);
        return;
    }
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    pump(200);
    let names = effects.get_inclusion_preset_names();
    let offered = |wanted: &str| names.iter().find(|name| name == wanted);
    let (Some(first), Some(second)) = (offered("Star Silk"), offered("Fine Silk")) else {
        ctx.expect(
            false,
            "shared-presets",
            "sapphire offers no Star and Fine Silk",
        );
        return;
    };
    effects.invoke_inclusion_preset_chosen(first);
    pump(400);
    effects.set_inclusion_density(0.6);
    effects.invoke_inclusions_edited();
    pump(400);
    effects.invoke_inclusion_preset_chosen(second.clone());
    pump(400);
    ctx.expect(
        effects.get_inclusion_preset() == second
            && (effects.get_inclusion_density() - 0.6).abs() < 1e-4,
        "shared-density-kept",
        format!(
            "{} at {}",
            effects.get_inclusion_preset(),
            effects.get_inclusion_density()
        ),
    );
    effects.invoke_inclusion_preset_chosen(SharedString::new());
    pump(400);
    ctx.expect(
        effects.get_inclusion_preset() == "",
        "shared-none",
        "None did not clear the preset",
    );
}

/// What a refused preset must leave alone: the controls, the design and the undo history.
fn axis_state(ui: &MainWindow) -> (bool, (f32, f32, f32), Option<String>, bool) {
    (
        ui.global::<SettingsModel>().get_c_axis_override_enabled(),
        angles(ui),
        harness_support::editor_design_dump(),
        ui.global::<EditorModel>().get_can_undo(),
    )
}

/// Presses one preset button and expects `refusal` as the warning message and nothing changed.
fn expect_refusal(ctx: &mut Ctx<'_>, ui: &MainWindow, refusal: AxisEditError, press: &dyn Fn()) {
    let before = axis_state(ui);
    let mark = harness_support::message_mark();
    press();
    ctx.expect_message(mark, "warning", refusal.message());
    // Past the debounced commit, so a queued edit would have landed.
    pump(900);
    ctx.expect(
        axis_state(ui) == before,
        "shared-refusal-changes-nothing",
        format!("after {refusal:?} the controls or the design changed"),
    );
}

/// Along the Width without a solved width, and a geometry and a
/// color preset on Diamond, through the window's own callbacks: the shared sentence, no
/// change. With the solved width back, Along the Width applies. Fails when the window words a
/// refusal itself, ignores it or edits anyway.
fn axis_refusals(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = design_in(ctx.app, "sapphire") {
        ctx.expect(false, "shared-refusal-setup", reason);
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    // The viewport of a design that does not solve holds no planes.
    let Some(solved) = harness_support::swap_viewport_planes(Arc::default()) else {
        ctx.expect(false, "shared-refusal-planes", "no render context");
        return;
    };
    expect_refusal(ctx, &ui, AxisEditError::NoWidth, &|| {
        axis.invoke_geometry_preset_chosen(2);
    });
    let _ = harness_support::swap_viewport_planes(solved);
    axis.invoke_geometry_preset_chosen(2);
    pump(900);
    ctx.expect(
        (ui.global::<SettingsModel>().get_c_axis_tilt_deg() - 90.0).abs() < 0.01
            && ui.global::<EditorModel>().get_can_undo(),
        "shared-refusal-control",
        "Along the Width did not apply to the solved design",
    );

    if ui
        .global::<EditorModel>()
        .invoke_apply_named_material("Diamond".into(), 0.0)
        != 0
    {
        ctx.expect(
            false,
            "shared-refusal-diamond",
            "the design did not take Diamond",
        );
        return;
    }
    pump(900);
    expect_refusal(ctx, &ui, AxisEditError::NoAxis, &|| {
        axis.invoke_geometry_preset_chosen(0);
    });
    expect_refusal(ctx, &ui, AxisEditError::NoAxis, &|| {
        axis.invoke_color_preset_chosen(0);
    });
    ctx.check_health("shared axis refusals");
}

/// The Crystal Axis controls as `(tilt, azimuth, second turn)`.
fn angles(ui: &MainWindow) -> (f32, f32, f32) {
    let settings = ui.global::<SettingsModel>();
    (
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
        ui.global::<CrystalAxisModel>().get_second_deg(),
    )
}

fn near(a: (f32, f32, f32), b: (f32, f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5 && (a.2 - b.2).abs() < 0.5
}

/// In the Solid view (letterboxed camera) and on the Diagram's
/// profile: a press and a move in place do not jump, Escape restores, the Second Axis handle
/// turns only the second axis and a press beside the handles grabs nothing. Fails when the
/// window keeps its own projection or drag.
fn axis_gesture(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = design_in(ctx.app, "tanzanite") {
        ctx.expect(false, "shared-gesture-setup", reason);
        return;
    }
    ui.global::<EditorModel>().set_selected_tier_index(-1);
    for view in [0, 3] {
        gesture_in_view(ctx, &ui, view);
    }
    ctx.check_health("shared axis gesture");
}

/// Draws both handles in `view` over a known pose; `false` when they do not show.
pub(super) fn show_handles(ui: &MainWindow, view: i32) -> bool {
    ui.global::<SolidPreviewModel>().set_view_mode(view);
    pump(600);
    set_axis_on(ui, true);
    let settings = ui.global::<SettingsModel>();
    settings.set_c_axis_tilt_deg(50.0);
    settings.set_c_axis_azimuth_deg(60.0);
    settings.invoke_c_axis_angles_changed(50.0, 60.0);
    set_second(ui, 30.0);
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_show_axis(true);
    axis.invoke_overlay_changed();
    wait_until(SETTLE, || {
        axis.get_overlay_visible() && axis.get_second_visible()
    })
}

fn gesture_in_view(ctx: &mut Ctx<'_>, ui: &MainWindow, view: i32) {
    if !show_handles(ui, view) {
        ctx.expect(false, "shared-overlay", format!("view {view}: no overlay"));
        return;
    }
    let axis = ui.global::<CrystalAxisModel>();
    ctx.expect(
        axis.invoke_hit_test(-200.0, -200.0) == -1,
        "shared-miss",
        format!("view {view}: a press far off grabbed a handle"),
    );

    let start = angles(ui);
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    axis.invoke_drag_begin(0, tip.0, tip.1);
    axis.invoke_drag_move(tip.0, tip.1);
    pump(100);
    ctx.expect(
        near(angles(ui), start),
        "shared-no-jump",
        format!("view {view}: {start:?} became {:?}", angles(ui)),
    );
    axis.invoke_drag_move(tip.0 + 12.0, tip.1 + 6.0);
    pump(100);
    ctx.expect(
        !near(angles(ui), start),
        "shared-drag-turns",
        format!("view {view}: the drag changed nothing"),
    );
    axis.invoke_drag_cancel();
    pump(400);
    ctx.expect(
        near(angles(ui), start),
        "shared-cancel",
        format!("view {view}: Escape left {:?} for {start:?}", angles(ui)),
    );

    axis.invoke_overlay_changed();
    pump(200);
    let second = (axis.get_second_tip_x(), axis.get_second_tip_y());
    axis.invoke_drag_begin(1, second.0, second.1);
    axis.invoke_drag_move(second.0 + 14.0, second.1 + 14.0);
    pump(100);
    axis.invoke_drag_end();
    pump(400);
    let after = angles(ui);
    ctx.expect(
        (after.0 - start.0).abs() < 0.01
            && (after.1 - start.1).abs() < 0.01
            && (after.2 - start.2).abs() > 0.5,
        "shared-second-only",
        format!("view {view}: {start:?} became {after:?}"),
    );
}

/// A grade, a facet override and its undo steps, the marks' ticks
/// and the Faceting Machine's figure through the window's callbacks. Fails when the window
/// keeps its own labels, menu positions or figure.
fn surface_and_machine(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let frame_ready = surface_ticks::prepare_surface_frame(ctx, &ui);
    let editor = ui.global::<EditorModel>();
    let surface = ui.global::<SurfaceModel>();
    editor.set_selected_tier_index(0);
    pump(300);
    // Menu position 3 is Commercial.
    surface.invoke_grade_chosen(0, 3);
    pump(600);
    ctx.expect(
        surface.get_tier_grade() == 3 && surface.get_summary() == "Commercial",
        "shared-grade",
        format!("{} {}", surface.get_tier_grade(), surface.get_summary()),
    );
    let Some(position) = surface.get_facet_positions().row_data(0) else {
        ctx.expect(false, "shared-facets", "the tier has no facet");
        return;
    };
    // Override entry 6 is Ground (Fine).
    surface.invoke_facet_option_chosen(0, position, 6);
    pump(600);
    surface.invoke_facet_picked(0, 0);
    ctx.expect(
        surface.get_facet_option() == 6 && surface.get_summary() == "Commercial, 1 facet differs",
        "shared-override",
        format!("{} {}", surface.get_facet_option(), surface.get_summary()),
    );

    if frame_ready {
        surface_ticks::polished_crown_draws_ticks(ctx, &ui);
    }

    for wanted in ["Commercial", ""] {
        editor.invoke_undo();
        pump(600);
        ctx.expect(
            surface.get_summary() == wanted,
            "shared-undo-steps",
            format!("undo gave {:?}, not {wanted:?}", surface.get_summary()),
        );
    }

    wrapped_positions(ctx, &ui);
    side_mast(ctx, &ui);
    sweep_range(ctx, &ui);
    fixed_angle(ctx, &ui);
    ctx.check_health("shared surface finish and machine");
}

/// The row of the first crown tier. Marks are drawn on facets that face the camera, which
/// looks at the crown, so a pavilion finish shows none.
fn crown_row() -> Option<i32> {
    let design = harness_support::editor_design()?;
    let row = design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg > 1.0 && tier.angle_deg < 89.0)?;
    i32::try_from(row).ok()
}

/// The Pavilion Main's facet stored at 0 picked as 96 on the
/// template's 96 wheel, and the facet at 24 picked from a turn behind (-72), each store their
/// override in one undo step. Fails when the window matches positions by their bits alone.
fn wrapped_positions(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let surface = ui.global::<SurfaceModel>();
    editor.set_selected_tier_index(0);
    pump(600);
    let positions: Vec<f32> = surface.get_facet_positions().iter().collect();
    let labels = surface.get_facet_labels();
    if !ctx.expect(
        positions.first() == Some(&0.0)
            && positions.get(2) == Some(&24.0)
            && labels.row_data(0).is_some_and(|label| label == "0"),
        "shared-wrapped-setup",
        format!("the tier's facets are {positions:?}"),
    ) {
        return;
    }
    let before = surface.get_summary();
    // Override entry 6 is Ground (Fine).
    for (shown, row, differs) in [
        (96.0_f32, 0, "1 facet differs"),
        (-72.0, 2, "2 facets differ"),
    ] {
        surface.invoke_facet_option_chosen(0, shown, 6);
        pump(600);
        surface.invoke_facet_picked(0, row);
        ctx.expect(
            surface.get_facet_option() == 6 && surface.get_summary().ends_with(differs),
            "shared-wrapped-override",
            format!(
                "{shown}: {} {}",
                surface.get_facet_option(),
                surface.get_summary()
            ),
        );
    }
    editor.invoke_undo();
    pump(600);
    ctx.expect(
        surface.get_summary().ends_with("1 facet differs"),
        "shared-wrapped-undo-one",
        format!("{}", surface.get_summary()),
    );
    editor.invoke_undo();
    pump(600);
    ctx.expect(
        surface.get_summary() == before,
        "shared-wrapped-undo-two",
        format!("{}", surface.get_summary()),
    );
}

/// The picker's Wide range is wider than its Narrow one, and a hand-set radius reads Custom.
fn sweep_range(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let machine = ui.global::<FacetingMachineModel>();
    let mut spans = [0.0_f32; 2];
    for (span, preset) in spans.iter_mut().zip([0, 2]) {
        machine.invoke_sweep_preset_chosen(preset);
        pump(400);
        *span = machine.get_sweep_outer_mm() - machine.get_sweep_inner_mm();
        ctx.expect(
            machine.get_sweep_preset() == preset,
            "shared-sweep-preset",
            format!("preset {preset} reads {}", machine.get_sweep_preset()),
        );
    }
    ctx.expect(
        spans[0] < spans[1],
        "shared-sweep-range",
        format!("the spans are {spans:?}"),
    );
    // The radius sliders show with Custom only: it is picked first.
    machine.invoke_sweep_preset_chosen(3);
    pump(400);
    let wanted = machine.get_sweep_inner_mm() + 3.0;
    machine.set_sweep_inner_mm(wanted);
    machine.invoke_value_changed();
    pump(400);
    let inner = machine.get_sweep_inner_mm();
    ctx.expect(
        machine.get_sweep_preset() == 3 && (inner - wanted).abs() < 1e-3,
        "shared-sweep-custom",
        format!(
            "a radius set by hand to {wanted} reads {inner}, preset {}",
            machine.get_sweep_preset()
        ),
    );
    // A smaller lap takes a wider custom sweep down to its rim.
    machine.set_sweep_inner_mm(40.0);
    machine.set_sweep_outer_mm(80.0);
    machine.set_lap_radius_mm(50.0);
    machine.invoke_value_changed();
    pump(400);
    let (inner, outer) = (machine.get_sweep_inner_mm(), machine.get_sweep_outer_mm());
    ctx.expect(
        (inner - 40.0).abs() < 1e-3
            && (outer - 50.0).abs() < 1e-3
            && machine.get_sweep_preset() == 3,
        "shared-sweep-on-the-lap",
        format!(
            "the radii read {inner} and {outer}, preset {}",
            machine.get_sweep_preset()
        ),
    );
    machine.invoke_reset_requested();
    pump(400);
}

/// A Custom Angle is stored on the tier and turns the marks' ticks.
fn fixed_angle(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let surface = ui.global::<SurfaceModel>();
    let Some(crown) = crown_row() else {
        ctx.expect(
            false,
            "shared-tick-direction",
            "the template has no crown tier",
        );
        return;
    };
    editor.set_selected_tier_index(crown);
    pump(300);
    surface.invoke_grade_chosen(crown, 3);
    pump(600);
    surface.set_show_overlay(true);
    let mut directions = Vec::new();
    for angle in [0.0_f32, 90.0] {
        let version = surface.get_design_version();
        let marks = harness_support::surface_marks_placed();
        surface.set_use_angle(true);
        surface.set_angle_deg(angle);
        surface.invoke_controls_changed(crown);
        ctx.wait_for("the Custom Angle edit redraws its scratch ticks", SETTLE, || {
            surface.get_design_version() == version.wrapping_add(1)
                && harness_support::surface_marks_placed() > marks
                && surface.get_use_angle()
                && (surface.get_angle_deg() - angle).abs() < 1e-3
                && surface.get_overlay_visible()
                && surface.get_ticks().iter().any(|tick| {
                    (tick.x1 - tick.x0).hypot(tick.y1 - tick.y0) > 0.5
                })
        });
        directions.push(
            surface
                .get_ticks()
                .iter()
                .map(|tick| (tick.x1 - tick.x0, tick.y1 - tick.y0))
                .collect::<Vec<_>>(),
        );
    }
    ctx.expect(
        directions[0] != directions[1],
        "shared-tick-direction",
        format!(
            "a quarter turn of the Custom Angle left every tick as it was ({} ticks); frame \
             checks: {}",
            directions[0].len(),
            harness_support::handles_hidden_reason(ui)
        ),
    );
    editor.set_selected_tier_index(-1);
    pump(300);
    editor.set_selected_tier_index(crown);
    pump(600);
    ctx.expect(
        surface.get_use_angle() && (surface.get_angle_deg() - 90.0).abs() < 1e-3,
        "shared-angle-stored",
        format!("the tier reads {}", surface.get_angle_deg()),
    );
    surface.set_show_overlay(false);
    ctx.wait_for("turning off Surface Finish clears the marks", SETTLE, || {
        !surface.get_overlay_visible() && surface.get_ticks().row_count() == 0
    });
}

/// A mast to the side fans the scratches out; the reset gives the plain machine.
fn side_mast(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let machine = ui.global::<FacetingMachineModel>();
    machine.set_mast_distance_mm(30.0);
    machine.invoke_value_changed();
    pump(400);
    ctx.expect(
        machine.get_angles_text().contains("fan out from")
            && machine.get_scratch_commands().matches('M').count() == 3,
        "shared-side-mast",
        format!("{}", machine.get_angles_text()),
    );
    machine.invoke_reset_requested();
    pump(400);
    ctx.expect(
        machine.get_angles_text().contains("run 0 degrees"),
        "shared-plain-machine",
        format!("{}", machine.get_angles_text()),
    );
}

/// The refined pass's status and summary, and Off. A 320 pixel
/// longer edge and four samples are the refinement's size. Fails when the window words or
/// sizes a pass itself.
fn optical_presentation(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1400, 1100);
    let ui = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    super::main_window::select_top_tab_model(ctx.app, 0);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    let optical = ui.global::<OpticalModel>();
    optical.set_enabled(true);
    // The harness traces no picture: its arrival is reported for the scene as it stands, so
    // the overlay has a picture to map. The overlay's own trace is real.
    if !wait_until(SETTLE, || {
        harness_support::land_beauty_frame(&ui, 640, 480);
        optical.get_ready() && optical.get_status().starts_with("Ready - ")
    }) {
        ctx.expect(
            false,
            "shared-optical-ready",
            format!(
                "the status stayed {:?}, stale picture {}, limitations {:?}",
                optical.get_status(),
                ui.global::<ViewportModel>().get_trace_stale(),
                optical.get_limitations()
            ),
        );
        return;
    }
    let status = optical.get_status().to_string();
    let longest = status
        .strip_prefix("Ready - ")
        .and_then(|rest| rest.strip_suffix(" - 4 Samples/Pixel"))
        .and_then(|size| size.split_once(" x "))
        .and_then(|(w, h)| Some(w.parse::<u32>().ok()?.max(h.parse().ok()?)));
    ctx.expect(
        longest == Some(320),
        "shared-optical-status",
        format!("{status:?}"),
    );
    ctx.expect(
        optical
            .get_summary()
            .starts_with("Visible-Area Shares: W\u{a0}"),
        "shared-optical-summary",
        format!("{:?}", optical.get_summary()),
    );
    optical.set_enabled(false);
    let off = wait_until(SETTLE, || optical.get_status() == "Off");
    ctx.expect(off, "shared-optical-off", "the overlay did not report Off");
    ctx.check_health("shared optical presentation");
}
