//! The Diagram view's frames: the wheel a new stone brings and the work a frame does
//! not repeat: no solid pass, no copy of an unchanged style, one shared layout.

use super::*;
use crate::preview::GearWheel;
use std::borrow::Cow;

/// A `Reproject` of `stone` into the Diagram view with `gear`.
fn diagram_reproject(stone: &StoneGeometryBuf, gear: Option<GearWheel>) -> RedrawRequest {
    RedrawRequest::Reproject {
        geometry: Arc::new(stone.clone()),
        stone_generation: 0,
        camera: PIN_CAMERA,
        size: SMALL,
        view_mode: ViewMode::Diagram,
        gear,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    }
}

/// A stone that is not the one the pipeline drew: its first plane moved.
fn another_stone(pipeline: &PreviewPipeline) -> StoneGeometryBuf {
    let mut planes = remembered_planes(pipeline);
    planes[0].1 += 0.05;
    StoneGeometryBuf::from_halfspaces(&planes)
}

/// The Diagram frame of a stone that replaced another (New, Load, Solve) draws the
/// WHOLE wheel of that stone: the symmetry order and the mirror flag come with the teeth, and
/// a later camera frame of the same stone, which carries the teeth only, keeps them.
///
/// Fails when a `Reproject` carries the teeth and the offset only: the memory then holds the
/// default symmetry 8 and mirror, whatever the design has.
#[test]
fn a_new_stone_in_the_diagram_view_brings_its_whole_wheel() {
    let mut pipeline = PreviewPipeline::new();
    pipeline
        .render_planned(build_planned_frame(web_job(0, SMALL, -1)))
        .expect("rendered");
    assert_eq!(pipeline.memory().diagram.symmetry_order, 8, "the premise");
    let stone = another_stone(&pipeline);
    pipeline
        .render(diagram_reproject(
            &stone,
            Some(GearWheel::whole(64, 0.0, 6, false)),
        ))
        .expect("reprojected");
    let wheel = &pipeline.memory().diagram;
    assert_eq!(
        (wheel.gear_teeth, wheel.symmetry_order, wheel.mirror),
        (64, 6, false)
    );
    pipeline
        .render(diagram_reproject(
            &stone,
            Some(GearWheel::teeth_only(64, 0.0)),
        ))
        .expect("reprojected");
    let wheel = &pipeline.memory().diagram;
    assert_eq!(
        (wheel.symmetry_order, wheel.mirror),
        (6, false),
        "a teeth-only camera frame keeps the symmetry"
    );
}

/// The style of a frame is borrowed from the memory while nothing in it changes, and
/// copied only for a held-over (dimmed) frame.
///
/// Fails when `display_style` clones the style for every frame.
#[test]
fn the_display_style_is_borrowed_until_something_changes() {
    let memory = WorkerMemory::default();
    assert!(matches!(memory.display_style(false), Cow::Borrowed(_)));
    assert!(matches!(memory.display_style(true), Cow::Owned(_)));
}

/// The per-frame work of the Diagram view that is kept between frames. A frame
/// handed back stays the spare through a Solid frame (the Solid view does not take it), and the
/// next Diagram frame is drawn into its buffers; the style the diagram is drawn with is refilled
/// in place (the same label and flag buffers), and a Diagram frame takes no solid pick buffer.
///
/// Fails when a non-Diagram frame drops the spare, when the frame after is a fresh allocation,
/// or when the diagram style is rebuilt every frame.
#[test]
fn a_recycled_diagram_survives_a_solid_frame_and_the_style_is_refilled_in_place() {
    let mut pipeline = PreviewPipeline::new();
    let mut first = pipeline
        .replan(web_job(3, (160, 120), -1))
        .expect("planned");
    let spent = first.diagram.take().expect("a Diagram frame");
    let color = spent.color().as_ptr();
    let labels = pipeline.memory().diagram_style.facet_labels.as_ptr();
    assert!(
        first.pick.pick().is_empty(),
        "a Diagram frame has no solid pick buffer"
    );
    pipeline.recycle_diagram(spent);

    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    pipeline
        .reproject(turned, (160, 120), ViewMode::Solid, None)
        .expect("reprojected");
    let again = pipeline
        .reproject(turned, (160, 120), ViewMode::Diagram, None)
        .expect("reprojected");
    let drawn = again.diagram.expect("a Diagram frame");
    assert_eq!(
        drawn.color().as_ptr(),
        color,
        "the frame handed back survived the Solid frame and was drawn into"
    );
    assert_eq!(
        pipeline.memory().diagram_style.facet_labels.as_ptr(),
        labels,
        "the style buffers are refilled, not rebuilt"
    );
}

/// Diagram frames of the same facet tables copy the tables into the diagram style
/// once, not once per frame; a stone with other tables copies them again.
///
/// Fails when every Diagram frame clones the labels, index positions, meet pairs and tool
/// blocks (the counter then equals the number of frames).
#[test]
fn diagram_frames_of_the_same_tables_copy_them_once() {
    let mut pipeline = PreviewPipeline::new();
    pipeline
        .replan(web_job(3, (160, 120), -1))
        .expect("planned");
    assert_eq!(pipeline.memory().diagram_table_copies(), 1);
    let labels = pipeline.memory().diagram_style.facet_labels.clone();
    assert!(!labels.is_empty(), "the premise: the stone has labels");
    let mut turned = PIN_CAMERA;
    for step in 1_i16..4 {
        turned = camera::orbit_step(turned, 10.0 * f32::from(step), 0.0);
        pipeline
            .reproject(turned, (160, 120), ViewMode::Diagram, None)
            .expect("reprojected");
    }
    assert_eq!(
        pipeline.memory().diagram_table_copies(),
        1,
        "four frames of the same tables copied them once"
    );
    assert_eq!(pipeline.memory().diagram_style.facet_labels, labels);
    pipeline
        .replan(web_job(3, (160, 120), -1))
        .expect("planned");
    assert_eq!(
        pipeline.memory().diagram_table_copies(),
        2,
        "a replan brings new tables, which are copied"
    );
}

/// Two Diagram frames of the same stone share the layout `Arc`, and neither makes a
/// solid pass; a Solid frame makes one.
///
/// Fails when a Diagram frame also rasterizes the solid (the probe rises), or when every
/// frame builds a layout of its own.
#[test]
fn diagram_frames_share_the_layout_and_make_no_solid_pass() {
    let mut pipeline = PreviewPipeline::new();
    let first = pipeline
        .replan(web_job(3, (160, 120), -1))
        .expect("planned");
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let second = pipeline
        .reproject(turned, (160, 120), ViewMode::Diagram, None)
        .expect("reprojected");
    let layout = |frame: &crate::preview::RenderedFrame| {
        frame
            .geometry
            .as_ref()
            .and_then(|geometry| geometry.diagram.clone())
            .expect("a Diagram frame carries its layout")
    };
    assert!(
        Arc::ptr_eq(&layout(&first), &layout(&second)),
        "the layout of the same stone is shared, not rebuilt"
    );
    assert_eq!(pipeline.memory().solid_passes(), 0);
    pipeline
        .reproject(turned, (160, 120), ViewMode::Solid, None)
        .expect("reprojected");
    assert_eq!(pipeline.memory().solid_passes(), 1);
}
