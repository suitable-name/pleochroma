//! Scenarios: Cutting Mode draws a picture of its own, so the editor keeps its picture size, its
//! camera and the framing of the stone.

use super::{Scenario, editor::solved_template, existing_install};
use crate::support::{Ctx, app::pump, driving, settle_solid_view, stays};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, MainWindow, SolidPreviewModel, ViewportModel, harness_support,
};
use slint::{ComponentHandle, platform::Key};
use std::time::{Duration, Instant};

/// How long the steps or a picture may take.
const BOUND: Duration = Duration::from_secs(30);
/// How long the settings file must not change before it counts as written.
const REST: Duration = Duration::from_secs(1);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_editor_keeps_its_own_size_when_the_window_grows_under_cutting_mode",
            seed: existing_install,
            run: the_editor_keeps_its_own_size_when_the_window_grows_under_cutting_mode,
        },
        Scenario {
            name: "cutting_mode_leaves_the_editors_camera_alone",
            seed: existing_install,
            run: cutting_mode_leaves_the_editors_camera_alone,
        },
        Scenario {
            name: "cutting_mode_changes_nothing_the_program_remembers",
            seed: existing_install,
            run: cutting_mode_changes_nothing_the_program_remembers,
        },
        Scenario {
            name: "the_stone_stays_centred_between_the_overlays_after_cutting_mode",
            seed: existing_install,
            run: the_stone_stays_centred_between_the_overlays_after_cutting_mode,
        },
        Scenario {
            name: "a_resize_asks_for_one_picture",
            seed: existing_install,
            run: a_resize_asks_for_one_picture,
        },
    ]
}

/// Three sizes in quick succession are one request; a screen at rest asks for nothing.
fn a_resize_asks_for_one_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !settle(ctx, &ui) || !open(ctx, &ui) {
        return;
    }
    let size = ui
        .window()
        .size()
        .to_logical(ui.window().scale_factor());
    pump(300);
    let before = harness_support::cutting_pictures();
    for step in [60.0, 120.0, 180.0] {
        ui.window().set_size(slint::LogicalSize::new(
            size.width + step,
            size.height + step,
        ));
        pump(20);
    }
    pump(300);
    let after = harness_support::cutting_pictures();
    ctx.expect(
        after == before + 1,
        "one-picture-per-resize",
        format!("{} pictures were asked for", after - before),
    );
    pump(3000);
    let rested = harness_support::cutting_pictures();
    ctx.expect(
        rested == after,
        "no-picture-at-rest",
        format!("{} more pictures were asked for", rested - after),
    );
    ctx.check_health("a resize under cutting mode");
}

/// Waits for the Solid view and the pictures, with a finding when they do not settle.
fn settle(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let settled = settle_solid_view(ui);
    ctx.expect(
        settled.is_ok(),
        "picture-settles",
        settled.err().unwrap_or_default(),
    )
}

/// Opens Cutting Mode and waits until its first picture stands.
fn open(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    ctx.wait_for("the picture of the step is drawn", BOUND, || {
        !model.get_busy() && model.get_step_count() > 0 && model.get_stone_drawn()
    }) && settle(ctx, ui)
}

/// Leaves Cutting Mode with Escape.
fn close(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    driving::stroke(ui.window(), Key::Escape);
    pump(200);
    settle(ctx, ui)
}

fn the_editor_keeps_its_own_size_when_the_window_grows_under_cutting_mode(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !settle(ctx, &ui) || !open(ctx, &ui) {
        return;
    }
    let size = ui
        .window()
        .size()
        .to_logical(ui.window().scale_factor());
    ui.window().set_size(slint::LogicalSize::new(
        size.width + 300.0,
        size.height + 300.0,
    ));
    pump(30);
    if !settle(ctx, &ui) || !close(ctx, &ui) {
        return;
    }
    let picture = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(picture) = picture else {
        ctx.expect(false, "viewport", "no viewport on screen");
        return;
    };
    let shown = picture.size();
    let solid = ui.global::<SolidPreviewModel>();
    let (width, height) = (solid.get_viewport_width(), solid.get_viewport_height());
    ctx.expect(
        (width - shown.width).abs() <= 1.0 && (height - shown.height).abs() <= 1.0,
        "editor-size",
        format!(
            "the picture is {} x {}, the model says {width} x {height}",
            shown.width, shown.height
        ),
    );
    ctx.check_health("cutting mode and the editor's size");
}

/// Pose, pan and framing shift of the editor's camera, bit for bit.
fn camera() -> [u32; 6] {
    let (yaw, pitch, distance) = harness_support::camera_pose();
    let [x, y] = harness_support::camera_pan();
    let shift = harness_support::camera_frame_shift();
    [yaw, pitch, distance, x, y, shift].map(f32::to_bits)
}

/// Says when the camera is not the one noted in `before`.
fn expect_camera(ctx: &mut Ctx<'_>, before: [u32; 6], after: &str) {
    let now = camera();
    ctx.expect(
        now == before,
        "camera-kept",
        format!(
            "{after}: {:?}, was {:?}",
            now.map(f32::from_bits),
            before.map(f32::from_bits)
        ),
    );
}

fn cutting_mode_leaves_the_editors_camera_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_camera_pan(40.0, 25.0);
    viewport.invoke_camera_zoom(120.0);
    if !settle(ctx, &ui) {
        return;
    }
    let before = camera();
    if !open(ctx, &ui) {
        return;
    }
    let model = ui.global::<CuttingModeModel>();
    model.invoke_next();
    model.invoke_next();
    if !settle(ctx, &ui) {
        return;
    }
    expect_camera(ctx, before, "while cutting mode is open");
    if !close(ctx, &ui) {
        return;
    }
    expect_camera(ctx, before, "after cutting mode");
    ctx.check_health("cutting mode and the camera");
}

/// The settings file and the editor's view mode, Cut slider and selection stay as they were
/// while Cutting Mode is open: once in the Diagram view, once with the slider on a step.
fn cutting_mode_changes_nothing_the_program_remembers(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    if !settle(ctx, &ui) || !remembers(ctx, &ui, 3, None) || !remembers(ctx, &ui, 0, Some(2)) {
        return;
    }
    ctx.check_health("cutting mode and the settings");
}

/// The view mode, the Cut slider and the selection of the editor.
fn view_state(ui: &MainWindow) -> (i32, i32, i32) {
    let solid = ui.global::<SolidPreviewModel>();
    (
        solid.get_view_mode(),
        solid.get_tier_cutoff(),
        ui.global::<EditorModel>().get_selected_tier_index(),
    )
}

/// One case: sets the editor up in view `mode`, steps through Cutting Mode and compares.
fn remembers(ctx: &mut Ctx<'_>, ui: &MainWindow, mode: i32, cutoff: Option<i32>) -> bool {
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(mode);
    pump(100);
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_camera_pan(40.0, 25.0);
    viewport.invoke_camera_zoom(120.0);
    ui.global::<EditorModel>().set_selected_tier_index(1);
    if let Some(cutoff) = cutoff {
        solid.set_tier_cutoff(cutoff);
        solid.invoke_tier_cutoff_changed();
    }
    let line = format!("solid_view_mode = {mode}");
    let path = harness_support::settings_path();
    let read = || std::fs::read(&path).unwrap_or_default();
    if !settle(ctx, ui)
        || !ctx.wait_for("the view mode is stored", BOUND, || {
            String::from_utf8_lossy(&read()).contains(&line)
        })
    {
        return false;
    }
    // The writer may still hold the camera: wait until the file rests.
    let mut last = read();
    let mut since = Instant::now();
    if !ctx.wait_for("the settings file rests", BOUND, || {
        let now = read();
        if now != last {
            last = now;
            since = Instant::now();
        }
        since.elapsed() >= REST
    }) {
        return false;
    }
    let before = read();
    let kept = view_state(ui);
    if !open(ctx, ui) {
        return false;
    }
    let model = ui.global::<CuttingModeModel>();
    for _ in 0..3 {
        model.invoke_next();
    }
    if !settle(ctx, ui) {
        return false;
    }
    let shown = view_state(ui);
    ctx.expect(
        shown == kept,
        "view-state-kept",
        format!("mode, slider and selection were {kept:?} and are {shown:?}"),
    );
    let stayed = stays("the settings stay", Duration::from_secs(2), || read() == before);
    ctx.expect(
        stayed.is_ok(),
        "settings-kept",
        stayed.err().unwrap_or_default(),
    );
    close(ctx, ui)
}

fn the_stone_stays_centred_between_the_overlays_after_cutting_mode(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_set_view(5);
    viewport.invoke_camera_zoom(120.0);
    if !settle(ctx, &ui) {
        return;
    }
    let shift = harness_support::camera_frame_shift();
    if !ctx.expect(
        shift.to_bits() != 0.0_f32.to_bits(),
        "framing-shift",
        "Fit left the stone without a framing shift",
    ) {
        return;
    }
    if !open(ctx, &ui) || !close(ctx, &ui) {
        return;
    }
    let after = harness_support::camera_frame_shift();
    ctx.expect(
        after.to_bits() == shift.to_bits(),
        "framing-shift-kept",
        format!("the shift was {shift} and is {after}"),
    );
    ctx.check_health("cutting mode and the framing shift");
}
