//! The two Crystal Axis handles: where the marker lies, a press that does not jump on either
//! branch, the Second Axis handle, a press beside them and a zoomed and panned Diagram.

use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_web::{
    CrystalAxisModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::designs::{center_points_design, design_text, file_text, open};

const SOLID: (&str, &str) = ("Solid", "MainArea::solid-view");
const DIAGRAM: (&str, &str) = ("Diagram", "DiagramView::touch");
const RENDER: (&str, &str) = ("Render", "MainArea::render-view");

/// A Tanzanite with its axis set at `tilt` and `azimuth` and the second turn 40.
fn tanzanite(tilt: f64, azimuth: f64) -> Design {
    let mut design = center_points_design(41.0);
    design.material.name = Some("Tanzanite".to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        c_axis_second_azimuth_deg: Some(40.0),
        ..StoneRenderEffects::default()
    };
    design
}

/// Opens `design` with the axis shown on the tab of `view`.
fn show(page: &Page, design: &Design, view: (&str, &str)) {
    open(page, &file_text(design));
    page.click_control("Crystal Axis");
    page.click(view.0);
    page.wait_ms(500);
    let model = page.ui().global::<CrystalAxisModel>();
    assert!(model.get_overlay_visible(), "{}: no overlay", view.0);
    assert!(model.get_second_visible(), "{}: no second axis", view.0);
}

/// `(tilt, azimuth, second turn)` of the design.
fn angles(page: &Page) -> (f64, f64, f64) {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    let effects = state.session.design.render_effects;
    (
        effects.c_axis_tilt_deg,
        effects.c_axis_azimuth_deg,
        effects.c_axis_second_azimuth_deg.unwrap_or(f64::NAN),
    )
}

fn close(a: (f64, f64, f64), b: (f64, f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0 && (a.2 - b.2).abs() < 1.0
}

/// The upper end of the axis (`second`: of the Second Axis) in window coordinates.
fn tip(page: &Page, view: (&str, &str), second: bool) -> (f32, f32) {
    let model = page.ui().global::<CrystalAxisModel>();
    let line = if second {
        model.get_second_line()
    } else {
        model.get_axis_line()
    };
    let (x, y, _, _) = page.rect_of_id(view.1);
    (x + line.x1, y + line.y1)
}

/// Presses `at`, moves a third of a pixel and checks that the handle is held and nothing
/// jumped; then releases.
fn assert_grabbed_without_a_jump(page: &Page, at: (f32, f32), what: &str) {
    let start = angles(page);
    page.hold_at(at);
    page.drag_to((at.0 + 0.3, at.1));
    assert!(
        page.ui().global::<CrystalAxisModel>().get_dragging(),
        "{what}: nothing grabbed"
    );
    assert!(
        close(angles(page), start),
        "{what}: {start:?} became {:?}",
        angles(page)
    );
    page.release_at((at.0 + 0.3, at.1));
    page.wait_ms(100);
    assert!(close(angles(page), start), "{what}: after the release");
}

/// On the Diagram's profile the marker of an
/// axis at tilt 60, azimuth 0 lies along `(0.866, 0.5)` up from the center, and that of tilt 0
/// straight up. Fails when the browser mirrors, swaps or scales the two directions unevenly.
#[test]
fn the_profile_marker_lies_where_the_direction_says() {
    for (tilt, expected) in [(60.0, (0.866_f32, -0.5_f32)), (0.0, (0.0, -1.0))] {
        Browser::new().page(|page| {
            show(page, &tanzanite(tilt, 0.0), DIAGRAM);
            let line = page.ui().global::<CrystalAxisModel>().get_axis_line();
            let along = (line.x1 - line.x0, line.y1 - line.y0);
            let length = along.0.hypot(along.1);
            assert!(length > 20.0, "{length}");
            assert!(
                (along.0 / length - expected.0).abs() < 0.01
                    && (along.1 / length - expected.1).abs() < 0.01,
                "tilt {tilt}: {along:?}"
            );
        });
    }
}

/// A press on either handle holds it without a jump, with the
/// upper end leaning towards and away from the camera, in the Solid view, on the letterboxed
/// Render picture and on the Diagram. Fails when the browser's frame transform or depth sign
/// differs from the one the marker was drawn with.
#[test]
fn a_press_on_either_handle_and_branch_does_not_jump() {
    for view in [SOLID, DIAGRAM, RENDER] {
        for azimuth in [90.0, 270.0] {
            Browser::new().page(|page| {
                show(page, &tanzanite(50.0, azimuth), view);
                let what = format!("{} at {azimuth}", view.0);
                assert_grabbed_without_a_jump(page, tip(page, view, false), &what);
                let second = tip(page, view, true);
                assert_grabbed_without_a_jump(page, second, &format!("{what}, second"));
            });
        }
    }
}

/// The Second Axis handle turns only the second axis, Escape puts
/// it back, and a press beside both handles grabs nothing. Fails when the second handle moves
/// the Crystal Axis, or a miss edits the design.
#[test]
fn the_second_handle_turns_alone_cancels_and_a_miss_grabs_nothing() {
    Browser::new().page(|page| {
        show(page, &tanzanite(50.0, 60.0), SOLID);
        let model = page.ui().global::<CrystalAxisModel>();
        let before = design_text(page);
        let start = angles(page);

        let (x, y, width, height) = page.rect_of_id(SOLID.1);
        let beside = (width.mul_add(0.08, x), height.mul_add(0.5, y));
        for handle in [tip(page, SOLID, false), tip(page, SOLID, true)] {
            assert!((handle.0 - beside.0).hypot(handle.1 - beside.1) > 40.0);
        }
        page.hold_at(beside);
        assert!(!model.get_dragging(), "a press beside the handles");
        page.drag_to((beside.0 + 30.0, beside.1 + 20.0));
        page.release_at((beside.0 + 30.0, beside.1 + 20.0));
        assert_eq!(design_text(page), before);

        page.wait_ms(500);
        let second = tip(page, SOLID, true);
        page.hold_at(second);
        page.drag_to((second.0 + 25.0, second.1 + 15.0));
        let turned = angles(page);
        assert_eq!((turned.0, turned.1), (start.0, start.1));
        assert!((turned.2 - start.2).abs() > 0.5, "{turned:?}");
        page.press("Escape");
        page.wait_ms(100);
        assert_eq!(design_text(page), before, "cancelled");
        page.release_at((second.0 + 25.0, second.1 + 15.0));
        assert_eq!(design_text(page), before);
    });
}

/// The wheel turned up over the tip of the axis enlarges the Diagram about the pointer, so the
/// handle is held at the same point of the screen.
#[test]
fn the_wheel_enlarges_the_diagram_about_the_pointer() {
    Browser::new().page(|page| {
        show(page, &tanzanite(50.0, 60.0), DIAGRAM);
        let at = tip(page, DIAGRAM, false);
        page.scroll(at.0, at.1, 0.0, 100.0);
        page.wait_ms(100);
        let model = page.ui().global::<CrystalAxisModel>();
        assert!((model.get_view_zoom() - 1.3).abs() < 1e-3);
        assert_grabbed_without_a_jump(page, at, "zoomed about the tip");
    });
}

/// On a Diagram zoomed to 1.3 and panned by a quarter of the view
/// up and left the handle
/// is drawn at `position * 1.3 + pan` and a press there holds it without a jump. Fails when
/// the zoom or the pan is left out of the pointer's way back.
#[test]
fn a_zoomed_and_panned_diagram_keeps_the_handle_under_the_pointer() {
    Browser::new().page(|page| {
        show(page, &tanzanite(50.0, 60.0), DIAGRAM);
        let (x, y, width, height) = page.rect_of_id(DIAGRAM.1);
        page.scroll(width.mul_add(0.5, x), height.mul_add(0.5, y), 0.0, 100.0);
        let model = page.ui().global::<CrystalAxisModel>();
        assert!((model.get_view_zoom() - 1.3).abs() < 1e-3);
        // The zoom about the middle already pans by -0.15 of the view on both axes.
        let empty = (width.mul_add(0.9, x), height.mul_add(0.9, y));
        let pan = (-0.25 * width, -0.25 * height);
        page.drag(empty, (width.mul_add(-0.1, empty.0), height.mul_add(-0.1, empty.1)));
        page.wait_ms(100);

        let line = model.get_axis_line();
        let shown = (
            x + line.x1.mul_add(1.3, pan.0),
            y + line.y1.mul_add(1.3, pan.1),
        );
        assert_grabbed_without_a_jump(page, shown, "zoomed and panned");

        let start = angles(page);
        page.hold_at(shown);
        page.drag_to((shown.0 + 30.0, shown.1 + 20.0));
        page.release_at((shown.0 + 30.0, shown.1 + 20.0));
        assert!(!close(angles(page), start), "the drag turns");
    });
}
