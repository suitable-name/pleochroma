//! Tests of the batch loop's pure helpers and the CPU scanline tracer.

use super::*;
use crate::bridge::render_thread::RenderContext;
use pleochroma::optics::raytracer::DEFAULT_FOV_DEG;

#[test]
fn export_rows_are_identical_with_a_refused_helper() {
    use crate::{gui::background::panic_text, harness_support::refuse_next_thread};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    let camera = Camera::new(0.35, 0.28, 5.0, DEFAULT_FOV_DEG).expect("a valid camera");
    let mut normal = vec![Vec3::ZERO; 81];
    let mut fallback = normal.clone();
    render_batch_with_threads((9, 9), 2, 0, &camera, &scene, &mut normal, (4, &|| false))
        .expect("row batch");
    let fault = refuse_next_thread("export-rows");
    render_batch_with_threads((9, 9), 2, 0, &camera, &scene, &mut fallback, (4, &|| false))
        .expect("row batch on the caller");
    assert!(fault.reached());
    let bits = |pixel: Vec3| pixel.to_array().map(f32::to_bits);
    assert!(normal.iter().copied().map(bits).eq(fallback.iter().copied().map(bits)));

    let unwind = catch_unwind(AssertUnwindSafe(|| {
        let _ = render_batch_with_threads(
            (9, 9), 2, 0, &camera, &scene, &mut fallback, (4, &|| panic!("boom")),
        );
    }));
    let payload = unwind.expect_err("the row panic reaches the export guard");
    assert_eq!(panic_text(payload.as_ref()), "boom");
}

/// Fails if the export's row tracer drops the failed field solves (no pixel is
/// reported).
#[test]
fn a_failed_solve_is_reported_by_the_batch_row_tracer() {
    use pleochroma::{
        geometry::{cuts::StandardGemCuts, tool::PreparedTools},
        optics::{
            materials::GemMaterial,
            raytracer::{
                FieldSolveFailures, InjectedFieldSolveFailure, PixelSolveFailures,
                surface::SurfaceScene,
            },
        },
    };
    // A companion channel of a uniaxial stone; one bounce, so a hitting sample solves once.
    const FAILED: usize = 3;
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    scene.material = GemMaterial::by_name("Zircon").expect("built-in material");
    scene.active_planes = StandardGemCuts::standard_round_brilliant();
    scene.max_bounces = 1;
    let camera = Camera::new(0.35, 0.28, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let material = scene.traced_material();
    let prepared = PreparedMaterial::try_new(&material).expect("the material prepares");
    let plane_soa = build_plane_soa(&scene.active_planes);
    let prepared_tools = PreparedTools::new(&[]);
    let environment = scene.lighting_for(&camera, scene.yaw);
    let lights = environment.studio_lights();
    let trace = BatchTrace {
        camera: &camera,
        scene: &scene,
        size: (9, 9),
        samples: (2, 0),
        environment,
        geom: StoneGeometry {
            planes: &scene.active_planes,
            tools: &[],
        },
        plane_soa: &plane_soa,
        prepared_tools: &prepared_tools,
        prepared: &prepared,
        finishes: &[],
        lights: lights.as_ref(),
        surface: SurfaceScene::IDEAL,
        stop: &|| false,
    };
    let run = || {
        let mut row = vec![Vec3::ZERO; 9];
        let mut report = FrameSolveReport::default();
        trace.trace_row(4, &mut row, &mut report);
        (row, report)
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

#[test]
fn a_dominant_gpu_share_settles_on_the_gpu_alone() {
    assert_eq!(settled_gpu_share(0.0), 0.0);
    assert_eq!(settled_gpu_share(0.42), 0.42);
    assert_eq!(settled_gpu_share(0.699), 0.699);
    assert_eq!(settled_gpu_share(HYBRID_MAX_GPU_SHARE), 1.0);
    assert_eq!(settled_gpu_share(0.98), 1.0);
    assert_eq!(settled_gpu_share(1.0), 1.0);
    assert_eq!(settled_gpu_share(f64::NAN), 1.0);
}

#[test]
fn one_core_is_left_to_the_gpu_feeder_and_never_all() {
    assert_eq!(cpu_threads_beside_gpu(0), 1);
    assert_eq!(cpu_threads_beside_gpu(1), 1);
    assert_eq!(cpu_threads_beside_gpu(2), 1);
    assert_eq!(cpu_threads_beside_gpu(12), 11);
}

#[test]
fn the_probe_step_visits_every_row_once() {
    assert_eq!(gcd(12, 18), 6);
    assert_eq!(gcd(7, 0), 7);
    for height in (1usize..=70).chain([512, 1080, 2160, 4320]) {
        let step = spread_step(height);
        assert_eq!(gcd(step, height), 1, "height {height}");
        let mut seen = vec![false; height];
        for claim in 0..height {
            let row = claim * step % height;
            assert!(!seen[row], "height {height}: row {row} twice");
            seen[row] = true;
        }
    }
    // The first claims of a tall image are spread, not the top rows.
    assert_eq!(spread_step(512), 317);
}

#[test]
fn a_probe_with_time_traces_the_same_rows_as_a_plain_batch() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let (width, height) = (6u32, 7u32);
    let camera = Camera::new(0.3, 0.2, scene.distance, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
        .with_roll(scene.camera_roll);
    let material = scene.traced_material();
    let prepared = PreparedMaterial::try_new(&material).expect("Diamond prepares");
    let mut direct = vec![Vec3::ZERO; (width * height) as usize];
    let (rows, ..) = render_prepared_batch(
        (width, height),
        (2, 5),
        &camera,
        (&scene, &prepared),
        &mut direct,
        (3, RowPlan::ALL, &|| false),
        scene.lighting_for(&camera, scene.yaw),
    );
    assert_eq!(rows, height as usize);

    let plan = RowPlan::probe(height, Duration::from_secs(3600));
    assert_eq!(plan.step, 4, "7 rows: step 4");
    let mut probed = vec![Vec3::ZERO; direct.len()];
    let (rows, ..) = render_prepared_batch(
        (width, height),
        (2, 5),
        &camera,
        (&scene, &prepared),
        &mut probed,
        (3, plan, &|| false),
        scene.lighting_for(&camera, scene.yaw),
    );
    assert_eq!(rows, height as usize);
    let w = width as usize;
    for claim in 0..height as usize {
        let y = claim * plan.step % height as usize;
        assert_eq!(
            probed[claim * w..(claim + 1) * w],
            direct[y * w..(y + 1) * w],
            "row slot {claim} must hold image row {y}"
        );
    }
}

/// A degenerate material is refused by the CPU batch
/// entry with the typed preparation error, and no pixel is traced; it never panics.
#[test]
fn a_degenerate_material_is_refused_by_the_cpu_batch_entry() {
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    scene.material = scene.material.clone().with_scattering(0.5, f32::NAN);
    let (width, height) = (4u32, 4u32);
    let camera = Camera::new(0.3, 0.2, scene.distance, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera");
    let mut accum = vec![Vec3::ZERO; (width * height) as usize];
    let refused = render_batch(width, height, 1, 0, &camera, &scene, &mut accum);
    assert_eq!(
        refused,
        Err(PreparedMaterialError::Material(
            pleochroma::optics::materials::MaterialProblem::ScatteringAsymmetry
        ))
    );
    assert!(
        accum.iter().all(|px| *px == Vec3::ZERO),
        "nothing was traced"
    );
}

#[test]
fn a_probe_without_time_traces_nothing() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let (width, height) = (6u32, 7u32);
    let camera = Camera::new(0.3, 0.2, scene.distance, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
        .with_roll(scene.camera_roll);
    let material = scene.traced_material();
    let prepared = PreparedMaterial::try_new(&material).expect("Diamond prepares");
    let mut probed = vec![Vec3::ZERO; (width * height) as usize];
    let (rows, ..) = render_prepared_batch(
        (width, height),
        (1, 0),
        &camera,
        (&scene, &prepared),
        &mut probed,
        (3, RowPlan::probe(height, Duration::ZERO), &|| false),
        scene.lighting_for(&camera, scene.yaw),
    );
    assert_eq!(rows, 0);
    assert!(probed.iter().all(|px| *px == Vec3::ZERO));
}

/// The CPU batch (library previews, the compare window's Traced picture, the cards of
/// Design Paths) is lit about its own camera: under the Grading tray and in the Contrast view
/// the axis is `(cos p sin y, sin p, cos p cos y)`; under the Light Tent and with a map it is
/// `+Y`, and the map keeps the scene's own yaw. The pixels are those of that lighting written
/// out here and not those of the lighting fixed to the stone. Fails when the batch does not
/// turn the light or takes the scene's pose for the camera.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    use pleochroma::{
        optics::raytracer::LightingPreset,
        renderer::env_map::{EnvRotation, EnvironmentMap},
    };
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let (yaw, pitch) = (1.1_f32, std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians());
    assert!(
        (yaw - scene.yaw).abs() > 0.1,
        "test premise: not the scene's own pose"
    );
    let camera = Camera::new(yaw, pitch, scene.distance, DEFAULT_FOV_DEG).expect("a valid pose");
    let eye = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    );
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        scene.lighting_preset = preset;
        let axis = batch_lighting(&scene, &camera).sky_axis();
        assert!(
            (axis - eye).length() < 1e-6,
            "{preset:?}: {axis} against {eye}"
        );

        let fixed = scene.environment_at(scene.yaw);
        let turned = fixed.for_viewer(-eye);
        let material = scene.traced_material();
        let prepared = PreparedMaterial::try_new(&material).expect("Diamond prepares");
        let under = |environment| {
            let mut accum = vec![Vec3::ZERO; 64];
            let _ = render_prepared_batch(
                (8, 8),
                (4, 0),
                &camera,
                (&scene, &prepared),
                &mut accum,
                (1, RowPlan::ALL, &|| false),
                environment,
            );
            accum
        };
        let mut drawn = vec![Vec3::ZERO; 64];
        render_batch(8, 8, 4, 0, &camera, &scene, &mut drawn).expect("Diamond prepares");
        let expected = under(turned);
        let difference = drawn
            .iter()
            .zip(&expected)
            .map(|(a, b)| (*a - *b).abs().max_element())
            .fold(0.0_f32, f32::max);
        assert!(difference < 1e-3, "{preset:?}: {difference}");
        assert_ne!(
            drawn,
            under(fixed),
            "{preset:?}: control, the fixed light differs"
        );
    }

    scene.lighting_preset = LightingPreset::LightTent;
    assert_eq!(batch_lighting(&scene, &camera).sky_axis(), Vec3::Y);

    scene.lighting_preset = LightingPreset::IsoHemisphere;
    scene.env_map = Some(std::sync::Arc::new(EnvironmentMap::uniform(
        2,
        2,
        [1.0, 1.0, 1.0],
    )));
    scene.hdr_orientation.yaw = 0.7;
    scene.hdr_orientation.follows_camera = true;
    let hdr = batch_lighting(&scene, &camera);
    assert_eq!(hdr.sky_axis(), Vec3::Y);
    assert_eq!(hdr.hdr_rotation(), EnvRotation::from_yaw(0.7 + scene.yaw));
}

#[test]
fn a_balanced_batch_blends_and_a_lopsided_one_takes_the_measurement() {
    // Both engines took about as long: the 0.7 / 0.3 blend.
    let blended = next_split(0.9, 0.8, (1.0, 1.2));
    assert!((blended - 0.87).abs() < 1e-12, "{blended}");
    // The CPU took six times as long as the GPU: the measurement replaces the split.
    let cpu_slow = next_split(0.87, 0.977, (1.3, 7.8));
    assert!((cpu_slow - 0.977).abs() < 1e-12, "{cpu_slow}");
    // The same when the GPU share is the slow one.
    let gpu_slow = next_split(0.99, 0.6, (5.0, 1.0));
    assert!((gpu_slow - 0.6).abs() < 1e-12, "{gpu_slow}");
    // Exactly at the ratio it still blends, and the result stays a fraction.
    let at_ratio = next_split(0.5, 1.0, (1.0, HYBRID_REBALANCE_RATIO));
    assert!((at_ratio - 0.65).abs() < 1e-12, "{at_ratio}");
    let clamped = next_split(1.0, 1.5, (1.0, 1.0));
    assert!((clamped - 1.0).abs() < 1e-12, "{clamped}");
}
