//! The Show Surface Finish marks lie over the picture on screen, not over the pose asked for.

use glam::Vec3;
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};
use pleochroma_cut_core::design::{SurfaceFinish, SurfaceGrade, TierSurface};
use pleochroma_editor::manipulate::{ScreenSize, project};
use pleochroma_web::{
    SolidModel, SurfaceModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points_design, file_text, open},
    pictures::{Tracer, flat_chunk, picture_size},
};

/// The center of the table: on the stone's axis (+Y) at the table's mast.
const TABLE_CENTER: Vec3 = Vec3::new(0.0, 0.3, 0.0);

/// The design with a commercial finish on the table alone, so it has exactly one mark.
fn finished_table() -> String {
    let mut design = center_points_design(41.0);
    let table = design.tier_ids[4];
    design.tier_surfaces.insert(
        table,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Commercial)),
    );
    file_text(&design)
}

/// The pose and size of one picture, read when it is on screen.
#[derive(Clone, Copy)]
struct Pose {
    yaw: f32,
    pitch: f32,
    distance: f32,
    size: (u32, u32),
}

fn pose(page: &Page) -> Pose {
    let app = page.app();
    Pose {
        yaw: app.view.yaw,
        pitch: app.view.pitch,
        distance: app.view.distance,
        size: picture_size(page),
    }
}

/// Where the table's center shows in the view for a picture traced at `pose`.
fn expected(page: &Page, pose: Pose) -> (f32, f32) {
    let camera =
        Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG).expect("a camera");
    let (width, height) = (pose.size.0 as f32, pose.size.1 as f32);
    let point = project(&camera, TABLE_CENTER, ScreenSize::new(width, height))
        .expect("in front of the camera");
    let (view_width, view_height) = page.app().render_view_size;
    let scale = (view_width / width).min(view_height / height);
    (
        point
            .x
            .mul_add(scale, width.mul_add(-scale, view_width) / 2.0),
        point
            .y
            .mul_add(scale, height.mul_add(-scale, view_height) / 2.0),
    )
}

fn ticks(page: &Page) -> Vec<(f32, f32)> {
    let model = page.ui().global::<SurfaceModel>();
    if !model.get_overlay_visible() {
        return Vec::new();
    }
    model
        .get_ticks()
        .iter()
        .map(|tick| (tick.cx, tick.cy))
        .collect()
}

fn assert_mark_over(page: &Page, pose: Pose, when: &str) {
    let found = ticks(page);
    let wanted = expected(page, pose);
    assert_eq!(found.len(), 1, "{when}: {found:?}");
    assert!(
        (found[0].0 - wanted.0).abs() < 1.5 && (found[0].1 - wanted.1).abs() < 1.5,
        "{when}: {found:?}, not {wanted:?}"
    );
}

/// Orbits the stone by a drag over the left part of the picture.
fn orbit(page: &Page) {
    let (x, y, width, height) = page.rect_of_id("MainArea::render-view");
    let from = (width.mul_add(0.3, x), height.mul_add(0.6, y));
    page.drag(from, (from.0 + 90.0, from.1 - 30.0));
}

/// While picture A is on screen, an orbit and a
/// resize leave the mark over A; B moves it; a late reply of A changes nothing. Fails when the
/// marks are projected with the requested camera or size before the picture of them lands (the
/// mark leaves A's table center right after the drag).
#[test]
fn surface_marks_follow_the_picture_that_is_on_screen() {
    Browser::new().page(|page| {
        open(page, &finished_table());
        page.click_control("Surface Finish");
        assert_eq!(ticks(page), [], "no picture yet, no marks");
        let mut tracer = Tracer::default();
        tracer.picture(page);
        let first = pose(page);
        assert_mark_over(page, first, "the first picture");

        let (id, chunk, pixels) = tracer.waiting_chunk(page).expect("A is still being traced");
        orbit(page);
        assert!(page.app().view.yaw != first.yaw, "the drag orbits");
        assert_mark_over(page, first, "orbited, B not traced");
        page.resize(1100, 800);
        page.wait_ms(100);
        assert_mark_over(page, first, "resized, B not traced");

        tracer.picture(page);
        let second = pose(page);
        assert_mark_over(page, second, "picture B");
        page.workers().answer(id, flat_chunk(&chunk, pixels));
        page.wait_ms(500);
        assert_mark_over(page, second, "a late reply of A");
    });
}

/// Control: a stable Render and Solid view show the mark; the Diagram tab and a
/// partly cut stone show none. Fails when the marks are gone from a picture that is current.
#[test]
fn surface_marks_show_on_stable_views_only() {
    Browser::new().page(|page| {
        open(page, &finished_table());
        page.click_control("Surface Finish");
        let mut tracer = Tracer::default();
        tracer.picture(page);
        assert_mark_over(page, pose(page), "a stable Render view");

        page.click("Solid");
        page.wait_ms(500);
        assert_eq!(ticks(page).len(), 1, "Solid");
        page.ui()
            .global::<SolidModel>()
            .invoke_cut_slider_moved(2.0);
        page.wait_ms(500);
        assert_eq!(ticks(page), [], "a partly cut stone");
        page.ui()
            .global::<SolidModel>()
            .invoke_cut_slider_moved(5.0);
        page.wait_ms(500);
        page.click("Diagram");
        page.wait_ms(500);
        assert_eq!(ticks(page), [], "Diagram");
    });
}
