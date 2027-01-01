use super::*;
use pleochroma::optics::{
    absorption::AbsorptionBand,
    fluorescence::{EmissionBand, FluorescentEmitter},
    raytracer::surface::FacetingMachine,
};
use std::{
    sync::{Mutex, PoisonError, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// Where [`record`] sends the session and view of each report.
static POSTED: Mutex<Option<mpsc::Sender<(u64, u64)>>> = Mutex::new(None);

fn record(msg: FrameMsg) {
    if let Some(sender) = POSTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        let _ = sender.send((msg.session_id, msg.generation));
    }
    drop(msg);
}

#[test]
fn a_refused_thread_is_asked_for_again_by_the_next_request() {
    let (send, posted) = mpsc::channel();
    *POSTED.lock().unwrap_or_else(PoisonError::into_inner) = Some(send);
    let latest = Arc::new(AtomicU64::new(1));
    let request = ViewRequest {
        generation: 1,
        pose: POSE,
        size: (24, 16),
        renderer: Renderer::Ray,
        overlay_wanted: false,
        high_contrast: false,
        backdrop: Backdrop::Grey,
    };
    let pair = || (Some(side()), Some(side()));
    let solid = spawn_solid_worker(3, pair(), Arc::clone(&latest), record);
    let traced = spawn_traced_worker(4, pair(), latest, record);
    for (name, session, worker) in [("compare-solid", 3, &solid), ("compare-traced", 4, &traced)] {
        let fault = crate::harness_support::refuse_next_thread(name);
        assert!(worker.submit(request).is_err(), "{name}");
        assert!(fault.reached(), "{name}");
        assert_eq!(posted.try_recv(), Err(mpsc::TryRecvError::Empty), "{name}");
        assert!(worker.submit(request).is_ok(), "{name}");
        assert_eq!(
            posted.recv_timeout(Duration::from_secs(60)),
            Ok((session, 1)),
            "{name}"
        );
    }
}

const POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.6,
    pitch: 0.45,
    distance: 3.5,
    pan: [0.0, 0.0],
};

fn side() -> SideGeometry {
    use super::super::session::SideInput;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material.name = Some("Diamond".to_string());
    let material = pleochroma_editor::material_lookup::design_stone_material(&design, &[])
        .map_err(|problem| problem.sentence());
    SideGeometry::from_side(&CompareSide::build(SideInput {
        physics_color: None,
        machine: FacetingMachine::DEFAULT,
        design,
        label: "side".to_string(),
        material,
    }))
}

fn frame(sides: &(SideGeometry, SideGeometry), overlay_wanted: bool) -> FrameEvent {
    frame_themed(sides, overlay_wanted, false)
}

fn frame_themed(
    sides: &(SideGeometry, SideGeometry),
    overlay_wanted: bool,
    high_contrast: bool,
) -> FrameEvent {
    let request = ViewRequest {
        generation: 1,
        pose: POSE,
        size: (24, 16),
        renderer: Renderer::Solid,
        overlay_wanted,
        high_contrast,
        backdrop: Backdrop::Grey,
    };
    solid_frame(
        (
            &mut SolidSideRenderer::default(),
            &mut SolidSideRenderer::default(),
        ),
        (Some(&sides.0), Some(&sides.1)),
        request,
    )
}

fn solid_parts(event: FrameEvent) -> (Pixels, Pixels, Option<Pixels>) {
    match event {
        FrameEvent::Solid {
            before,
            after,
            overlay,
        } => (
            before.expect("a before picture"),
            after.expect("an after picture"),
            overlay,
        ),
        _ => panic!("the solid worker reports a solid pair"),
    }
}

/// The theme flag of a request reaches the solid pictures: the high-contrast one differs
/// (light edges against dark ones). The style itself is the editor crate's.
#[test]
fn the_theme_flag_selects_the_high_contrast_style() {
    let sides = (side(), side());
    let (plain, _, _) = solid_parts(frame(&sides, false));
    let (themed, _, _) = solid_parts(frame_themed(&sides, false, true));
    assert_ne!(plain.as_bytes(), themed.as_bytes());
}

#[test]
fn no_overlay_demand_builds_no_layer() {
    let sides = (side(), side());
    let (_, _, overlay) = solid_parts(frame(&sides, false));
    assert!(overlay.is_none());
}

#[test]
fn an_overlay_demand_builds_a_full_size_layer_and_leaves_the_pair_unchanged() {
    let sides = (side(), side());
    let (before_off, after_off, _) = solid_parts(frame(&sides, false));
    let (before_on, after_on, overlay) = solid_parts(frame(&sides, true));
    assert_eq!(
        overlay.expect("layer requested").as_bytes().len(),
        24 * 16 * 4
    );
    assert_eq!(before_on.as_bytes(), before_off.as_bytes());
    assert_eq!(after_on.as_bytes(), after_off.as_bytes());
}

/// A side that does not solve: no planes and no material.
fn unsolved_side() -> SideGeometry {
    SideGeometry {
        physics_color: None,
        effects: SceneEffects::default(),
        stone: StoneGeometryBuf::default(),
        girdle_frosted: false,
        preform_planes: 0,
        material: None,
    }
}

#[test]
fn a_side_without_a_solid_gets_a_transparent_layer_when_requested() {
    let sides = (side(), unsolved_side());
    let (_, _, overlay) = solid_parts(frame(&sides, true));
    let layer = overlay.expect("layer requested");
    assert_eq!(layer.as_bytes().len(), 24 * 16 * 4);
    assert!(layer.as_bytes().iter().all(|byte| *byte == 0));
}

/// The solid request of `pose` at `size`.
fn solid_request(pose: CameraPose, size: (u32, u32), overlay_wanted: bool) -> ViewRequest {
    ViewRequest {
        generation: 1,
        pose,
        size,
        renderer: Renderer::Solid,
        overlay_wanted,
        high_contrast: false,
        backdrop: Backdrop::Grey,
    }
}

#[test]
fn the_hatch_is_built_once_for_a_size() {
    let (unsolved, solved) = (unsolved_side(), side());
    let mut renderer = SolidSideRenderer::default();
    let mut draw = |side: &SideGeometry, pose, size| {
        solid_side_pixels(&mut renderer, side, solid_request(pose, size, false))
    };
    let turned = CameraPose { yaw: 1.0, ..POSE };
    let no_camera = CameraPose {
        distance: f32::NAN,
        ..POSE
    };

    let (first, first_solid) = draw(&unsolved, POSE, (24, 16));
    let (again, again_solid) = draw(&unsolved, turned, (24, 16));
    let (refused, refused_solid) = draw(&solved, no_camera, (24, 16));
    let hatch = placeholder_rgba((24, 16));
    for picture in [&first, &again, &refused] {
        assert_eq!(picture.as_bytes().as_ptr(), first.as_bytes().as_ptr());
        assert_eq!(picture.as_bytes(), hatch.as_slice());
    }

    let (wider, wider_solid) = draw(&unsolved, POSE, (25, 16));
    assert_eq!((wider.width(), wider.height()), (25, 16));
    assert_ne!(wider.as_bytes().as_ptr(), first.as_bytes().as_ptr());
    let (tiny, tiny_solid) = draw(&unsolved, POSE, (0, 0));
    assert_eq!((tiny.width(), tiny.height()), (1, 1));
    let (back, back_solid) = draw(&unsolved, POSE, (24, 16));
    assert_eq!(back.as_bytes(), first.as_bytes());

    let answers = [
        first_solid,
        again_solid,
        refused_solid,
        wider_solid,
        tiny_solid,
        back_solid,
    ];
    assert_eq!(answers, [false; 6]);
}

#[test]
fn a_solving_side_leaves_the_hatch_alone() {
    let solved = side();
    let request = solid_request(POSE, (24, 16), false);
    let mut renderer = SolidSideRenderer::default();
    let (picture, closed) = solid_side_pixels(&mut renderer, &solved, request);
    assert!(renderer.placeholder.is_none());
    assert!(closed);
    assert_ne!(picture.as_bytes(), placeholder_rgba((24, 16)).as_slice());

    let (hatch, _) = solid_side_pixels(&mut renderer, &unsolved_side(), request);
    let (_, closed) = solid_side_pixels(&mut renderer, &solved, request);
    assert!(closed);
    let kept = renderer.placeholder.as_ref().expect("the hatch is kept");
    assert_eq!(kept.as_bytes().as_ptr(), hatch.as_bytes().as_ptr());
}

/// The before picture, the after picture and the layer of a solid frame that asks for it.
fn solid_of(
    before: Option<&SideGeometry>,
    after: Option<&SideGeometry>,
) -> (Option<Pixels>, Option<Pixels>, Option<Pixels>) {
    let renderers = (
        &mut SolidSideRenderer::default(),
        &mut SolidSideRenderer::default(),
    );
    let request = solid_request(POSE, (24, 16), true);
    match solid_frame(renderers, (before, after), request) {
        FrameEvent::Solid {
            before,
            after,
            overlay,
        } => (before, after, overlay),
        _ => panic!("the solid worker reports a solid pair"),
    }
}

#[test]
fn one_side_gives_one_picture() {
    let one = side();
    let (before, after, layer) = solid_of(Some(&one), Some(&one));
    assert!(layer.is_some());
    let before = before.expect("a before picture");
    let after = after.expect("an after picture");

    let (alone, none, layer) = solid_of(Some(&one), None);
    assert!(none.is_none() && layer.is_none());
    assert_eq!(alone.expect("one picture").as_bytes(), before.as_bytes());

    let (none, alone, layer) = solid_of(None, Some(&one));
    assert!(none.is_none() && layer.is_none());
    assert_eq!(alone.expect("one picture").as_bytes(), after.as_bytes());

    let (before, after, layer) = solid_of(None, None);
    assert!(before.is_none() && after.is_none() && layer.is_none());
}

/// What [`trace_sides`] gives for a small Ray-Traced view, and the sides it announced.
/// With `stop_at_once` the view is superseded from the start, with `stop_after_next` once a
/// second side is announced.
fn traced_sides(
    sides: (Option<&SideGeometry>, Option<&SideGeometry>),
    stop_at_once: bool,
    stop_after_next: bool,
) -> (Option<FrameEvent>, Vec<u8>) {
    let request = ViewRequest {
        renderer: Renderer::Ray,
        ..solid_request(POSE, (8, 8), false)
    };
    let stopped = AtomicBool::new(stop_at_once);
    let mut named = Vec::new();
    let event = trace_sides(
        sides,
        request,
        &mut [None, None],
        &|| stopped.load(Ordering::Relaxed),
        &mut |side| {
            named.push(side);
            stopped.store(stop_after_next, Ordering::Relaxed);
        },
    );
    (event, named)
}

#[test]
fn the_tracer_goes_over_the_sides_that_are_there() {
    let one = side();
    let some = Some(&one);
    let rows = [
        ((some, some), vec![2_u8], [true, true], [8, 8]),
        ((some, None), Vec::new(), [true, false], [8, TRACED_SPP]),
        ((None, some), Vec::new(), [false, true], [TRACED_SPP, 8]),
        ((None, None), Vec::new(), [false, false], [TRACED_SPP; 2]),
    ];
    for (sides, announced, pictures, samples) in rows {
        let (event, named) = traced_sides(sides, false, false);
        assert_eq!(named, announced, "{pictures:?}");
        let Some(FrameEvent::Traced {
            before,
            after,
            spp,
            refusal,
        }) = event
        else {
            panic!("a traced pair: {pictures:?}");
        };
        assert_eq!([before.is_some(), after.is_some()], pictures);
        assert_eq!(spp, samples);
        assert_eq!(refusal, None);
    }

    let (event, named) = traced_sides((some, some), true, false);
    assert!(event.is_none());
    assert_eq!(named, [0_u8; 0]);
    let (event, named) = traced_sides((some, some), false, true);
    assert!(event.is_none());
    assert_eq!(named, [2]);
}

/// A traced view of `renderer` at `pose` and `size`, on `backdrop`.
fn view_on(
    renderer: Renderer,
    pose: CameraPose,
    size: (u32, u32),
    backdrop: Backdrop,
) -> TracedView {
    TracedView {
        pose,
        size,
        renderer,
        optics: PreviewOptics::of(backdrop),
    }
}

/// A traced side stands on the tray its request names, whatever the program's setting is.
#[test]
fn a_traced_side_is_drawn_on_the_backdrop_of_its_request() {
    let draw = |renderer, backdrop| {
        let view = view_on(renderer, POSE, (24, 16), backdrop);
        traced_side_pixels(&side(), view, None, &|| false)
            .pixels
            .as_bytes()
            .to_vec()
    };
    for renderer in [Renderer::Traced, Renderer::Ray] {
        let white = draw(renderer, Backdrop::White);
        assert!(white == draw(renderer, Backdrop::White), "{renderer:?}");
        assert!(white != draw(renderer, Backdrop::Black), "{renderer:?}");
    }

    let bare = SideGeometry {
        material: None,
        ..side()
    };
    let view = view_on(Renderer::Ray, POSE, (24, 16), Backdrop::White);
    let frame = traced_side_pixels(&bare, view, None, &|| false);
    assert_eq!(
        frame.pixels.as_bytes(),
        placeholder_rgba((24, 16)).as_slice()
    );
    assert!(frame.full_estimate_secs.is_none());
    assert_eq!(frame.refusal, None);
}

/// A pose that makes no camera is told as a whole sentence by both traced renderers.
#[test]
fn a_pose_without_a_camera_is_a_whole_sentence_in_both_renderers() {
    use crate::bridge::preview_render::RayPoseError;

    let pose = CameraPose {
        distance: f32::NAN,
        ..POSE
    };
    for (renderer, name) in [(Renderer::Ray, "Ray-Traced"), (Renderer::Traced, "Path-Traced")] {
        let view = view_on(renderer, pose, (8, 8), Backdrop::Grey);
        let frame = traced_side_pixels(&side(), view, None, &|| false);
        assert_eq!(
            frame.refusal,
            Some(format!(
                "The {name} picture is unavailable: the camera is not valid: camera distance \
                 must be finite and positive, got NaN"
            ))
        );
    }
    assert_eq!(
        RayPoseError::Cancelled.to_string(),
        "the render was cancelled"
    );
}

/// A path-traced side that cannot be drawn names its picture and shows the placeholder.
#[test]
fn an_untraceable_side_names_the_picture() {
    let pose = CameraPose {
        distance: f32::NAN,
        ..POSE
    };
    let view = view_on(Renderer::Traced, pose, (8, 8), Backdrop::Grey);
    let frame = traced_side_pixels(&side(), view, None, &|| false);
    let refusal = frame.refusal.expect("the pose makes no camera");
    assert!(
        refusal.starts_with("The Path-Traced picture is unavailable: "),
        "{refusal}"
    );
    assert_eq!(frame.pixels.as_bytes(), placeholder_rgba((8, 8)).as_slice());

    let view = view_on(Renderer::Traced, POSE, (8, 8), Backdrop::Grey);
    let frame = traced_side_pixels(&side(), view, None, &|| false);
    assert_eq!(frame.refusal, None);
}

#[test]
fn a_ray_traced_refusal_names_the_renderer_once() {
    use super::super::session::SideInput;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material.name = Some("Diamond".to_string());
    let material = pleochroma_editor::material_lookup::design_stone_material(&design, &[])
        .map_err(|problem| problem.sentence());
    let glow = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.45,
    }]);
    let side = CompareSide::build(SideInput {
        physics_color: Some(Arc::new(glow)),
        machine: FacetingMachine::DEFAULT,
        design,
        label: "glowing".to_string(),
        material,
    });
    assert_ne!(
        side.stone.planes,
        [] as [pleochroma::geometry::GpuFacetPlane; 0]
    );
    let view = view_on(Renderer::Ray, POSE, (8, 8), Backdrop::Grey);
    let frame = traced_side_pixels(&SideGeometry::from_side(&side), view, None, &|| false);
    let expected = pleochroma::renderer::whitted::WhittedDecline::Fluorescence.message();
    assert_eq!(
        expected,
        "Ray-Traced cannot show this material's lighting effect. Use Path-Traced."
    );
    assert_eq!(frame.refusal.as_deref(), Some(expected));
    assert_eq!(frame.pixels.as_bytes(), placeholder_rgba((8, 8)).as_slice());
    assert!(frame.full_estimate_secs.is_none());
    assert_eq!(
        pair_refusal([frame.refusal, None]),
        Some(format!("Before: {expected}"))
    );
}
