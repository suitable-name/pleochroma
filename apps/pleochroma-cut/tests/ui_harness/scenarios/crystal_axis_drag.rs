//! Scenario: the Crystal Axis and Second Axis handles dragged with real pointer events in the
//! Diagram view.
//!
//! The profile panel is flat, so which side of the picture a handle points to (the sign of its
//! depth) is taken from the handle at the press. Each drag here is a small one, after which the
//! axis must still be next to where it was: with the sign taken wrong it jumps to the mirror
//! direction.
//!
//! A second check holds the handle while another design is opened.

use super::{
    Scenario,
    editor::{Card, replace_template},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    settle_solid_view,
};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, MainWindow, ManipulateModel, SettingsModel, SolidPreviewModel,
    TemplateGalleryModel, ViewportModel,
    harness_effects::judges::axis::{follow_problem, inward},
    harness_support,
};
use pleochroma_editor::manipulate::HANDLE_HIT_RADIUS_PX;
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// How long a material, a frame or the overlay may take.
const SETTLE: Duration = Duration::from_secs(30);
/// How far each drag moves the pointer on screen, logical pixels.
const PULL: f32 = 1.5;
/// The Diagram view's zooms the handles are dragged at.
const ZOOMS: [f32; 2] = [1.0, 1.5];
/// The Crystal Axis tilt of the handle checks, degrees from the table normal.
const TILT: f32 = 50.0;
/// Azimuths whose axes point to opposite sides of the profile picture (depth `z` is
/// `sin(tilt) * sin(azimuth)`, so `+0.66` and `-0.66`).
const AZIMUTHS: [f32; 2] = [60.0, 300.0];
/// Second Axis turns around a Crystal Axis along the table normal: the Second Axis sweeps half a
/// circle of the table plane, so its depth takes both signs.
const TURNS: [f32; 6] = [0.0, 30.0, 60.0, 90.0, 120.0, 150.0];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "crystal_axis_handles_dragged_by_pointer",
            seed: existing_install,
            run: dragged_by_pointer,
        },
        Scenario {
            name: "a_camera_frame_leaves_the_stone_tab_alone",
            seed: existing_install,
            run: camera_frames,
        },
        Scenario {
            name: "one_pointer_move_refreshes_the_axis_once",
            seed: existing_install,
            run: pointer_move,
        },
        Scenario {
            name: "crystal_axis_drag_stops_on_another_design",
            seed: existing_install,
            run: another_design,
        },
    ]
}

/// What the cutter reads when another design was opened under a held handle.
const OTHER_DESIGN: &str = "Another design was opened during the drag, so the drag stopped.";

/// Opens a tanzanite design of the last shape over the open one, without pumping.
fn create_over(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    let shapes = gallery.get_shapes();
    let template = shapes
        .row_count()
        .checked_sub(1)
        .and_then(|last| shapes.row_data(last))
        .map(|card| card.template_index);
    let material = gallery
        .get_material_options()
        .iter()
        .position(|name| name.to_lowercase().contains("tanzanite"))
        .and_then(|index| i32::try_from(index).ok());
    let (Some(template), Some(material)) = (template, material) else {
        return false;
    };
    // Create is invoked, not pressed: the design is replaced inside this one event-loop turn.
    gallery.invoke_create(
        template,
        gallery.get_gear_index(),
        material,
        gallery.get_width_text(),
    );
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    true
}

/// The design and the override, tilt and azimuth of the Stone tab.
fn design_and_axis(ui: &MainWindow) -> (Option<String>, bool, f32, f32) {
    let settings = ui.global::<SettingsModel>();
    (
        harness_support::editor_design_dump(),
        settings.get_c_axis_override_enabled(),
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
    )
}

/// The handle is held, another design lands, and then the pointer moves and lets go (`escape`
/// false) or Escape is pressed. Nothing of the new design may change.
fn hold_over_another_design(ctx: &mut Ctx<'_>, ui: &MainWindow, escape: bool) {
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "axis-setup", reason);
        return;
    }
    orient(ui, TILT, AZIMUTHS[0]);
    let axis = ui.global::<CrystalAxisModel>();
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    // No move: after one the app refuses to open another design.
    axis.invoke_drag_begin(0, tip.0, tip.1);
    let pressed = axis.get_dragging();
    if !ctx.expect(
        pressed && create_over(ui),
        "axis-held",
        "the handle was not held, or no design could be asked for",
    ) {
        return;
    }
    if !ctx.wait_for("axis-new-design", SETTLE, || {
        harness_support::solved_masts_match_design() && axis.get_overlay_visible()
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    let opened = design_and_axis(ui);
    if escape {
        axis.invoke_drag_cancel();
    } else {
        axis.invoke_drag_move(tip.0 + 40.0, tip.1);
        axis.invoke_drag_end();
    }
    pump(600);
    let now = design_and_axis(ui);
    ctx.expect(
        now == opened && !axis.get_dragging(),
        "axis-other-design",
        format!("escape {escape}: the drag went on or wrote into the new design"),
    );
    ctx.expect_message(mark, "info", OTHER_DESIGN);
}

/// A held axis handle writes nothing into a design opened meanwhile, on the wired window,
/// where the commit runs after the release. Fails if the move writes the axis under the
/// pointer, or Escape the axis of the old design, into the new one.
fn another_design(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    for escape in [false, true] {
        hold_over_another_design(ctx, &ui, escape);
    }
    ctx.check_health("an axis handle held over another design");
}

/// A landed frame and an orbit of the Solid view work out nothing about the Stone tab; an edit
/// of the material does.
fn camera_frames(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "axis-setup", reason);
        return;
    }
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    pump(600);
    if let Err(reason) = settle_solid_view(&ui) {
        ctx.expect(false, "axis-view", reason);
        return;
    }
    let Some(generation) = harness_support::editor_generation() else {
        ctx.expect(false, "axis-generation", "no live design");
        return;
    };
    let before = harness_support::axis_refreshes();
    for _ in 0..3 {
        harness_support::land_solid_frame(&ui, generation);
    }
    ctx.expect(
        harness_support::axis_refreshes() == before,
        "axis-frame",
        "a landed frame worked out the Stone tab again",
    );
    let Some(viewport) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
    else {
        ctx.expect(false, "axis-viewport", "no viewport on screen");
        return;
    };
    // A drag from a corner of the picture, clear of the handles, turns the camera.
    let origin = viewport.absolute_position();
    let from = LogicalPosition::new(origin.x + 30.0, origin.y + 30.0);
    let to = LogicalPosition::new(origin.x + 110.0, origin.y + 60.0);
    drag(&ui, from, to, PointerEventButton::Left);
    let settled = settle_solid_view(&ui);
    ctx.expect(
        settled.is_ok() && harness_support::axis_refreshes() == before,
        "axis-orbit",
        format!("an orbit worked out the Stone tab again ({settled:?})"),
    );
    let editor = ui.global::<EditorModel>();
    let other = ui
        .global::<ViewportModel>()
        .get_material_options()
        .iter()
        .find(|name| name.to_lowercase().contains("sapphire"));
    let Some(other) = other else {
        ctx.expect(false, "axis-material", "no sapphire in the material list");
        return;
    };
    editor.invoke_apply_named_material(other, 0.0);
    let refreshed = wait_until(SETTLE, || harness_support::axis_refreshes() > before);
    ctx.expect(
        refreshed,
        "axis-edit",
        "a new material left the Stone tab as it was",
    );
    ctx.check_health("camera frames and the stone tab");
}

/// One pointer move of the axis handle works the Stone tab out once.
fn pointer_move(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "axis-setup", reason);
        return;
    }
    orient(&ui, TILT, AZIMUTHS[0]);
    let Some(viewport) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
    else {
        ctx.expect(false, "axis-viewport", "no viewport on screen");
        return;
    };
    let axis = ui.global::<CrystalAxisModel>();
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    let origin = viewport.absolute_position();
    let at = LogicalPosition::new(origin.x + tip.0, origin.y + tip.1);
    press(&ui, at, PointerEventButton::Left);
    let grabbed = axis.get_dragging();
    pump(200);
    let before = harness_support::axis_refreshes();
    let to = LogicalPosition::new(at.x + 12.0, at.y + 6.0);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(16);
    let added = harness_support::axis_refreshes() - before;
    release(&ui, to);
    ctx.expect(
        grabbed && added == 1,
        "axis-once",
        format!("grabbed {grabbed}, one move worked out the Stone tab {added} times"),
    );
    ctx.check_health("one move of the axis handle");
}

/// The direction of the Crystal Axis for the controls' angles, as the Stone tab documents them:
/// `(sin t cos p, cos t, sin t sin p)`.
fn direction(tilt_deg: f32, azimuth_deg: f32) -> [f32; 3] {
    let (tilt, azimuth) = (tilt_deg.to_radians(), azimuth_deg.to_radians());
    [
        tilt.sin() * azimuth.cos(),
        tilt.cos(),
        tilt.sin() * azimuth.sin(),
    ]
}

/// The angle between two unit directions, degrees.
fn angle_between(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2]))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

/// Where the picture stands in the window.
struct Picture {
    origin: (f32, f32),
    size: (f32, f32),
    zoom: f32,
    pan: (f32, f32),
}

impl Picture {
    /// The window position of the unzoomed viewport point `at`.
    fn screen(&self, at: (f32, f32)) -> LogicalPosition {
        LogicalPosition::new(
            at.0.mul_add(self.zoom, self.origin.0 + self.pan.0),
            at.1.mul_add(self.zoom, self.origin.1 + self.pan.1),
        )
    }

    /// What a turn of the wheel over the middle of the view does: the point there stays, as far
    /// as the clamp of the pan allows.
    fn zoom_about_the_middle(&mut self, zoom: f32) {
        let ratio = zoom / self.zoom;
        let about = |size: f32, pan: f32| {
            (size / 2.0)
                .mul_add(1.0 - ratio, pan * ratio)
                .min(0.0)
                .max(size * (1.0 - zoom))
        };
        self.pan = (
            about(self.size.0, self.pan.0),
            about(self.size.1, self.pan.1),
        );
        self.zoom = zoom;
    }

    /// Pans with the middle button so that `at` is in the middle, as far as the zoom allows.
    fn pan_to(&mut self, ui: &MainWindow, at: (f32, f32)) {
        let clamp = |value: f32, extent: f32| value.min(0.0).max(extent * (1.0 - self.zoom));
        let wanted = (
            clamp(at.0.mul_add(-self.zoom, self.size.0 / 2.0), self.size.0),
            clamp(at.1.mul_add(-self.zoom, self.size.1 / 2.0), self.size.1),
        );
        let from = LogicalPosition::new(
            self.origin.0 + self.size.0 / 2.0,
            self.origin.1 + self.size.1 / 2.0,
        );
        let to = LogicalPosition::new(
            from.x + wanted.0 - self.pan.0,
            from.y + wanted.1 - self.pan.1,
        );
        drag(ui, from, to, PointerEventButton::Middle);
        self.pan = wanted;
    }
}

/// Press at `from`, move to `to`, release.
fn drag(ui: &MainWindow, from: LogicalPosition, to: LogicalPosition, button: PointerEventButton) {
    press(ui, from, button);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button,
    });
    pump(100);
}

fn press(ui: &MainWindow, at: LogicalPosition, button: PointerEventButton) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button,
    });
    pump(50);
}

/// Releases the left button and lets the double-click interval pass, so that the next press is a
/// single one: a double-click in the Diagram view enlarges the panel under it.
fn release(ui: &MainWindow, at: LogicalPosition) {
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(600);
}

/// A template design in a tanzanite, shown as the Diagram with the axis drawn. A design with
/// unsaved edits that is open already is discarded.
fn set_up(app: &HarnessApp) -> Result<(), String> {
    replace_template(app, Card::First)?;
    let ui = app.ui();
    let name = ui
        .global::<ViewportModel>()
        .get_material_options()
        .iter()
        .find(|name| name.to_lowercase().contains("tanzanite"))
        .ok_or_else(|| "no tanzanite in the material list".to_owned())?;
    let editor = ui.global::<EditorModel>();
    if editor.invoke_apply_named_material(name, 0.0) != 0 {
        return Err("the design did not take tanzanite".to_owned());
    }
    let settings = ui.global::<SettingsModel>();
    if !wait_until(SETTLE, || settings.get_c_axis_override_available()) {
        return Err("tanzanite offers no crystal axis".to_owned());
    }
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(3);
    if !wait_until(SETTLE, || solid.get_has_diagram()) {
        return Err("no diagram was drawn".to_owned());
    }
    editor.set_selected_tier_index(-1);
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_show_axis(true);
    axis.invoke_overlay_changed();
    if !wait_until(SETTLE, || axis.get_overlay_visible()) {
        return Err("the crystal axis was not drawn".to_owned());
    }
    Ok(())
}

/// Sets the Crystal Axis controls and draws the handles for them.
fn orient(ui: &MainWindow, tilt: f32, azimuth: f32) {
    let settings = ui.global::<SettingsModel>();
    settings.set_c_axis_override_enabled(true);
    settings.invoke_c_axis_override_changed(true);
    settings.set_c_axis_tilt_deg(tilt);
    settings.set_c_axis_azimuth_deg(azimuth);
    settings.invoke_c_axis_angles_changed(tilt, azimuth);
    pump(400);
    ui.global::<CrystalAxisModel>().invoke_overlay_changed();
    pump(100);
}

/// Drags the Crystal Axis handle a little to the right and checks the axis stayed next to where
/// it was, on the same side of the picture, and moved to the right.
fn drag_axis(ctx: &mut Ctx<'_>, ui: &MainWindow, picture: &mut Picture, azimuth: f32) {
    orient(ui, TILT, azimuth);
    let axis = ui.global::<CrystalAxisModel>();
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    picture.pan_to(ui, tip);
    let at = picture.screen(tip);
    press(ui, at, PointerEventButton::Left);
    let grabbed = axis.get_dragging();
    let to = LogicalPosition::new(at.x + PULL, at.y);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(100);
    release(ui, to);
    let settings = ui.global::<SettingsModel>();
    let after = direction(
        settings.get_c_axis_tilt_deg(),
        settings.get_c_axis_azimuth_deg(),
    );
    let before = direction(TILT, azimuth);
    let case = format!("azimuth {azimuth}, zoom {}", picture.zoom);
    ctx.expect(grabbed, "axis-grab", format!("{case}: not grabbed"));
    ctx.expect(
        angle_between(before, after) < 20.0 && before[2].signum() == after[2].signum(),
        "axis-continuity",
        format!("{case}: the axis jumped from {before:?} to {after:?}"),
    );
    ctx.expect(
        after[0] > before[0],
        "axis-direction",
        format!(
            "{case}: dragging right took x from {} to {}",
            before[0], after[0]
        ),
    );
}

/// Drags the Second Axis handle towards the middle of its line and checks that the handle
/// followed the pointer and that its turn stayed next to where it was (the axis is a line, so
/// turns are compared modulo 180 degrees).
fn drag_second(ctx: &mut Ctx<'_>, ui: &MainWindow, picture: &mut Picture, turn: f32) {
    let axis = ui.global::<CrystalAxisModel>();
    axis.set_second_set(true);
    axis.set_second_deg(turn);
    axis.invoke_second_axis_changed(true, turn);
    pump(400);
    axis.invoke_overlay_changed();
    pump(100);
    let tip = (axis.get_second_tip_x(), axis.get_second_tip_y());
    let middle = f32::midpoint(axis.get_second_x0(), axis.get_second_x1());
    let pull = inward(middle, tip.0, PULL);
    picture.pan_to(ui, tip);
    let at = picture.screen(tip);
    press(ui, at, PointerEventButton::Left);
    // A drag is granted to the handle it lights: 1 is the Second Axis.
    let grabbed = axis.get_dragging() && axis.get_hovered() == 1;
    let to = LogicalPosition::new(at.x + pull, at.y);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: to });
    pump(100);
    release(ui, to);
    let after = axis.get_second_deg();
    let apart = (after - turn).rem_euclid(180.0);
    let apart = apart.min(180.0 - apart);
    let case = format!("turn {turn}, zoom {}", picture.zoom);
    ctx.expect(grabbed, "second-grab", format!("{case}: not grabbed"));
    ctx.expect(
        apart < 25.0,
        "second-continuity",
        format!("{case}: the Second Axis jumped to {after}"),
    );
    // The tips are unzoomed logical pixels, the pull is on screen.
    let end = axis.get_second_tip_x();
    if let Some(why) = follow_problem(middle, tip.0, pull / picture.zoom, end) {
        ctx.expect(false, "second-direction", format!("{case}: {why}"));
    }
}

/// A press just inside the handle's radius on screen grabs it, one just outside does not,
/// whatever the zoom.
fn hit_tolerance(ctx: &mut Ctx<'_>, ui: &MainWindow, picture: &mut Picture) {
    orient(ui, TILT, AZIMUTHS[0]);
    let axis = ui.global::<CrystalAxisModel>();
    let radius = HANDLE_HIT_RADIUS_PX * ui.global::<ManipulateModel>().get_handle_scale();
    let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
    picture.pan_to(ui, tip);
    let centre = picture.screen(tip);
    for (offset, inside) in [(radius - 1.5, true), (radius + 1.5, false)] {
        ui.global::<EditorModel>().set_selected_tier_index(-1);
        let at = LogicalPosition::new(centre.x, centre.y - offset);
        press(ui, at, PointerEventButton::Left);
        // A drag is granted to the handle it lights: 0 is the Crystal Axis.
        let grabbed = axis.get_dragging() && axis.get_hovered() == 0;
        ctx.expect(
            grabbed == inside,
            "axis-hit-radius",
            format!(
                "zoom {}: a press {offset} px above the handle grabbed it: {grabbed}",
                picture.zoom
            ),
        );
        release(ui, at);
    }
}

/// At two zooms, both handles dragged by real pointer events keep their side of
/// the picture and follow the pointer, and the grab radius is the same number of screen pixels.
/// Fails if the depth sign taken at the press is inverted (the continuity checks) or the radius
/// is not divided by the zoom (the outside press grabs).
fn dragged_by_pointer(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(reason) = set_up(ctx.app) {
        ctx.expect(false, "axis-setup", reason);
        return;
    }
    let Some(viewport) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
    else {
        ctx.expect(false, "axis-viewport", "no viewport on screen");
        return;
    };
    let mut picture = Picture {
        origin: (
            viewport.absolute_position().x,
            viewport.absolute_position().y,
        ),
        size: (viewport.size().width, viewport.size().height),
        zoom: 1.0,
        pan: (0.0, 0.0),
    };
    for zoom in ZOOMS {
        if zoom > picture.zoom {
            // A positive delta enlarges the Diagram, by 0.003 per pixel, about the pointer.
            ui.window().dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(
                    picture.origin.0 + picture.size.0 / 2.0,
                    picture.origin.1 + picture.size.1 / 2.0,
                ),
                delta_x: 0.0,
                delta_y: (zoom - picture.zoom) / 0.003,
            });
            pump(200);
            picture.zoom_about_the_middle(zoom);
        }
        let shown = ui.global::<ManipulateModel>().get_view_zoom();
        ctx.expect(
            (shown - zoom).abs() < 1e-3,
            "axis-zoom",
            format!("the diagram is at zoom {shown}, not {zoom}"),
        );
        orient(&ui, TILT, AZIMUTHS[0]);
        for azimuth in AZIMUTHS {
            drag_axis(ctx, &ui, &mut picture, azimuth);
        }
        hit_tolerance(ctx, &ui, &mut picture);
        orient(&ui, 0.0, 0.0);
        for turn in TURNS {
            drag_second(ctx, &ui, &mut picture, turn);
        }
    }
    ctx.check_health("crystal axis handles dragged by pointer");
}
