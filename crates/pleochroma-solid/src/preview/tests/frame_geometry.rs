//! What a frame carries besides its pixels: the geometry the handles are placed with, the
//! diagram layout, the visible tiers, the recycled buffers and the outlines drawn at the
//! pixels.

use super::*;
use crate::{
    preview::{Outlines, PickBuffer, SharedOutlines},
    stroke::round_to_i32,
};
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG};
use std::sync::Mutex;

#[test]
fn a_pipeline_that_never_closed_a_solid_has_no_geometry() {
    let mut pipeline = PreviewPipeline::new();
    let frame = pipeline
        .render(reproject_request(
            &[(glam::Vec3::X, 1.0), (glam::Vec3::NEG_X, 1.0)],
            PIN_CAMERA,
            (32, 32),
            ViewMode::Solid,
        ))
        .expect("a reproject always resolves");
    assert!(!frame.has_solid);
    assert!(frame.geometry.is_none());
}

#[test]
fn both_tracers_get_the_same_rolled_solid_edges_and_pick_geometry() {
    let snapshot = |mode| {
        let mut pipeline = PreviewPipeline::new();
        let mut job = desktop_job(mode, (160, 120), -1);
        job.camera.roll = 0.63;
        let frame = replan(&mut pipeline, job);
        assert!(frame.has_solid && frame.has_edges);
        assert!(frame.diagram.is_none());
        let geometry = frame.geometry.expect("closed geometry");
        assert_eq!(geometry.camera.roll, 0.63);
        (
            pipeline.edges_rgba().to_vec(),
            frame.pick.pick().to_vec(),
            pipeline.solid_rgba().to_vec(),
        )
    };
    let path = snapshot(2);
    let ray = snapshot(5);
    assert_eq!(
        path, ray,
        "the selected tracer must not change the solid layer"
    );
    assert!(ray.0.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
    assert!(ray.0.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
}

#[test]
fn a_real_diagram_double_click_resolves_its_panel() {
    let mut pipeline = PreviewPipeline::new();
    let frame = replan(&mut pipeline, web_job(3, (360, 180), -1));
    let diagram = frame.diagram.expect("the fixture closes");
    // The three panels sit side by side; the middle of each third is inside it.
    let panel_at_view = |x: f32| {
        view::contain_pixel(x, 180.0, 720.0, 360.0, diagram.width(), diagram.height())
            .and_then(|(px, py)| diagram.panel_at(px, py))
    };
    let crown = panel_at_view(120.0);
    assert_eq!(crown, Some(PanelKind::Crown));
    assert_eq!(
        view::toggle_enlarged_panel(None, crown),
        Some(PanelKind::Crown)
    );
}

/// The Diagram view's panel layout rides on the frame's geometry, so an app places drag
/// handles on the pixels that were drawn; every other view mode carries none.
#[test]
fn a_diagram_frame_carries_the_layout_it_was_drawn_with() {
    let plan = |view_mode: u8, enlarged: i32| {
        replan(
            &mut PreviewPipeline::new(),
            desktop_job(view_mode, (360, 180), enlarged),
        )
    };
    let solid = plan(0, -1);
    assert!(
        solid.geometry.expect("geometry").diagram.is_none(),
        "only the Diagram view has panels"
    );

    let three = plan(3, -1);
    let drawn = three.diagram.expect("the fixture closes");
    let layout = three
        .geometry
        .expect("geometry")
        .diagram
        .expect("a Diagram frame carries its panel layout");
    assert_eq!(*layout, drawn.layout);
    assert_eq!(layout.panels.len(), 3);
    assert!(!layout.enlarged);
    assert_eq!(layout.gear_teeth, 96);

    let enlarged = plan(3, 1);
    let layout = enlarged
        .geometry
        .expect("geometry")
        .diagram
        .expect("an enlarged frame carries its layout too");
    assert!(layout.enlarged);
    assert_eq!(layout.panels.len(), 1);
    assert_eq!(layout.panels[0].kind, PanelKind::Pavilion);
}

/// A whole diagram frame handed back through `recycle_diagram` (as the desktop's sink hands
/// back the frame it takes off screen) is drawn into by the next Diagram frame: the pixel,
/// facet-pick and tooth-pick buffers keep their allocations, and the picture is the fresh
/// one's.
///
/// Fails when a hand-back moves the pick or tooth buffer out of the frame (the next frame then
/// allocates new ones), or when the recycled frame is not drawn into at all.
#[test]
fn a_recycled_diagram_frame_is_reused_and_draws_the_same_picture() {
    let job = || web_job(3, (360, 180), -1);
    let fresh = replan(&mut PreviewPipeline::new(), job())
        .diagram
        .expect("the fixture closes");

    let mut pipeline = PreviewPipeline::new();
    let first = replan(&mut pipeline, job())
        .diagram
        .expect("the fixture closes");
    // The whole frame answers what the app reads while it is on screen.
    assert!(first.pick().iter().any(|&id| id != 0));
    assert!(!first.color().is_empty() && first.panel_at(120, 90).is_some());
    let (pointer, capacity) = (first.color().as_ptr(), first.color().len());
    let (pick_pointer, tooth_pointer) = (first.pick().as_ptr(), first.tooth().as_ptr());
    pipeline.recycle_diagram(first);

    let second = replan(&mut pipeline, job())
        .diagram
        .expect("the fixture closes");
    assert_eq!(
        second.color().as_ptr(),
        pointer,
        "the pixel buffer is reused"
    );
    assert_eq!(second.color().len(), capacity);
    assert_eq!(
        second.pick().as_ptr(),
        pick_pointer,
        "the facet pick is reused"
    );
    assert_eq!(
        second.tooth().as_ptr(),
        tooth_pointer,
        "the tooth pick is reused"
    );
    assert_eq!(second.color(), fresh.color());
    assert_eq!(second.pick(), fresh.pick());
    assert_eq!(second.tooth(), fresh.tooth());
    assert_eq!(second.layout, fresh.layout);
}

/// A partly cut stone's frame says which tiers its facet ids number, so a pick or an
/// outline built from the frame uses the same facets; the finished stone says nothing.
#[test]
fn a_cut_frame_names_the_tiers_its_facet_ids_number() {
    let tier_count = pin_design().tiers.len();
    let geometry_at = |steps: Option<usize>| {
        let mut job = desktop_job(0, (160, 120), -1);
        job.cut_steps = steps;
        replan(&mut PreviewPipeline::new(), job)
            .geometry
            .expect("a cut stone still meshes")
    };
    assert!(geometry_at(None).visible_tiers.is_none());

    let rough = geometry_at(Some(0));
    let tiers = rough.visible_tiers.expect("the rough names its tiers");
    assert_eq!(tiers.len(), tier_count);
    assert!(tiers.iter().all(|&shown| !shown), "no tier is cut yet");

    let three = geometry_at(Some(3));
    let tiers = three
        .visible_tiers
        .expect("a partly cut stone names its tiers");
    let shown: Vec<usize> = tiers
        .iter()
        .enumerate()
        .filter(|&(_, &shown)| shown)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        shown,
        [4, 5, 6],
        "the first three steps of the cutting order are the girdle, the pavilion mains and \
         the lower girdles (stored at 4, 5, 6), not the first three stored tiers"
    );
}

#[test]
fn a_replan_frame_carries_geometry_at_the_request_size_and_pose() {
    let (_, frame) = small_planned_pipeline();
    let geometry = frame
        .geometry
        .expect("a closed design always carries geometry");
    assert_eq!(geometry.size, SMALL, "the size the raster used");
    assert_eq!(geometry.camera, PIN_CAMERA, "the pose the raster used");
    assert!(!geometry.corner_points.is_empty());
    assert_eq!(
        geometry.facet_centroids.len(),
        frame.stone.planes.len(),
        "one centroid slot per plane"
    );
    assert!(geometry.facet_centroids.iter().any(Option::is_some));
    assert!(geometry.bounding_radius > 0.0);
    assert!((geometry.bounding_radius - frame.mesh_bounding_radius).abs() < 1e-12);
}

#[test]
fn the_picked_cube_face_is_incident_only_on_its_four_corners() {
    let planes = box_planes(1.0);
    let frame = PreviewPipeline::new()
        .render(reproject_request(
            &planes,
            FLAT_CAMERA,
            SMALL,
            ViewMode::Solid,
        ))
        .expect("cube frame");
    let geometry = frame.geometry.expect("closed cube");
    let face = frame
        .pick
        .facet_at(SMALL.0 / 2, SMALL.1 / 2)
        .expect("the camera looks straight at a cube face");
    let normal = planes[face as usize].0;
    assert_eq!(geometry.corner_points.len(), 8);
    assert_eq!(geometry.corner_facets.len(), 8);
    for (index, &point) in geometry.corner_points.iter().enumerate() {
        assert_eq!(
            geometry.corner_facets[index].contains(&face),
            normal.dot(point) > 0.0,
            "picked face {face} at corner {point:?}"
        );
    }
}

#[test]
fn a_reproject_frame_carries_geometry_shared_with_the_replan() {
    let (mut pipeline, frame) = small_planned_pipeline();
    let planned = frame.geometry.expect("planned geometry");
    let turned = camera::orbit_step(PIN_CAMERA, 40.0, 0.0);
    let reprojected = pipeline
        .reproject(turned, (80, 60), ViewMode::Solid, None)
        .expect("reprojected")
        .geometry
        .expect("a reproject carries geometry too");
    assert_eq!(reprojected.size, (80, 60));
    assert_eq!(reprojected.camera, turned);
    assert!(
        Arc::ptr_eq(&planned.corner_points, &reprojected.corner_points)
            && Arc::ptr_eq(&planned.corner_facets, &reprojected.corner_facets)
            && Arc::ptr_eq(&planned.facet_centroids, &reprojected.facet_centroids),
        "the corner, incidence and centroid tables are built once per mesh"
    );
}

/// The promise of [`FrameGeometry`](crate::preview::FrameGeometry): the pose and size it
/// reports, with the roll and the pan, are the ones the pick buffer was drawn with. A facet's
/// centroid projected with that pose lands on a pixel the pick buffer names after the same
/// facet.
///
/// Fails when the geometry reports a pose other than the drawn one (a pan or roll that is
/// dropped or applied twice moves the centroids by tens of pixels), or a size other than the
/// pick buffer's.
#[test]
fn the_frame_geometry_pose_and_size_project_onto_the_pick_buffer_with_roll_and_pan() {
    let posed = CameraPose {
        roll: 0.4,
        pan: [0.2, -0.1],
        ..PIN_CAMERA
    };
    let mut job = desktop_job(0, (160, 120), -1);
    job.camera = posed;
    let frame = replan(&mut PreviewPipeline::new(), job);
    let geometry = frame.geometry.as_ref().expect("closed geometry");
    assert_eq!(geometry.camera, posed);
    assert_eq!(geometry.size, (160, 120));
    assert_eq!(
        (frame.pick.width(), frame.pick.height()),
        geometry.size,
        "the geometry's size is the pick buffer's"
    );
    let hits = |pose: CameraPose| {
        let camera = Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
            .expect("the test pose is a valid camera")
            .with_roll(pose.roll)
            .with_pan(pose.pan);
        geometry
            .facet_centroids
            .iter()
            .enumerate()
            .filter(|&(id, centroid)| {
                let Some(centroid) = *centroid else {
                    return false;
                };
                let Some((x, y, _)) = crate::raster::project_point(
                    &camera,
                    centroid,
                    geometry.size.0,
                    geometry.size.1,
                ) else {
                    return false;
                };
                // Pixel centres sit on integers, so the pixel under a point is the rounded one.
                let (Ok(col), Ok(row)) = (
                    u32::try_from(round_to_i32(x)),
                    u32::try_from(round_to_i32(y)),
                ) else {
                    return false;
                };
                frame.pick.facet_at(col, row) == u32::try_from(id).ok()
            })
            .count()
    };
    let drawn = hits(posed);
    let unposed = hits(CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        ..posed
    });
    assert!(
        drawn >= 8,
        "the visible facets' centroids land on their own pixels: {drawn}"
    );
    assert!(
        unposed < drawn,
        "a pose without the roll and pan does not: {unposed} against {drawn}"
    );
}

/// A pixel of the buffer answers with its facet (`0` is the background), and nothing past
/// the edge does, however far past.
///
/// Fails when the last row or column answers wrongly or a coordinate past the edge wraps into
/// the next row.
#[test]
fn facet_at_answers_every_pixel_of_the_buffer_and_nothing_past_its_edge() {
    let pick = PickBuffer::new(3, 2, vec![0, 1, 2, 3, 4, 5]).expect("3 x 2 holds six entries");
    assert_eq!(pick.facet_at(0, 0), None, "zero is the background");
    assert_eq!(pick.facet_at(1, 0), Some(0));
    assert_eq!(pick.facet_at(2, 0), Some(1));
    assert_eq!(pick.facet_at(0, 1), Some(2));
    assert_eq!(pick.facet_at(2, 1), Some(4), "the last pixel is inside");
    for (x, y) in [(3, 0), (0, 2), (3, 2), (u32::MAX, 0), (0, u32::MAX)] {
        assert_eq!(pick.facet_at(x, y), None, "({x}, {y}) is past the edge");
    }
    assert!(
        PickBuffer::new(3, 2, vec![0; 5]).is_err(),
        "a short buffer is refused"
    );
    assert!(
        PickBuffer::new(u32::MAX, u32::MAX, Vec::new()).is_err(),
        "a size whose product overflows or never fits is refused"
    );
}

/// The outlines an app sets out of band reach the pixels through `render_request`: provisional
/// and moved ones draw, in their own colors, and a cleared set draws nothing.
///
/// Fails when the render step stops stamping the shared outlines onto the frame's style.
#[test]
fn outlines_set_out_of_band_reach_the_pixels_through_render_request() {
    let facet_count = build_planned_frame(web_job(0, (96, 72), -1)).planes.len();
    let ids: Vec<u32> = (0..u32::try_from(facet_count).expect("a small count")).collect();
    let drawn_with = |outlines: Outlines| {
        let shared: SharedOutlines = Arc::new(Mutex::new(outlines));
        let mut memory = WorkerMemory::with_shared(Some(shared), None);
        let mut cache = MeshCache::default();
        let mut rasterizer = SolidRasterizer::new(1, 1);
        let mut edges = SolidRasterizer::new(1, 1);
        render_request(
            &mut cache,
            &mut rasterizer,
            &mut edges,
            &mut memory,
            RedrawRequest::Planned(Box::new(build_planned_frame(web_job(0, (96, 72), -1)))),
        )
        .expect("a planned request always resolves");
        fnv(rasterizer.color())
    };
    let none = drawn_with(Outlines::default());
    let provisional = drawn_with(Outlines {
        provisional: ids.clone(),
        moved: Vec::new(),
        numbering: None,
    });
    let moved = drawn_with(Outlines {
        provisional: Vec::new(),
        moved: ids,
        numbering: None,
    });
    assert_ne!(provisional, none, "provisional outlines are drawn");
    assert_ne!(moved, none, "moved outlines are drawn");
    assert_ne!(provisional, moved, "each in its own color");
}
