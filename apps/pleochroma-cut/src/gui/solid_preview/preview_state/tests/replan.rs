//! The replan path as THIS app runs it: the controller, the gate and the worker threads
//! around [`super::super::plan_worker::build_planned_frame`], and the desktop's
//! [`super::super::render::render_request`] wrapper that hands the sink Slint pixel buffers.
//!
//! What a job plans and what the render side remembers between requests are tested in
//! `pleochroma_solid::preview` (`tests::plan_frames`, `tests::worker_state`).

use super::{
    super::{
        MeshCache, SolidRasterizer,
        plan_worker::build_planned_frame,
        render::render_request,
        request::{PlanJob, RedrawRequest},
        state::WorkerMemory,
    },
    *,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_solid::preview::{StoneGeometryBuf, test_pins::pin_design, view::ReplanBasis};

pub(super) fn tier(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A minimal, all-default [`PlanJob`] for a test that only cares about a
/// couple of fields -- built with `..` from this so a new `PlanJob` field
/// never forces every one of this module's tests to list it.
pub(super) fn plan_job(design: Design) -> PlanJob {
    let n_d = design.effective_refractive_index();
    PlanJob {
        design: Arc::new(design),
        basis: ReplanBasis::FullSolve,
        camera: CAMERA,
        size: (16, 16),
        selected_tier: None,
        n_d,
        view_mode: ViewMode::Solid,
        view_serial: ViewSerial::next(),
        generation: 0,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    }
}

/// The Cut To position belongs to one request: each frame is cut as its own request says,
/// and nothing is left behind for the next one.
#[test]
fn a_replan_draws_the_cut_it_was_asked_for() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(pin_design());
    let steps = [Some(0), Some(1), None];

    for (index, (generation, cut_steps)) in (7_u64..).zip(steps).enumerate() {
        state.request_replan(ReplanRequest {
            cut_steps,
            ..replan_request(&design, generation)
        });
        let calls = sink.wait_until("the cut asked for", DEADLINE, |c| c.len() > index);
        assert!(calls[index].0, "every step of this design is a closed stone");
    }

    let solved = design.solve().expect("the pin design solves");
    let expected = steps.map(|cut_steps| {
        crate::gui::solid_preview::cut_slider::cut_geometry(&design, Some(&solved), cut_steps)
            .planes
            .len()
    });
    assert_eq!(sink.plane_counts(), expected);
    assert!(expected[0] != expected[1] && expected[1] != expected[2]);
    assert_ne!(expected[0], expected[2]);
}

/// The mode is switched while the FIRST plan is still in flight (no stone, so no redraw can
/// carry the switch): the view is kept anyway and the first frame shows the new mode.
#[test]
fn a_mode_switched_while_the_first_plan_is_in_flight_shows_in_the_first_frame() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    // The plan is made at the Solid ...
    let frame = build_planned_frame(plan_job(pin_design()));
    // ... and the cutter switches to the Diagram before it lands.
    state.note_view(CAMERA, (16, 16), 3);
    state.submit(
        RedrawRequest::Planned(Box::new(frame)),
        state.take_picture(PictureSubject::Design),
    );
    sink.wait_until("the first frame", DEADLINE, |c| !c.is_empty());
    assert_eq!(sink.diagrams(), [true], "the first frame is the Diagram");
}

/// A plan that lands after an orbit is drawn at the newer camera: the plan is built at
/// `CAMERA`, a different yaw is noted afterwards (same size and mode), and the first frame's
/// geometry carries the noted camera. Fails if `newest_view_over` stops applying the camera.
#[test]
fn a_plan_that_lands_after_an_orbit_is_drawn_at_the_newer_camera() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let frame = build_planned_frame(plan_job(pin_design()));
    let orbited = CameraPose { yaw: 0.7, ..CAMERA };
    state.note_view(orbited, (16, 16), 0);
    state.submit(
        RedrawRequest::Planned(Box::new(frame)),
        state.take_picture(PictureSubject::Design),
    );
    sink.wait_until("the first frame", DEADLINE, |c| !c.is_empty());
    assert_eq!(
        sink.cameras(),
        [Some(orbited)],
        "the plan is drawn at the camera noted after it was made"
    );
}

#[test]
fn a_newer_view_overrides_only_an_older_plan() {
    use super::super::render::newest_view_over;
    let slot = |serial| pleochroma_solid::preview::ViewSlot {
        camera: CAMERA,
        size: (16, 16),
        view_mode: ViewMode::Solid,
        serial,
    };
    let older = slot(ViewSerial::next());
    let newer = slot(ViewSerial::next());
    assert_eq!(newest_view_over(older, Some(newer)), Some(newer));
    assert_eq!(newest_view_over(newer, Some(older)), None);
    assert_eq!(newest_view_over(older, None), None);
}

#[test]
fn the_worker_refuses_plans_behind_the_floor_or_the_newest_request() {
    use super::super::render::{frame_is_behind_floor, plan_is_refused, stone_frame_is_stale};
    assert!(frame_is_behind_floor(true, 4, 5));
    assert!(frame_is_behind_floor(false, 4, 5));
    assert!(!frame_is_behind_floor(true, 5, 5));
    assert!(!frame_is_behind_floor(false, 0, 5));
    assert!(plan_is_refused(4, 5, 0));
    assert!(plan_is_refused(5, 0, 6));
    assert!(!plan_is_refused(6, 5, 6));
    assert!(stone_frame_is_stale(4, 5));
    assert!(!stone_frame_is_stale(0, 5));
}



/// An unsolvable design planned against masts left over from before a tier add or remove
/// must not panic the plan worker, which would then ignore every later replan.
#[test]
fn a_stale_mast_list_on_an_unsolvable_design_does_not_kill_the_plan_worker() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let unsolvable = Arc::new(Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: false,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![
            tier("C1", 30.0, MeetConstraint::MeetExisting),
            tier("C2", 40.0, MeetConstraint::MeetExisting),
        ],
    ));
    let leftover_masts = vec![SolvedTier {
        mast: 0.5,
        strategy: SolveStrategy::ScaleReference,
        detail: "from before the edit".to_string(),
    }];

    state.request_replan(ReplanRequest {
        cut_steps: Some(1),
        basis: ReplanBasis::Chain {
            last_solved: leftover_masts,
            dirty: std::collections::BTreeSet::new(),
        },
        ..replan_request(&unsolvable, 1)
    });
    sink.wait_until("the unsolvable frame", DEADLINE, |c| !c.is_empty());

    state.request_replan(replan_request(&Arc::new(pin_design()), 2));
    let calls = sink.wait_until("the frame after it", DEADLINE, |c| c.len() >= 2);
    assert!(calls[1].0, "the worker is alive and draws the next design");
}

/// A request for [`state.request_replan`](SolidPreviewState::request_replan) with
/// everything defaulted: a full solve of `design` at `generation`.
pub(super) fn replan_request(design: &Arc<Design>, generation: u64) -> ReplanRequest {
    ReplanRequest {
        takes_picture: true,
        design: Arc::clone(design),
        basis: ReplanBasis::FullSolve,
        camera: CAMERA,
        size: (16, 16),
        selected_tier: None,
        cut_steps: None,
        n_d: design.effective_refractive_index(),
        view_mode: 0,
        generation,
        tint_preform: true,
        enlarged_panel: -1,
        look: None,
    }
}

/// What the docs of the request and the frame promise: the pixels are the request's size, the
/// edges layer belongs to the two combined views, only a planned frame carries masts and a
/// camera frame carries the last planned generation on.
#[test]
fn a_frame_has_the_pixels_the_edges_and_the_masts_its_docs_promise() {
    for mode in 0..=5_u8 {
        let mut mesh_cache = MeshCache::default();
        let mut rasterizer = SolidRasterizer::one_pixel();
        let mut edges_rasterizer = SolidRasterizer::one_pixel();
        let mut memory = WorkerMemory::default();
        let frame = render_request(
            &mut mesh_cache,
            &mut rasterizer,
            &mut edges_rasterizer,
            &mut memory,
            planned_request(pin_design(), mode, (24, 20), 7),
        )
        .expect("a Planned request always resolves");
        let geometry = frame.geometry.as_ref().expect("a closed stone");
        assert_eq!(geometry.size, (24, 20), "mode {mode}");
        if let Some(image) = &frame.image {
            assert_eq!((image.width(), image.height()), (24, 20), "mode {mode}");
        }
        assert_eq!(frame.edges_image.is_some(), matches!(mode, 2 | 5), "mode {mode}");
    }

    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::one_pixel();
    let mut edges_rasterizer = SolidRasterizer::one_pixel();
    let mut memory = WorkerMemory::default();
    let mut draw = |request: RedrawRequest| {
        render_request(
            &mut mesh_cache,
            &mut rasterizer,
            &mut edges_rasterizer,
            &mut memory,
            request,
        )
        .expect("the request resolves")
    };
    let camera_redraw = |stone: StoneGeometryBuf, stone_generation| RedrawRequest::Reproject {
        geometry: Arc::new(stone),
        stone_generation,
        camera: CameraPose { yaw: 1.0, ..CAMERA },
        size: (24, 20),
        view_mode: ViewMode::Solid,
        gear: None,
        view_serial: ViewSerial::next(),
        overlay: None,
        echo: false,
    };
    let planned = draw(planned_request(pin_design(), 0, (24, 20), 7));
    let same = StoneGeometryBuf::from_halfspaces(&planned.planes)
        .with_preform_planes(planned.preform_planes);
    let orbit = draw(camera_redraw(same, 7));
    assert!(orbit.solved.is_none());
    assert_eq!(orbit.generation, 7);
    let other = draw(camera_redraw(
        StoneGeometryBuf::from_halfspaces(&box_planes(0.6)),
        0,
    ));
    assert!(other.solved.is_none());
    assert_eq!(other.generation, 0);

    let unsolved = draw(planned_request(
        super::worker_findings::unsolvable_design(),
        0,
        (24, 20),
        8,
    ));
    assert!(unsolved.solved.is_none());
}

/// The view code of a request is that of `ViewMode`; a request with an unknown one does
/// nothing.
#[test]
fn an_unknown_view_code_does_nothing() {
    assert!(ViewMode::from_index(6).is_none());
    assert!(ViewMode::from_index(5).is_some());
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(pin_design());
    state.request_replan(ReplanRequest {
        view_mode: 6,
        ..replan_request(&design, 7)
    });
    state.request_replan(replan_request(&design, 8));
    sink.wait_until("the one frame", DEADLINE, |calls| !calls.is_empty());
    assert_eq!(sink.generations(), [8]);
}

/// Builds a `RedrawRequest::Planned` request: [`build_planned_frame`] on
/// a `PlanJob`, then boxed. A test-only stand-in kept synchronous.
pub(in super::super) fn planned_request(
    design: Design,
    view_mode: u8,
    size: (u32, u32),
    generation: u64,
) -> RedrawRequest {
    let frame = build_planned_frame(PlanJob {
        size,
        view_mode: ViewMode::from_index(view_mode).expect("a known view mode"),
        generation,
        ..plan_job(design)
    });
    RedrawRequest::Planned(Box::new(frame))
}

/// The desktop's `render_request` wrapper maps every field of the crate's frame onto the
/// sink's frame: the solved masts, the freshness, the generation, the geometry and the mesh
/// radius pass through, and the buffers of a view the mode does not draw stay absent.
///
/// The crate's own tests cover how the frame is made (`tests::worker_state`,
/// `tests::frame_geometry`); this one covers the wrapper.
#[test]
fn render_request_carries_solved_and_freshness_through_to_the_worker_frame() {
    let design = pin_design();
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();

    let frame = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        planned_request(design, 0, (24, 20), 7),
    )
    .expect("a Planned request always resolves");
    assert!(frame.has_solid);
    assert!(!frame.freshness.held_over);
    assert_eq!(frame.solved.map(|s| s.len()), Some(8));
    assert_eq!(
        frame.generation, 7,
        "the request's own generation must reach the finished frame unchanged"
    );
    assert!(
        frame.edges_image.is_none(),
        "view_mode 0 never builds edges"
    );
    assert!(
        frame.diagram_image.is_none(),
        "view_mode 0 never builds the diagram"
    );
    assert!(
        frame.mesh_bounding_radius > 0.0,
        "a closed stone carries a real radius, not the placeholder"
    );
    let geometry = frame
        .geometry
        .expect("a closed design always carries geometry");
    assert_eq!(
        geometry.size,
        (24, 20),
        "the geometry is at the request's size"
    );
    assert_eq!(geometry.camera, CAMERA, "and at the request's pose");
}

/// A camera-follow `Reproject` after a `Planned` frame carries that frame's
/// generation forward but is NOT itself a planned frame -- `gui::solid_sink`'s
/// out-of-order guard must only ever apply to planned frames, or every orbit after a
/// redraw-only cache write (New/Load/Solve, a background solve) is dropped and the
/// solid raster freezes while the path tracer keeps turning.
#[test]
fn a_reproject_after_a_planned_frame_is_not_planned_but_keeps_its_generation() {
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();

    let planned = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        planned_request(pin_design(), 0, (16, 16), 7),
    )
    .expect("a Planned request always resolves");
    assert!(
        planned.planned,
        "a Planned request must produce a planned frame"
    );
    // The orbit turns the SAME stone: its preform count is part of the stone's identity.
    let stone = StoneGeometryBuf::from_halfspaces(&planned.planes)
        .with_preform_planes(planned.preform_planes);

    let turned = CameraPose {
        yaw: 1.0,
        pitch: 0.3,
        ..CAMERA
    };
    let orbit = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::Reproject {
            geometry: Arc::new(stone),
            stone_generation: 7,
            camera: turned,
            size: (32, 24),
            view_mode: ViewMode::Solid,
            gear: None,
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        },
    )
    .expect("a Reproject request always resolves");
    assert!(!orbit.planned, "an orbit frame must not count as planned");
    assert_eq!(
        orbit.generation, 7,
        "an orbit frame carries the last planned generation forward"
    );
    assert!(orbit.has_solid);
    let geometry = orbit
        .geometry
        .expect("a Reproject frame carries geometry too");
    assert_eq!(geometry.size, (32, 24), "at the NEW size");
    assert_eq!(geometry.camera, turned, "and the NEW pose");
}

#[test]
fn view_mode_both_also_produces_an_edges_image() {
    let design = pin_design();
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();

    let frame = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        planned_request(design, 2, (16, 16), 0),
    )
    .expect("a Planned request always resolves");
    assert!(frame.edges_image.is_some());
    assert!(
        frame.diagram_image.is_none(),
        "view_mode 2 never builds the diagram"
    );
}

/// View mode 3: the worker must build the 2D faceting diagram, its own pick
/// buffer, and the facet-id-indexed hover-text/tier tables a diagram click
/// needs -- see `PreviewFrame::hover_text`'s doc comment for why
/// those travel with the frame instead of being recomputed on the UI thread.
#[test]
fn view_mode_diagram_produces_the_diagram_image_and_its_side_tables() {
    let design = pin_design();
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut edges_rasterizer = SolidRasterizer::try_new(16, 16).expect("a small frame");
    let mut memory = WorkerMemory::default();

    let frame = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        planned_request(design, 3, (240, 120), 0),
    )
    .expect("a Planned request always resolves");
    assert!(frame.diagram.is_some());
    assert!(frame.diagram_image.is_some());
    // The whole frame travels: its facet pick and the index wheel's tooth pick, at the
    // frame's size, answer the hover and the click.
    let diagram = frame
        .diagram
        .as_ref()
        .expect("view_mode 3 must hand over the diagram frame");
    assert_eq!((diagram.width(), diagram.height()), (240, 120));
    assert_eq!(diagram.pick().len(), 240 * 120);
    assert_eq!(diagram.tooth().len(), 240 * 120);
    let hover_text = &frame.hover_text;
    assert_eq!(hover_text.len(), frame.facet_owners.flat.len());
    assert_eq!(
        frame.facet_owners.concave.len(),
        hover_text.len(),
        "the concave table is parallel to the flat one"
    );
    // The Table tier's facet (id 0, right after the preform's own planes on
    // this fixture -- see `facet_map.rs`'s own doc comment) must have a
    // non-empty hover string and a resolved tier index somewhere in the table.
    assert!(hover_text.iter().any(|t| t.contains("Table")));
}
