//! The Crystal Axis handle: whose axis it is on each view, what a drag counts for, and when a
//! queued move is dropped.

use glam::Vec3;
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_editor::{
    guide::viewing_events::{CRYSTAL_AXIS_DRAG_CANCELLED, CRYSTAL_AXIS_DRAGGED},
    manipulate::{
        ScreenPoint, ScreenSize, project,
        text::{DRAG_DESIGN_MOVED_TOAST, DRAG_OTHER_DESIGN_TOAST},
        unproject,
    },
};
use pleochroma_web::{
    AppModel, CrystalAxisModel, GuideModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::settings::material_options;
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, center_points_design, design_text, file_text, open};

/// A sapphire whose axis leans 60 degrees from the table normal, towards azimuth 30.
fn leaning_sapphire() -> String {
    let mut design = center_points_design(41.0);
    design.material.name = Some("Sapphire".to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 60.0,
        c_axis_azimuth_deg: 30.0,
        ..StoneRenderEffects::default()
    };
    file_text(&design)
}

/// Picks `name` in the header's render material list, which unlinks the render.
pub fn render_with(page: &Page, name: &str) {
    let index = material_options(&[])
        .iter()
        .position(|entry| entry == name)
        .expect("a built-in material");
    page.ui()
        .global::<AppModel>()
        .invoke_material_changed(i32::try_from(index).expect("a short list"), name.into());
    page.wait_ms(300);
    assert!(!page.app().settings.link_material, "the render is unlinked");
}

/// The line of the Crystal Axis as `(x0, y0, x1, y1)`; `None` when none is drawn.
fn axis_line(page: &Page) -> Option<(f32, f32, f32, f32)> {
    let model = page.ui().global::<CrystalAxisModel>();
    let line = model.get_axis_line();
    model
        .get_overlay_visible()
        .then_some((line.x0, line.y0, line.x1, line.y1))
}

/// The handle's place in the window, over the view with the id `view`.
pub fn handle(page: &Page, view: &str) -> (f32, f32) {
    let (x, y, _, _) = page.rect_of_id(view);
    let (_, _, hx, hy) = axis_line(page).expect("a handle");
    (x + hx, y + hy)
}

fn dragged(page: &Page) -> usize {
    page.lesson_events()
        .iter()
        .filter(|event| *event == CRYSTAL_AXIS_DRAGGED)
        .count()
}

fn show_tab(page: &Page, tab: &str) {
    page.click(tab);
    page.wait_ms(500);
}

/// Under an unlinked Diamond render the Solid and Diagram views
/// still show the sapphire design's axis, the drag turns it and Undo restores it; the Render
/// view shows none. Fails when a design view takes the render's material (no line appears).
#[test]
fn the_design_views_show_and_turn_the_designs_axis_under_an_unlinked_render() {
    Browser::new().page(|page| {
        open(page, &leaning_sapphire());
        page.click_control("Crystal Axis");
        show_tab(page, "Solid");
        let linked = axis_line(page).expect("the linked sapphire has a line");
        show_tab(page, "Render");

        render_with(page, "Diamond");
        assert_eq!(axis_line(page), None, "a diamond picture has no axis");
        assert!(!page.ui().global::<CrystalAxisModel>().get_render_linked());
        show_tab(page, "Diagram");
        assert!(axis_line(page).is_some(), "Diagram");
        show_tab(page, "Solid");
        assert_eq!(axis_line(page), Some(linked), "the design's own direction");

        let before = design_text(page);
        let tip = handle(page, "MainArea::solid-view");
        page.drag(tip, (tip.0 + 60.0, tip.1 + 40.0));
        page.wait_ms(100);
        assert_ne!(design_text(page), before, "the handle turns the design");
        page.press("Ctrl+Z");
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}

/// A diamond design under an unlinked Sapphire render has no
/// handle on Solid or Diagram. Fails when those views take the render's material.
#[test]
fn an_isotropic_design_gets_no_handle_from_an_unlinked_render() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        render_with(page, "Sapphire");
        for tab in ["Solid", "Diagram"] {
            show_tab(page, tab);
            assert!(
                !page.ui().global::<CrystalAxisModel>().get_available(),
                "{tab}"
            );
            assert_eq!(axis_line(page), None, "{tab}");
        }
    });
}

/// The sapphire design on the Solid view with its axis shown.
pub fn solid_axis(page: &Page) {
    open(page, &leaning_sapphire());
    page.click_control("Crystal Axis");
    show_tab(page, "Solid");
}

/// Presses the handle and moves it, letting the first move land; returns where it now is.
fn hold_a_turn(page: &Page) -> (f32, f32) {
    let tip = handle(page, "MainArea::solid-view");
    page.pointer_move(tip.0, tip.1);
    page.pointer_down(tip.0, tip.1);
    page.pointer_move(tip.0 + 40.0, tip.1 + 25.0);
    page.wait_ms(50);
    (tip.0 + 40.0, tip.1 + 25.0)
}

/// Locks the page as the lesson's "Drag the handle" step does, so its events are reported.
fn drag_step(page: &Page) {
    page.enter_lesson_step("materials-set-crystal-axis", "Drag the handle");
}

pub fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

/// A normal drag of several moves is one undo step. The passing
/// control of the queue tests below.
#[test]
fn a_drag_of_several_moves_is_one_undo_step() {
    Browser::new().page(|page| {
        solid_axis(page);
        drag_step(page);
        let before = design_text(page);
        let at = hold_a_turn(page);
        page.pointer_move(at.0 + 20.0, at.1 + 10.0);
        page.wait_ms(50);
        page.pointer_up(at.0 + 20.0, at.1 + 10.0);
        assert_ne!(design_text(page), before);
        assert_eq!(dragged(page), 1);
        assert_eq!(undo_steps(page), 1);
        page.press("Ctrl+Z");
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}

/// Undo while a move is queued drops that move. Fails when the
/// queued point is applied over the undone design, or the release counts for the lesson.
#[test]
fn a_queued_move_is_dropped_after_another_edit() {
    Browser::new().page(|page| {
        solid_axis(page);
        drag_step(page);
        let before = design_text(page);
        let at = hold_a_turn(page);
        assert_ne!(design_text(page), before);
        page.pointer_move(at.0 + 30.0, at.1);
        page.press("Ctrl+Z");
        page.wait_ms(100);
        page.pointer_up(at.0 + 30.0, at.1);
        page.wait_ms(100);
        assert_eq!(design_text(page), before);
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == DRAG_DESIGN_MOVED_TOAST)
        );
        assert_eq!(dragged(page), 0);
    });
}

/// Another effects edit (Frosted Girdle) while a move is queued
/// drops that move and keeps the edit and its undo step. Fails when the queued point, worked
/// out from the effects at the press, overwrites the edit.
#[test]
fn a_queued_move_is_dropped_after_an_unrelated_effects_edit() {
    Browser::new().page(|page| {
        solid_axis(page);
        drag_step(page);
        let at = hold_a_turn(page);
        let turned = design_text(page);
        page.pointer_move(at.0 + 30.0, at.1);
        page.ui()
            .global::<StoneModel>()
            .invoke_frosted_toggled(true);
        page.settle();
        let edited = design_text(page);
        assert_ne!(edited, turned, "the girdle is frosted");
        assert_eq!(undo_steps(page), 2);
        page.wait_ms(100);
        page.pointer_up(at.0 + 30.0, at.1);
        page.wait_ms(100);
        assert_eq!(design_text(page), edited);
        assert_eq!(undo_steps(page), 2);
        assert_eq!(dragged(page), 0);
    });
}

/// A design opened while a move is queued keeps
/// its own effects and history; the first design reopens as it was saved. Two designs never
/// share a generation: a replacement carries the counter on. Fails when the queued point of
/// the old design is written into the new one.
#[test]
fn a_queued_move_is_dropped_after_a_replacement() {
    Browser::new().page(|page| {
        solid_axis(page);
        let original = design_text(page);
        let generation = page.app().generation();
        let tip = handle(page, "MainArea::solid-view");
        page.pointer_move(tip.0, tip.1);
        page.pointer_down(tip.0, tip.1);
        page.pointer_move(tip.0 + 40.0, tip.1 + 25.0);
        let mut other = center_points_design(43.0);
        other.material.name = Some("Sapphire".to_owned());
        page.open_design(&file_text(&other));
        page.settle();
        assert!(page.app().generation() > generation, "the counter goes on");
        let replacement = design_text(page);
        assert_ne!(replacement, original, "the other design is open");
        drag_step(page);
        page.pointer_up(tip.0 + 40.0, tip.1 + 25.0);
        page.wait_ms(100);
        page.workers().finish_solves();
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == DRAG_OTHER_DESIGN_TOAST)
        );
        assert_eq!(design_text(page), replacement);
        assert_eq!(undo_steps(page), 0);
        assert_eq!(dragged(page), 0);
        page.ui().global::<GuideModel>().invoke_close();
        open(page, &leaning_sapphire());
        assert_eq!(design_text(page), original);
        assert_eq!(undo_steps(page), 0);
    });
}

/// A view tab changed during a drag (Alt+1) drops the queued
/// move. Fails when the Solid view's pointer point is mapped through the Render view and
/// written.
#[test]
fn a_queued_move_is_dropped_when_the_view_tab_changes() {
    Browser::new().page(|page| {
        solid_axis(page);
        drag_step(page);
        let at = hold_a_turn(page);
        let turned = design_text(page);
        page.pointer_move(at.0 + 30.0, at.1 + 20.0);
        page.press("Alt+1");
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), 0);
        page.wait_ms(100);
        assert_eq!(design_text(page), turned);
        assert!(!page.ui().global::<CrystalAxisModel>().get_dragging());
        page.pointer_up(at.0 + 30.0, at.1 + 20.0);
        page.wait_ms(100);
        assert_eq!(design_text(page), turned);
        assert_eq!(undo_steps(page), 1);
        assert_eq!(dragged(page), 0);
    });
}

/// The Render view's camera for the pose now asked for (no picture is traced in these tests).
fn render_camera(page: &Page) -> Camera {
    let app = page.app();
    Camera::new(
        app.view.yaw,
        app.view.pitch,
        app.view.distance,
        DEFAULT_FOV_DEG,
    )
    .expect("a camera")
}

/// The Render view's letterbox: the raster size, its scale and its offset in the view.
fn letterbox(page: &Page) -> (ScreenSize, f32, (f32, f32)) {
    let app = page.app();
    let (width, height) = (app.view.render_width as f32, app.view.render_height as f32);
    let (view_width, view_height) = app.render_view_size;
    let scale = (view_width / width).min(view_height / height);
    let offset = (
        width.mul_add(-scale, view_width) / 2.0,
        height.mul_add(-scale, view_height) / 2.0,
    );
    (ScreenSize::new(width, height), scale, offset)
}

/// Where the model point `p` shows in the Render view.
fn on_view(page: &Page, p: Vec3) -> (f32, f32) {
    let (size, scale, offset) = letterbox(page);
    let at = project(&render_camera(page), p, size).expect("in front of the camera");
    (at.x.mul_add(scale, offset.0), at.y.mul_add(scale, offset.1))
}

/// A place of the Render view as a window point.
fn in_window(page: &Page, (x, y): (f32, f32)) -> (f32, f32) {
    let (left, top, _, _) = page.rect_of_id("MainArea::render-view");
    (left + x, top + y)
}

/// The axis length in model units, from the drawn tip of an axis that stands on the table
/// normal (+Y): the length whose projected end is the tip.
fn drawn_length(page: &Page) -> f32 {
    let (_, _, x, y) = axis_line(page).expect("a line");
    let (mut low, mut high) = (0.01_f32, 1.5_f32);
    for _ in 0..40 {
        let middle = f32::midpoint(low, high);
        if on_view(page, Vec3::Y * middle).1 > y {
            low = middle;
        } else {
            high = middle;
        }
    }
    assert!(
        (on_view(page, Vec3::Y * low).0 - x).abs() < 0.5,
        "the axis stands on +Y"
    );
    low
}

/// The Render view with the axis of a `material` design that stands on +Y shown, at the
/// lesson's drag step.
fn render_axis(page: &Page, material: &str, second: Option<f64>) {
    let mut design = center_points_design(41.0);
    design.material.name = Some(material.to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 0.0,
        c_axis_azimuth_deg: 0.0,
        c_axis_second_azimuth_deg: second,
        ..StoneRenderEffects::default()
    };
    open(page, &file_text(&design));
    page.click_control("Crystal Axis");
    page.wait_ms(300);
    drag_step(page);
}

/// A drag to a chosen direction, 30 degrees from the table normal
/// towards the camera, writes that tilt and azimuth, draws the tip under the pointer, raises
/// the event once and is one undo step. Fails when the handle does not follow the pointer.
#[test]
fn a_drag_to_a_known_direction_writes_its_angles() {
    Browser::new().page(|page| {
        render_axis(page, "Sapphire", None);
        let before = design_text(page);
        let origin = render_camera(page).origin;
        let azimuth = f64::from(origin.z.atan2(origin.x).to_degrees()).rem_euclid(360.0);
        let (sin_tilt, cos_tilt) = 30.0_f32.to_radians().sin_cos();
        let (sin_az, cos_az) = pleochroma::cast::f64_to_f32(azimuth).to_radians().sin_cos();
        let wanted = Vec3::new(sin_tilt * cos_az, cos_tilt, sin_tilt * sin_az);

        let length = drawn_length(page);
        let from = in_window(page, on_view(page, Vec3::Y * length));
        let target = on_view(page, wanted * length);
        let to = in_window(page, target);
        page.pointer_move(from.0, from.1);
        page.pointer_down(from.0, from.1);
        page.pointer_move(to.0, to.1);
        page.wait_ms(50);
        page.pointer_up(to.0, to.1);

        let effects = page
            .app()
            .design
            .as_ref()
            .expect("a design is open")
            .session
            .design
            .render_effects;
        assert!(
            (effects.c_axis_tilt_deg - 30.0).abs() < 0.5,
            "tilt {}",
            effects.c_axis_tilt_deg
        );
        let off = (effects.c_axis_azimuth_deg - azimuth + 180.0).rem_euclid(360.0) - 180.0;
        assert!(
            off.abs() < 0.5,
            "azimuth {} for {azimuth}",
            effects.c_axis_azimuth_deg
        );
        let (_, _, x, y) = axis_line(page).expect("a line");
        assert!(
            (x - target.0).hypot(y - target.1) < 1.0,
            "the tip is under the pointer"
        );
        assert_eq!(dragged(page), 1);
        assert_eq!(undo_steps(page), 1);
        page.press("Ctrl+Z");
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}

/// The Second Axis tip in the Render view.
fn second_tip(page: &Page) -> (f32, f32) {
    let model = page.ui().global::<CrystalAxisModel>();
    assert!(model.get_second_visible());
    let line = model.get_second_line();
    (line.x1, line.y1)
}

/// Turns the camera half round when the Second Axis handle (in the plane y = 0) is on the far
/// side of the stone, so it is the near one.
fn face_the_second_handle(page: &Page) {
    let (size, scale, offset) = letterbox(page);
    let tip = second_tip(page);
    let pixel = ScreenPoint::new((tip.0 - offset.0) / scale, (tip.1 - offset.1) / scale);
    let camera = render_camera(page);
    let ray = unproject(&camera, pixel, size);
    let point = ray.origin + ray.dir * (-ray.origin.y / ray.dir.y);
    if point.dot(camera.origin) > 0.0 {
        return;
    }
    let (yaw, pitch, distance) = {
        let app = page.app();
        (
            app.view.yaw + std::f32::consts::PI,
            app.view.pitch,
            app.view.distance,
        )
    };
    let model = page.ui().global::<AppModel>();
    model.set_yaw(yaw);
    model.invoke_camera_changed(yaw, pitch, distance);
    page.wait_ms(300);
}

/// A Second Axis move onto the Crystal Axis names no direction in
/// the plane it turns in: nothing is written, no undo step appears and no event is raised. The
/// move elsewhere is the control. Fails when the release alone awards the event.
#[test]
fn a_move_that_names_no_direction_writes_and_awards_nothing() {
    Browser::new().page(|page| {
        render_axis(page, "Tanzanite", Some(30.0));
        face_the_second_handle(page);
        let before = design_text(page);
        let length = drawn_length(page);
        let from = in_window(page, second_tip(page));
        // The point of the Crystal Axis at the Second Axis handle's own radius.
        let along = in_window(page, on_view(page, Vec3::Y * (0.8 * length)));
        page.pointer_move(from.0, from.1);
        page.pointer_down(from.0, from.1);
        page.pointer_move(along.0, along.1);
        page.wait_ms(50);
        page.pointer_up(along.0, along.1);
        assert_eq!(design_text(page), before);
        assert_eq!(undo_steps(page), 0);
        assert_eq!(dragged(page), 0);

        let from = in_window(page, second_tip(page));
        page.drag(from, (from.0 + 30.0, from.1 + 20.0));
        page.wait_ms(100);
        assert_ne!(design_text(page), before);
        assert_eq!(dragged(page), 1);
    });
}

fn step(page: &Page) -> i32 {
    page.ui().global::<GuideModel>().get_step_index()
}

/// Starts the lesson and walks to its "Drag the handle" step on the Solid view.
fn reach_the_drag_step(page: &Page) {
    let guide = page.ui().global::<GuideModel>();
    guide.invoke_start_guide("materials-set-crystal-axis".into());
    page.settle();
    page.wait_ms(500);
    page.workers().finish_solves();
    assert!(guide.get_open());
    guide.invoke_next();
    page.wait_ms(300);
    assert_eq!(step(page), 1, "pick the Sapphire");

    let stone = page.ui().global::<StoneModel>();
    let index = stone
        .get_material_options()
        .iter()
        .position(|entry| entry == "Sapphire")
        .expect("Sapphire is offered");
    stone.invoke_material_picked(i32::try_from(index).expect("a short list"));
    page.wait_ms(2000);
    page.workers().finish_solves();
    assert_eq!(step(page), 2, "show the axis");

    show_tab(page, "Solid");
    page.click_control("Crystal Axis");
    page.wait_ms(2000);
    assert_eq!(step(page), 3, "drag the handle");
}

/// In the lesson a press without a
/// move awards nothing; a real turn raises the event once and is one undo step; Escape of a
/// second drag restores exactly and raises its event. Fails when the release alone raises the
/// event, or when either step locks the handle (no turn, or no cancel event).
#[test]
fn the_lessons_drag_and_cancel_steps_take_a_real_turn() {
    Browser::new().page(|page| {
        reach_the_drag_step(page);
        assert!(
            page.ui()
                .global::<GuideModel>()
                .invoke_allows_design_settings()
        );
        let before = design_text(page);

        let tip = handle(page, "MainArea::solid-view");
        page.click_at(tip);
        page.wait_ms(2000);
        assert_eq!(dragged(page), 0, "a press without a move");
        assert_eq!(design_text(page), before);
        assert_eq!(step(page), 3);

        page.drag(tip, (tip.0 + 60.0, tip.1 + 40.0));
        page.wait_ms(100);
        assert_eq!(dragged(page), 1);
        let turned = design_text(page);
        assert_ne!(turned, before);
        page.wait_ms(2000);
        assert_eq!(step(page), 4, "Escape puts it back");
        assert!(
            page.ui()
                .global::<GuideModel>()
                .invoke_allows_design_settings()
        );

        hold_a_turn(page);
        assert_ne!(design_text(page), turned);
        page.press("Escape");
        page.wait_ms(100);
        assert_eq!(design_text(page), turned, "exact restoration");
        assert!(
            page.lesson_events()
                .iter()
                .any(|event| event == CRYSTAL_AXIS_DRAG_CANCELLED)
        );
        let tip = handle(page, "MainArea::solid-view");
        page.pointer_up(tip.0, tip.1);
        page.wait_ms(2000);
        assert_eq!(dragged(page), 0, "a cancelled drag is no turn");

        page.press("Ctrl+Z");
        page.wait_ms(300);
        assert_eq!(design_text(page), before, "one drag, one undo step");
    });
}

/// A step that locks the design
/// refuses the press: no edit, no event. The locked neighbor of the two gesture steps.
#[test]
fn a_locked_lesson_step_refuses_the_handle() {
    Browser::new().page(|page| {
        reach_the_drag_step(page);
        let guide = page.ui().global::<GuideModel>();
        guide.invoke_next();
        guide.invoke_next();
        page.wait_ms(300);
        assert_eq!(step(page), 5, "Undo the turn");
        assert!(!guide.invoke_allows_design_settings());
        let before = design_text(page);
        let tip = handle(page, "MainArea::solid-view");
        page.drag(tip, (tip.0 + 60.0, tip.1 + 40.0));
        page.wait_ms(100);
        assert_eq!(design_text(page), before);
        assert_eq!(dragged(page), 0);
    });
}
