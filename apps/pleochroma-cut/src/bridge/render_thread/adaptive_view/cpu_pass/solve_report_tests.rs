//! A failed field solve reaches the report of the adaptive viewport's tile
//! tracer.

use super::*;
use crate::bridge::render_thread::adaptive_view::{AdaptiveView, Wanted};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, InjectedFieldSolveFailure, LightingPreset,
            PixelSolveFailures, surface::SurfaceScene,
        },
    },
};

/// A companion channel of a uniaxial stone.
const FAILED: usize = 3;
/// The frame's edge in pixels.
const EDGE: u32 = 48;
/// The centre pixel, on the stone.
const CENTRE: u32 = 24 * EDGE + 24;

/// Fails if the tile tracer of the adaptive viewport pass drops the failed field solves.
#[test]
fn a_failed_solve_is_reported_by_the_adaptive_tile_tracer() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    // One bounce, so a sample that hits the stone solves exactly once.
    let frame = BackendFrame {
        width: EDGE,
        height: EDGE,
        yaw: 0.35,
        pitch: 0.28,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material: &material,
        max_bounces: 1,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    };
    let mut view = AdaptiveView::default();
    assert!(view.sync(Wanted {
        applies: true,
        reset: false,
        first_pass_done: true,
        size: (EDGE, EDGE),
        cap: 128,
    }));
    let engaged = view.engaged.as_mut().expect("a run is engaged");
    let pass = engaged.run.next_pass().expect("a first pass");
    let prepared = PreparedMaterial::try_new(&material).expect("the material prepares");
    let plane_soa = build_plane_soa(&planes);
    let prepared_tools = PreparedTools::new(&[]);
    let lights = frame.environment.studio_lights();
    let tracer = PassTracer {
        frame: &frame,
        planes: &plane_soa,
        tools: &prepared_tools,
        finishes: &[],
        prepared: &prepared,
        lights: lights.as_ref(),
        cache: None,
        shader: None,
    };
    let cancel = AtomicBool::new(false);
    // The corner pixel (background) and the centre pixel (stone).
    let run = |x: u32, y: u32| {
        let mut report = FrameSolveReport::default();
        let pixels = tracer
            .trace_rect((x, y, x + 1, y + 1), &pass, &cancel, &mut report)
            .expect("not cancelled");
        (pixels, report)
    };
    let (clean, report) = run(24, 24);
    assert!(report.is_clean(), "control: no solve fails");
    let (corner, _) = run(0, 0);

    let _injected = InjectedFieldSolveFailure::channel(FAILED);
    let (_, report) = run(24, 24);
    let mut every_sample = FieldSolveFailures::NONE;
    for _ in 0..pass.spp {
        every_sample.record(FAILED);
    }
    assert_eq!(
        report.pixel(CENTRE),
        Some(&PixelSolveFailures {
            samples: pass.spp,
            channels: every_sample,
        })
    );
    assert_eq!(report.pixel_count(), 1);
    assert_eq!(report.solve_count(), u64::from(pass.spp));
    let (corner_again, report) = run(0, 0);
    assert!(report.is_clean(), "a miss solves nothing");
    assert_eq!(corner_again, corner);
    assert_eq!(clean.len(), 1);
}
