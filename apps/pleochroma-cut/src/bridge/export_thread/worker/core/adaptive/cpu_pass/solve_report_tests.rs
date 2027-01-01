//! A failed field solve reaches the report of the adaptive export's tile
//! tracer.

use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{InjectedFieldSolveFailure, LightingPreset},
    },
};

/// A companion channel of a uniaxial stone.
const FAILED: usize = 3;
/// The frame's edge in pixels.
const EDGE: u32 = 48;
/// The centre pixel, on the stone.
const CENTRE: u32 = 24 * EDGE + 24;

/// Fails if the tile tracer of the adaptive export pass drops the failed field solves.
#[test]
fn a_failed_solve_is_reported_by_the_adaptive_export_tracer() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    let prepared = PreparedMaterial::try_new(&material).expect("the material prepares");
    let plane_soa = build_plane_soa(&planes);
    let prepared_tools = PreparedTools::new(&[]);
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let lights = environment.studio_lights();
    let fluorescence = Fluorescence::none();
    // One bounce, so a sample that hits the stone solves exactly once.
    let tracer = PassTracer {
        camera: &camera,
        width: EDGE,
        height: EDGE,
        stone: StoneGeometry {
            planes: &planes,
            tools: &[],
        },
        plane_soa: &plane_soa,
        prepared_tools: &prepared_tools,
        finishes: &[],
        prepared: &prepared,
        fluorescence,
        max_bounces: 1,
        environment,
        lights: lights.as_ref(),
        surface: SurfaceScene::IDEAL,
        cache: None,
        shader: None,
    };
    let cancel = AtomicBool::new(false);
    let run = |x: u32, y: u32| {
        let mut report = FrameSolveReport::default();
        let pairs = tracer
            .trace_rect((x, y, x + 1, y + 1), (0, 2), &mut report, &cancel)
            .expect("not cancelled");
        (pairs, report)
    };
    let (_, report) = run(24, 24);
    assert!(report.is_clean(), "control: no solve fails");
    let (corner, _) = run(0, 0);
    // Fails if a tile ignores a raised cancel flag until its end (the pass
    // then holds a thread for a whole tile of samples).
    let raised = AtomicBool::new(true);
    assert_eq!(
        tracer.trace_rect(
            (0, 0, 4, 4),
            (0, 2),
            &mut FrameSolveReport::default(),
            &raised
        ),
        None
    );

    let _injected = InjectedFieldSolveFailure::channel(FAILED);
    let (_, report) = run(24, 24);
    assert_eq!((report.pixel_count(), report.solve_count()), (1, 2));
    assert!(report.pixel(CENTRE).is_some(), "the stone pixel");
    let (corner_again, report) = run(0, 0);
    assert!(report.is_clean(), "a miss solves nothing");
    assert_eq!(corner_again, corner);
}
