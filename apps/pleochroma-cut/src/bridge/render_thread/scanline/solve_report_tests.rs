//! A failed field solve reaches the report of the live scanline tracer.

use super::*;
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

/// Fails if the scanline row tracer drops the failed field solves (no pixel is reported).
#[test]
fn a_failed_solve_is_reported_by_the_scanline_row_tracer() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Zircon").expect("built-in material");
    // One bounce, so a sample that hits the stone solves exactly once.
    let frame = BackendFrame {
        width: 9,
        height: 9,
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
        spp: 2,
        sample_offset: 0,
        scene_generation: None,
    };
    let prepared = PreparedMaterial::try_new(&material).expect("the material prepares");
    let plane_soa = build_plane_soa(&planes);
    let prepared_tools = PreparedTools::new(&[]);
    let lights = frame.environment.studio_lights();
    let job = ScanlineJob {
        frame: &frame,
        planes: &plane_soa,
        tools: &prepared_tools,
        finishes: &[],
        prepared: &prepared,
        lights: lights.as_ref(),
        stop: &|| false,
    };
    let run = || {
        let mut acc = vec![Vec3::ZERO; 9];
        let (mut depth, mut normal, mut facet) = (vec![0.0; 9], vec![Vec3::ZERO; 9], vec![0; 9]);
        let row = RowSlices {
            acc: &mut acc,
            guides: Some(GuideRow {
                depth: &mut depth,
                normal: &mut normal,
                facet: &mut facet,
            }),
        };
        let mut report = FrameSolveReport::default();
        assert!(trace_row(&job, 4, row, &mut report));
        (acc, report)
    };
    let (clean, report) = run();
    assert!(report.is_clean(), "control: no solve fails");

    let _injected = InjectedFieldSolveFailure::channel(FAILED);
    let (faulty, report) = run();
    let mut once_per_sample = FieldSolveFailures::NONE;
    once_per_sample.record(FAILED);
    once_per_sample.record(FAILED);
    assert_eq!(
        report.pixel(40),
        Some(&PixelSolveFailures {
            samples: 2,
            channels: once_per_sample,
        })
    );
    assert!(report.pixel(36).is_none(), "a miss solves nothing");
    let lost: u64 = report.pixels().map(|(_, p)| u64::from(p.samples)).sum();
    assert_eq!(report.solve_count(), lost, "one solve per lost sample");
    for (x, (now, before)) in (0u32..).zip(faulty.iter().zip(&clean)) {
        if report.pixel(36 + x).is_none() {
            assert_eq!(
                now.to_array().map(f32::to_bits),
                before.to_array().map(f32::to_bits)
            );
        }
    }
}
