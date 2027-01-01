//! The wheel and the zoom of the picture, and the arithmetic of the Diagram.

use crate::viewport::{Pointer, picture};
use pleochroma_cut_ui_units::{
    Calls, CrystalAxisModel, DiagramMath, ElementHandle, ManipulateModel, SolidPreviewModel,
    SolidViewportUnit, ViewportModel, find_id, on_ui_thread, pump,
};
use slint::{ComponentHandle as _, platform::PointerEventButton};

fn near(value: f32, wanted: f32, within: f32, what: &str) {
    assert!((value - wanted).abs() <= within, "{what}: {value}, not {wanted}");
}

/// The Diagram picture with a drawn diagram.
fn diagram() -> SolidViewportUnit {
    let ui = picture(3);
    ui.global::<SolidPreviewModel>().set_has_diagram(true);
    pump(0);
    ui
}

fn image(ui: &SolidViewportUnit) -> ElementHandle {
    find_id(ui, "SolidViewportLayers::diagram_picture")
}

/// The left, top, width and height of the diagram's image.
fn rect(ui: &SolidViewportUnit) -> (f32, f32, f32, f32) {
    let element = image(ui);
    let at = element.absolute_position();
    let size = element.size();
    (at.x, at.y, size.width, size.height)
}

/// Where in the image the window point `at` lies, as a fraction of each side.
fn fraction(ui: &SolidViewportUnit, at: (f32, f32)) -> (f32, f32) {
    let (x, y, width, height) = rect(ui);
    ((at.0 - x) / width, (at.1 - y) / height)
}

fn assert_rect(ui: &SolidViewportUnit, wanted: (f32, f32, f32, f32), what: &str) {
    let found = rect(ui);
    near(found.0, wanted.0, 0.01, what);
    near(found.1, wanted.1, 0.01, what);
    near(found.2, wanted.2, 0.01, what);
    near(found.3, wanted.3, 0.01, what);
}

#[test]
fn the_wheel_zooms_between_the_whole_diagram_and_six_times() {
    on_ui_thread(|| {
        let ui = picture(3);
        let math = ui.global::<DiagramMath>();
        for (zoom, turn, wanted) in [
            (1.0, 60.0, 1.18),
            (1.18, -60.0, 1.0),
            (1.0, -60.0, 1.0),
            (1.0, 0.0, 1.0),
            (5.9, 20.0, 5.96),
            (5.9, 100.0, 6.0),
            (6.0, 100.0, 6.0),
            (6.0, -100.0, 5.7),
        ] {
            let found = math.invoke_wheel_zoom(zoom, turn);
            near(found, wanted, 0.0001, &format!("{zoom} turned {turn}"));
        }
    });
}

#[test]
fn wheel_up_enlarges_the_diagram_as_it_does_the_stone() {
    on_ui_thread(|| {
        let ui = picture(0);
        let zoomed = Calls::<f32>::default();
        let sink = zoomed.sink();
        ui.global::<ViewportModel>().on_camera_zoom(sink);
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.turn(60.0);
        assert_eq!(zoomed.take(), [60.0]);
        near(
            ui.global::<ManipulateModel>().get_view_zoom(),
            1.0,
            0.001,
            "the 3D view",
        );

        let ui = picture(3);
        let zoomed = Calls::<f32>::default();
        let sink = zoomed.sink();
        ui.global::<ViewportModel>().on_camera_zoom(sink);
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        for (turn, wanted) in [(60.0, 1.18), (-60.0, 1.0), (-60.0, 1.0), (5000.0, 6.0)] {
            pointer.turn(turn);
            let shown = ui.global::<ManipulateModel>().get_view_zoom();
            near(shown, wanted, 0.001, &format!("turn {turn}"));
        }
        assert!(zoomed.take().is_empty(), "the camera stays");
    });
}

#[test]
fn the_wheel_is_dead_while_a_handle_is_dragged_in_the_diagram() {
    on_ui_thread(|| {
        for axis_case in [false, true] {
            let ui = picture(3);
            if axis_case {
                let axis = ui.global::<CrystalAxisModel>();
                axis.set_overlay_visible(true);
                axis.on_hit_test(|_, _| 0);
                let weak = ui.as_weak();
                axis.on_drag_begin(move |_, _, _| {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<CrystalAxisModel>().set_dragging(true);
                    }
                });
            } else {
                let manipulate = ui.global::<ManipulateModel>();
                manipulate.set_handles_visible(true);
                manipulate.on_handle_hit_test(|_, _| 0);
                let weak = ui.as_weak();
                manipulate.on_drag_begin(move |_, _, _| {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<ManipulateModel>().set_dragging(true);
                    }
                });
            }
            pump(0);
            let pointer = Pointer { ui: &ui };
            pointer.to(500.0, 350.0);
            pointer.down(PointerEventButton::Left);
            pointer.turn(60.0);
            let shown = || ui.global::<ManipulateModel>().get_view_zoom();
            near(shown(), 1.0, 0.001, &format!("held, axis {axis_case}"));
            pointer.up(PointerEventButton::Left);
            pointer.turn(60.0);
            near(shown(), 1.18, 0.001, &format!("released, axis {axis_case}"));
        }
    });
}

#[test]
fn the_pan_keeps_the_point_under_the_pointer_as_far_as_the_clamp_allows() {
    on_ui_thread(|| {
        let ui = picture(3);
        let math = ui.global::<DiagramMath>();
        for (mouse, pan, from, to, wanted) in [
            (800.0, 0.0, 1.0, 1.3, -240.0),
            (500.0, 0.0, 1.0, 1.3, -150.0),
            (0.0, 0.0, 1.0, 1.3, 0.0),
            (1000.0, 0.0, 1.0, 1.3, -300.0),
            (800.0, -240.0, 1.3, 1.3, -240.0),
            (800.0, -240.0, 1.3, 1.0, 0.0),
            (100.0, -100.0, 1.3, 2.0, -207.69),
            (100.0, -250.0, 1.3, 1.0, 0.0),
            (900.0, -300.0, 1.3, 1.1, -100.0),
        ] {
            let found = math.invoke_pan_about(mouse, pan, 1000.0, from, to);
            near(found, wanted, 0.01, &format!("{mouse}, {pan}, {from} to {to}"));
        }
    });
}

#[test]
fn the_diagram_keeps_the_point_under_the_pointer() {
    on_ui_thread(|| {
        let ui = diagram();
        let pointer = Pointer { ui: &ui };
        let first = (800.0, 350.0);
        pointer.to(first.0, first.1);
        assert_rect(&ui, (0.0, 0.0, 1000.0, 700.0), "fitted");
        let noted = fraction(&ui, first);
        near(noted.0, 0.8, 0.002, "across");
        near(noted.1, 0.5, 0.002, "down");

        pointer.turn(100.0);
        assert_rect(&ui, (-240.0, -105.0, 1300.0, 910.0), "first turn");
        let after = fraction(&ui, first);
        near(after.0, noted.0, 0.002, "first turn, across");
        near(after.1, noted.1, 0.002, "first turn, down");

        let second = (200.0, 600.0);
        pointer.to(second.0, second.1);
        let noted = fraction(&ui, second);
        pointer.turn(100.0);
        let (_, _, width, height) = rect(&ui);
        near(width, 1600.0, 0.01, "second turn, width");
        near(height, 1120.0, 0.01, "second turn, height");
        let after = fraction(&ui, second);
        near(after.0, noted.0, 0.002, "second turn, across");
        near(after.1, noted.1, 0.002, "second turn, down");

        pointer.turn(-600.0);
        assert_rect(&ui, (0.0, 0.0, 1000.0, 700.0), "back");
    });
}

#[test]
fn a_diagram_drag_stops_at_the_edge_of_the_picture() {
    on_ui_thread(|| {
        let ui = diagram();
        let pointer = Pointer { ui: &ui };
        pointer.to(500.0, 350.0);
        pointer.turn(100.0);
        pointer.down(PointerEventButton::Left);
        pointer.to(900.0, 350.0);
        near(rect(&ui).0, 0.0, 0.01, "dragged right");
        pointer.to(100.0, 350.0);
        near(rect(&ui).0, -300.0, 0.01, "dragged left");
        pointer.up(PointerEventButton::Left);

        ui.set_view_w(600.0);
        pump(0);
        pump(0);
        let (x, _, width, _) = rect(&ui);
        near(x, -180.0, 0.01, "resized, left");
        near(width, 780.0, 0.01, "resized, width");
    });
}

#[test]
fn a_zoomed_diagram_never_leaves_a_blank_strip() {
    on_ui_thread(|| {
        let ui = picture(3);
        let math = ui.global::<DiagramMath>();
        for (value, zoom, wanted) in [
            (400.0, 2.0, 0.0),
            (0.0, 2.0, 0.0),
            (-400.0, 2.0, -400.0),
            (-1000.0, 2.0, -1000.0),
            (-1400.0, 2.0, -1000.0),
            (-50.0, 1.0, 0.0),
        ] {
            let found = math.invoke_clamp_pan(value, 1000.0, zoom);
            near(found, wanted, 0.01, &format!("{value} at {zoom}"));
        }
        for (mouse, pan, wanted) in [(650.0, 0.0, 500.0), (110.0, -150.0, 200.0)] {
            let found = math.invoke_unzoomed(mouse, pan, 1.3);
            near(found, wanted, 0.01, &format!("{mouse} at pan {pan}"));
        }
    });
}
