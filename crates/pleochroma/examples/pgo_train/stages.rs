//! The training stages `main` runs in order, plus the row/frame tracer they share.
//!
//! Every stage takes the `PGO_SCALE` factor (see the example's module docs) and returns a
//! checksum so the optimiser cannot discard the work.

use crate::stages_extra::{TRAINING_N_D, procedural_hdr_map};
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        girdle_facet_finishes, meet_solver, stone_metrics,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, Estimator, FacetFinish, LightingPreset, build_plane_soa,
            set_default_estimator, surface::SurfaceScene,
        },
    },
    renderer::{
        adaptive::{AdaptiveSettings, NoiseMetric},
        cpu_frame::{
            render_adaptive_surface, scatter_interleaved, trace_pixels_interleaved_surface,
        },
        denoise::{AtrousDenoiser, AtrousParams, GBuffers},
        frame_scene::FrameScene,
        guide_pass::generate_guide_buffers_geom_with_index,
        tonemap::tonemap_to_rgba,
    },
    simd::PlanesSoA32,
};
use pleochroma_vault::test_designs;
use std::time::Instant;

/// Scales `base` by `scale`, rounding to the nearest integer and never going below
/// `min` -- every stage's frame sizes/iteration counts stay at least `min` so a tiny
/// `PGO_SCALE` still exercises the real code path, not a degenerate zero-sized one.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "scale is a small positive PGO_SCALE factor; the rounded product is far below u32::MAX and saturating is fine"
)]
pub fn scaled(base: u32, scale: f32, min: u32) -> u32 {
    ((base as f32 * scale).round() as u32).max(min)
}

/// One frame's inputs, bundled so the row tracer takes one argument.
///
/// `plane_soa` is built once per cut and shared by every frame traced against those
/// `planes`, so the training run does not rebuild it per sample.
pub struct TraceJob<'a> {
    pub camera: &'a Camera,
    pub planes: &'a [GpuFacetPlane],
    pub plane_soa: &'a PlanesSoA32,
    pub finishes: &'a [FacetFinish],
    pub material: &'a GemMaterial,
    /// The environment sampled on a ray miss: the analytic studio rig
    /// (`LightingPreset::studio`) or an HDR map (`EnvironmentSource::HdrMap`).
    pub lighting: EnvironmentSource<'a>,
    pub width: u32,
    pub height: u32,
    pub spp: u32,
    pub max_bounces: u32,
}

/// The [`FrameScene`] the apps build for `job`.
pub const fn frame_scene<'a>(job: &TraceJob<'a>) -> FrameScene<'a> {
    FrameScene {
        camera: job.camera,
        width: job.width,
        height: job.height,
        planes: job.planes,
        facet_finishes: job.finishes,
        material: job.material,
        max_bounces: job.max_bounces,
        environment: job.lighting,
    }
}

/// Traces every pixel of the frame through the production frame loop
/// (`cpu_frame::trace_pixels_interleaved_surface`), one interleaved partition per thread.
///
/// The frame uses the process default estimator: the apps' exit collection while `main`'s
/// default stands, `Branching` inside [`train_branching_fallback`]. Returns the summed
/// radiance per pixel.
fn trace_frame(job: &TraceJob<'_>) -> Vec<Vec3> {
    trace_frame_with(job, &[], SurfaceScene::IDEAL)
}

/// [`trace_frame`] for a stone with `tools` (concave tiers) and a `surface` (ground or rough
/// facets, abraded edges), the extras the apps hand the frame loop.
pub fn trace_frame_with(
    job: &TraceJob<'_>,
    tools: &[ToolPrimitive],
    surface: SurfaceScene<'_>,
) -> Vec<Vec3> {
    let threads = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let stride = u32::try_from(threads).unwrap_or(u32::MAX);
    let scene = frame_scene(job);
    let partitions: Vec<(u32, Vec<Vec3>)> = std::thread::scope(|s| {
        let scene = &scene;
        #[expect(
            clippy::needless_collect,
            reason = "all threads must be started before the first join"
        )]
        let handles: Vec<_> = (0..stride)
            .map(|first_pixel| {
                s.spawn(move || {
                    let sums = trace_pixels_interleaved_surface(
                        scene,
                        (tools, Fluorescence::none(), surface),
                        job.plane_soa,
                        first_pixel,
                        stride,
                        0,
                        job.spp,
                    );
                    (first_pixel, sums)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("trace thread panicked"))
            .collect()
    });
    let mut accum = vec![Vec3::ZERO; (job.width as usize) * (job.height as usize)];
    for (first_pixel, sums) in &partitions {
        scatter_interleaved(&mut accum, *first_pixel, stride, sums);
    }
    accum
}

/// `material` with the render's stone-size rule applied for "no size set". All training
/// materials are `ModelUnit`, so no planes are read.
pub fn sized_for_training(material: GemMaterial) -> GemMaterial {
    pleochroma::render_setup::material_for_stone(material, 0.0, &[])
}

/// Every built-in material the tracer is trained against: all three optical characters,
/// dispersive and near-non-dispersive, clean and inclusion-scattering. `bool` marks a
/// frosted girdle finish.
///
/// Each material goes through the render's size rule (`material_for_stone`), so coloured
/// `ModelUnit` built-ins are traced at the absorption the app renders.
fn training_materials() -> Vec<(&'static str, GemMaterial, bool)> {
    let by_name =
        |name: &str| sized_for_training(GemMaterial::by_name(name).expect("built-in material"));
    vec![
        // Isotropic (cubic): Diamond and Cubic Zirconia take the isotropic Fresnel path in
        // `optics::raytracer::transport`, with no birefringent mode coupling.
        ("Diamond", sized_for_training(GemMaterial::diamond()), false),
        ("Cubic Zirconia", by_name("Cubic Zirconia"), false),
        // Uniaxial +/-: Zircon (positive) and Sapphire/Ruby/Tourmaline (negative) take the
        // anisotropic o<->e re-coupling path.
        ("Zircon", by_name("Zircon"), true),
        ("Tourmaline", by_name("Tourmaline"), false),
        ("Ruby", by_name("Ruby").with_edge_rounding(0.01), false),
        (
            "Sapphire+inclusions",
            by_name("Sapphire").with_scattering_amount(0.4),
            true,
        ),
        // Biaxial +: Alexandrite and Topaz exercise `BiaxialIndicatrix`'s eigenpolarization
        // and the mode-A<->mode-B re-coupling of the internal-reflection dispatch.
        ("Alexandrite", by_name("Alexandrite"), false),
        ("Topaz", by_name("Topaz"), false),
    ]
}

/// Stage `tracer`: the spectral path tracer over two cuts, every training material and two
/// lighting presets, each frame denoised and tonemapped. Returns a checksum of both the
/// linear-HDR and the 8-bit output.
pub fn train_tracer(scale: f32) -> f32 {
    let width = scaled(256, scale, 16);
    let height = scaled(192, scale, 12);
    let spp = std::env::var("PLEOCHROMA_SAMPLES")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or_else(|| scaled(16, scale, 1))
        .max(1);
    let max_bounces = scaled(24, scale.max(0.5), 4);

    let cuts = [
        (
            "round brilliant",
            StandardGemCuts::standard_round_brilliant(),
        ),
        ("emerald", StandardGemCuts::emerald_cut()),
    ];
    let materials = training_materials();
    let presets = [LightingPreset::RingLights, LightingPreset::Incandescent];
    let mut denoiser = AtrousDenoiser::new();
    let mut filtered = Vec::new();
    let mut checksum = 0.0f32;
    for (cut_name, planes) in &cuts {
        // Built once per cut, since `planes` is fixed for every frame below. See `TraceJob`.
        let plane_soa = build_plane_soa(planes);
        let girdle = girdle_facet_finishes(planes);
        for (name, material, frosted) in &materials {
            let finishes: &[FacetFinish] = if *frosted { &girdle } else { &[] };
            for (i, preset) in presets.iter().enumerate() {
                let pose = i as f32;
                let camera =
                    Camera::new(pose.mul_add(0.3, 0.6), pose.mul_add(-0.2, 0.45), 2.4, 42.0);
                let job = TraceJob {
                    camera: &camera,
                    planes,
                    plane_soa: &plane_soa,
                    finishes,
                    material,
                    lighting: preset.studio(1.0, 0.85, 0.95),
                    width,
                    height,
                    spp,
                    max_bounces,
                };
                let t0 = Instant::now();
                let accum = trace_frame(&job);
                let avg: Vec<Vec3> = accum.iter().map(|v| *v / spp as f32).collect();
                // The guide prepass the apps run; every second preset denoises with its path
                // signature (the `frame_denoise` path), the other keeps the signature-less
                // early-return branch covered.
                let guides = generate_guide_buffers_geom_with_index(
                    width,
                    height,
                    &camera,
                    StoneGeometry::planes_only(planes),
                    TRAINING_N_D,
                );
                let g = GBuffers {
                    color: &avg,
                    depth: &guides.depth,
                    normal: &guides.normal,
                    facet_id: &guides.facet_id,
                    path_sig: (i == 1).then_some(guides.path_sig.as_slice()),
                    width: width as usize,
                    height: height as usize,
                    spp,
                };
                denoiser.denoise_into(&g, &AtrousParams::default(), &mut filtered);
                // The linear-HDR float buffer -- what a remote worker would send over
                // the wire and what a float/EXR export would encode -- summed BEFORE
                // the 8-bit tonemap below touches it.
                let hdr_sum: f32 = filtered.iter().map(|v| v.x + v.y + v.z).sum();
                let rgba = tonemap_to_rgba(&filtered, 1.0);
                let srgb_sum: f32 = rgba.iter().map(|&b| f32::from(b)).sum();
                checksum = srgb_sum.mul_add(1e-6, hdr_sum.mul_add(1e-6, checksum));
                println!(
                    "  tracer: {cut_name} / {name} / {preset:?}: {:.2?}",
                    t0.elapsed()
                );
            }
        }
    }
    checksum
}

/// Lighting-model coverage: every [`LightingPreset::ALL`] entry, covering all six
/// `LightingModel`s (Studio, `IsoHemisphere`, `LightTent`, `DaylightDome`, `Aset` and
/// `DaylightSun`), plus one synthetic HDR map through [`EnvironmentSource::HdrMap`].
///
/// These are the two branches of the tracer's ray-miss lookup. An HDR map and the Daylight + Sun
/// rig turn next-event estimation on, so those frames run the branching fallback inside the
/// production loop. [`train_tracer`] visits only `RingLights` and `Incandescent`, chosen for
/// material coverage. Uses one diamond round brilliant with no finishes, at a smaller frame
/// size.
pub fn train_lighting(scale: f32) -> f32 {
    let width = scaled(160, scale, 16);
    let height = scaled(120, scale, 12);
    let spp = scaled(8, scale, 1);
    let max_bounces = scaled(16, scale.max(0.5), 4);

    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
    let mut checksum = 0.0f32;
    for preset in LightingPreset::ALL {
        let t0 = Instant::now();
        let job = TraceJob {
            camera: &camera,
            planes: &planes,
            plane_soa: &plane_soa,
            finishes: &[],
            material: &material,
            lighting: preset.studio(1.0, 0.85, 0.95),
            width,
            height,
            spp,
            max_bounces,
        };
        checksum = trace_frame(&job)
            .iter()
            .map(|v| v.x + v.y + v.z)
            .sum::<f32>()
            .mul_add(1e-6, checksum);
        println!("  lighting: {preset:?}: {:.2?}", t0.elapsed());
    }

    // A procedural 1024x512 HDR panorama (sun, softboxes, sky; see
    // `stages_extra::procedural_hdr_map`), so the importance sampler sees a realistic CDF.
    let t0 = Instant::now();
    let env_map = procedural_hdr_map(1024, 512);
    let job = TraceJob {
        camera: &camera,
        planes: &planes,
        plane_soa: &plane_soa,
        finishes: &[],
        material: &material,
        lighting: EnvironmentSource::hdr(&env_map),
        width,
        height,
        spp,
        max_bounces,
    };
    checksum = trace_frame(&job)
        .iter()
        .map(|v| v.x + v.y + v.z)
        .sum::<f32>()
        .mul_add(1e-6, checksum);
    println!("  lighting: synthetic HDR map: {:.2?}", t0.elapsed());

    checksum
}

/// Stage `branching`: one frame per training material through the `Branching` estimator.
///
/// The apps run exit collection by default, but a frame with tools, fluorescence, a ground or
/// rough facet, Tray Reflection or next-event estimation falls back to `Branching`, and a path
/// cache or beam run uses it by choice. The process default is switched for this stage and set
/// back to [`Estimator::APP_DEFAULT`] when it ends.
pub fn train_branching_fallback(scale: f32) -> f32 {
    let width = scaled(128, scale, 16);
    let height = scaled(96, scale, 12);
    let spp = scaled(8, scale, 1);
    let max_bounces = scaled(24, scale.max(0.5), 4);

    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let girdle = girdle_facet_finishes(&planes);
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
    let mut checksum = 0.0f32;
    set_default_estimator(Estimator::Branching);
    for (name, material, frosted) in &training_materials() {
        let finishes: &[FacetFinish] = if *frosted { &girdle } else { &[] };
        let t0 = Instant::now();
        let job = TraceJob {
            camera: &camera,
            planes: &planes,
            plane_soa: &plane_soa,
            finishes,
            material,
            lighting: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            width,
            height,
            spp,
            max_bounces,
        };
        checksum = trace_frame(&job)
            .iter()
            .map(|v| v.x + v.y + v.z)
            .sum::<f32>()
            .mul_add(1e-6, checksum);
        println!("  branching: {name}: {:.2?}", t0.elapsed());
    }
    set_default_estimator(Estimator::APP_DEFAULT);
    checksum
}

/// Stage `adaptive`: the adaptive CPU render the apps run (`render_adaptive_surface`) over a
/// diamond round brilliant under the studio rig, with the app's exit collection.
pub fn train_adaptive(scale: f32) -> f32 {
    let width = scaled(160, scale, 16);
    let height = scaled(120, scale, 16);
    let max_spp = scaled(48, scale, 4).max(4);
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = GemMaterial::diamond();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: scaled(24, scale.max(0.5), 4),
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    };
    let settings = AdaptiveSettings {
        target_noise: 0.02,
        metric: NoiseMetric::RelativeLstar,
        min_spp: 4,
        max_spp,
        pass_spp: 2,
        tile: 16,
    };
    let tools: &[ToolPrimitive] = &[];
    let t0 = Instant::now();
    let image = render_adaptive_surface(
        &scene,
        (tools, Fluorescence::none(), SurfaceScene::IDEAL),
        &plane_soa,
        &settings,
        0,
        1.0,
    )
    .expect("the training adaptive settings are valid");
    println!(
        "  adaptive: {width}x{height}, {} samples: {:.2?}",
        image.samples_traced,
        t0.elapsed()
    );
    image.pixels.iter().map(|v| v.x + v.y + v.z).sum::<f32>() * 1e-6
}

/// The made-up training schedules "Train B" and "Train C"; "Train A" (published) comes from
/// the design library, see [`schedules`].
const SCHEDULES: [&str; 2] = [
    "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\nH Train B\n\
     a -43.000000 0.70000000 96 n P1 12 24 36 48 60 72 84\n\
     a -41.000000 0.68000000 6 n P2 18 30 42 54 66 78 90\n\
     a -90.000000 1.00000000 96 n G 12 24 36 48 60 72 84\n\
     a -90.000000 1.00000000 6 n G2 18 30 42 54 66 78 90\n\
     a 42.000000 0.72000000 96 n C1 12 24 36 48 60 72 84\n\
     a 27.000000 0.62000000 6 n C2 18 30 42 54 66 78 90\n\
     a 0.000000 0.40000000 n T\n",
    "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.62\nH Train C\n\
     a -45.000000 0.75000000 96 n 1 24 48 72\n\
     a -40.000000 0.70000000 12 n 2 36 60 84\n\
     a -90.000000 1.05000000 96 n G 24 48 72\n\
     a -90.000000 1.05000000 12 n G2 36 60 84\n\
     a 35.000000 0.70000000 96 n 3 24 48 72\n\
     a 20.000000 0.58000000 12 n 4 36 60 84\n\
     a 0.000000 0.42000000 n T\n",
];

/// The owner's own designs, compiled in: the training set when the design library has none of
/// [`LIBRARY_DESIGNS`] (release builds on GitHub's machines have no library).
const OWN_DESIGNS: [(&str, &str); 2] = [
    (
        "Pentalume Sapphire",
        include_str!("../../../pleochroma-cut-core/src/design/girdle_level/pentalume.asc"),
    ),
    (
        "Iris Sapphire",
        include_str!("../../../pleochroma-cut-core/src/design/girdle_level/iris.asc"),
    ),
];

/// Published designs trained alongside [`SCHEDULES`], read from the design library
/// (`pleochroma_vault::test_designs`): the CrackOtto-Step cost probe (205 facet-plane
/// instances, the heaviest design here) and the four designs that
/// `tests/optics_geometry_tests/asc_designs.rs` also uses.
const LIBRARY_DESIGNS: [(&str, test_designs::TestDesign); 5] = [
    ("CrackOtto-Step", test_designs::TestDesign::CrackOttoStep),
    (
        "Round Trichecker-12",
        test_designs::TestDesign::RoundTrichecker12,
    ),
    ("For Fun", test_designs::TestDesign::ForFun),
    ("Large Texas Star", test_designs::TestDesign::LargeTexasStar),
    (
        "Shah Replica (no names)",
        test_designs::TestDesign::ShahReplica,
    ),
];

/// The real designs to train on, and a line naming the set: the library designs that are
/// present, or the owner's own designs when the library has none of them.
fn real_designs() -> (&'static str, Vec<(&'static str, String)>) {
    let from_library: Vec<(&'static str, String)> = LIBRARY_DESIGNS
        .iter()
        .filter_map(|&(name, design)| test_designs::asc(design).map(|text| (name, text)))
        .collect();
    if from_library.is_empty() {
        let own = OWN_DESIGNS
            .iter()
            .map(|&(name, text)| (name, text.to_owned()))
            .collect();
        ("the owner's own designs (no library designs found)", own)
    } else {
        ("designs from the design library", from_library)
    }
}

/// Printed-proportion targets measured from the schedule's own recorded masts,
/// so the verified repair search has genuine figures to score against.
fn targets_from_recorded_masts(
    schedule: &pleochroma_formats::asc::AscSchedule,
    tiers: &[meet_solver::MeetTierInput],
) -> Option<stone_metrics::ExternalProportions> {
    let normals = meet_solver::tier_instance_normals(schedule.gear_teeth_abs(), tiers);
    let planes: Vec<(glam::DVec3, f64)> = normals
        .iter()
        .zip(&schedule.tiers)
        .flat_map(|(ns, t)| ns.iter().map(move |&n| (n, t.mast)))
        .collect();
    let m = stone_metrics::measure_solid(&planes)?;
    let w = m.width_axis;
    Some(stone_metrics::ExternalProportions {
        vol_w3: Some(m.volume / (w * w * w)),
        lw: Some(m.length_axis / w),
        cw: m.crown_height.map(|c| c / w),
        pw: m.pavilion_depth.map(|p| p / w),
        hw: Some(m.total_height / w),
    })
}

/// Stage `solver`: the meet-point solver (plain and verified) over the synthetic and the
/// real catalogue schedules, then the CAD-preview measurement and mesh pass. Returns a
/// checksum of the solved masts.
pub fn train_solver(scale: f32) -> f64 {
    let main_iters = scaled(60, scale, 4);
    let verified_iters = scaled(3, scale, 1);
    let mut checksum = 0.0f64;
    for (i, text) in schedules().iter().enumerate() {
        let schedule = pleochroma_formats::asc::parse_asc(text).expect("training schedule parses");
        let mut tiers = meet_solver::meet_tier_inputs_from_asc(&schedule);
        // Anchor the first three tiers on their recorded masts, as the validation harness's
        // Report A does.
        for j in [0usize, 1, 2] {
            tiers[j].constraint =
                meet_solver::MeetConstraint::ScaleReference(schedule.tiers[j].mast);
        }
        let t0 = Instant::now();
        for _ in 0..main_iters {
            let solved = meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &tiers);
            checksum += solved.iter().map(|s| s.mast).sum::<f64>();
        }
        if let Some(targets) = targets_from_recorded_masts(&schedule, &tiers) {
            for _ in 0..verified_iters {
                let (solved, report) = meet_solver::solve_meet_points_verified(
                    schedule.gear_teeth_abs(),
                    &tiers,
                    &targets,
                    &[],
                );
                checksum += solved.iter().map(|s| s.mast).sum::<f64>() + report.final_score;
            }
        }
        println!("  solver: schedule {i}: {:.2?}", t0.elapsed());
    }

    // Real designs get a few plain solves each, not `main_iters`: one plain CrackOtto-Step
    // solve takes well over a second. Then one verified solve and the CAD-preview pass.
    let real_iters = scaled(2, scale, 1);
    let (set_name, real_designs) = real_designs();
    println!("  solver: real-design training set: {set_name}");
    for (name, text) in &real_designs {
        let schedule =
            pleochroma_formats::asc::parse_asc(text).expect("real training schedule parses");
        let mut tiers = meet_solver::meet_tier_inputs_from_asc(&schedule);
        // Same anchoring as the synthetic schedules: pin the first three tiers to their
        // recorded masts. See `pleochroma::geometry::meet_solver`'s module docs.
        for j in 0..tiers.len().min(3) {
            tiers[j].constraint =
                meet_solver::MeetConstraint::ScaleReference(schedule.tiers[j].mast);
        }
        let t0 = Instant::now();
        let mut solved = meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &tiers);
        checksum += solved.iter().map(|s| s.mast).sum::<f64>();
        for _ in 1..real_iters {
            solved = meet_solver::solve_meet_points(schedule.gear_teeth_abs(), &tiers);
            checksum += solved.iter().map(|s| s.mast).sum::<f64>();
        }
        if let Some(targets) = targets_from_recorded_masts(&schedule, &tiers) {
            let (verified, report) = meet_solver::solve_meet_points_verified(
                schedule.gear_teeth_abs(),
                &tiers,
                &targets,
                &[],
            );
            checksum += verified.iter().map(|s| s.mast).sum::<f64>();
            // `final_score` is infinite when the search finds no measurable configuration. The
            // first-three-tiers anchor is a training heuristic, so this can happen. Guarded so
            // one design cannot poison the checksum.
            if report.final_score.is_finite() {
                checksum += report.final_score;
            }
            solved = verified;
        }
        measure_solved_preview(&schedule, &tiers, &solved, &mut checksum);
        println!("  solver: real design {name}: {:.2?}", t0.elapsed());
    }

    checksum
}

/// Rebuilds the CAD-preview solid from `solved`'s masts, not the recorded ones, via
/// [`stone_metrics::measure_solid`] and [`stone_metrics::build_solid_mesh`]. This is the
/// path `pleochroma-cut-core`'s `Design::solve` runs. This crate cannot depend on that
/// crate, so the path is reproduced here. A solve that does not close into a valid solid
/// adds nothing to `checksum` rather than panicking, since this stage profiles code paths
/// and does not assert correctness (unlike [`train_brep`]).
fn measure_solved_preview(
    schedule: &pleochroma_formats::asc::AscSchedule,
    tiers: &[meet_solver::MeetTierInput],
    solved: &[meet_solver::SolvedTier],
    checksum: &mut f64,
) {
    let normals = meet_solver::tier_instance_normals(schedule.gear_teeth_abs(), tiers);
    let planes: Vec<(DVec3, f64)> = normals
        .iter()
        .zip(solved)
        .flat_map(|(ns, s)| ns.iter().map(move |&n| (n, s.mast)))
        .collect();
    if let Some(metrics) = stone_metrics::measure_solid(&planes) {
        *checksum = (metrics.volume + metrics.vertex_count as f64).mul_add(1e-6, *checksum);
    }
    if let stone_metrics::SolidStatus::Closed(mesh) = stone_metrics::build_solid_mesh(&planes) {
        *checksum = ((mesh.positions.len() + mesh.indices.len()) as f64).mul_add(1e-7, *checksum);
    }
}

/// `.asc` writer round trip, plus B-Rep reconstruction from real cutting instructions.
///
/// The tracer never runs these paths, since it renders from resolved [`GpuFacetPlane`]s and not
/// from a raw schedule.
///
/// # Panics
///
/// If a training schedule fails to reconstruct into a valid solid or fails to
/// round-trip through the `.asc` writer -- both would mean this file's own fixture
/// data (or the reconstruction/writer code it exercises) regressed, either of which
/// this training run should surface loudly rather than silently skip.
pub fn train_brep() -> f64 {
    let mut checksum = 0.0f64;
    for (i, text) in schedules().iter().enumerate() {
        let t0 = Instant::now();
        let schedule = pleochroma_formats::asc::parse_asc(text).expect("training schedule parses");

        // Writer round trip: `to_asc_string` then `parse_asc` must keep the tier count.
        let written =
            pleochroma_formats::asc::to_asc_string(&schedule).expect("training schedule writes");
        let reparsed = pleochroma_formats::asc::parse_asc(&written).expect("written .asc reparses");
        assert_eq!(
            reparsed.tiers.len(),
            schedule.tiers.len(),
            "asc writer round trip must preserve tier count"
        );

        // B-Rep reconstruction from the schedule's recorded masts.
        let hull = StandardGemCuts::reconstruct_validated_brep_from_asc(&schedule)
            .expect("training schedule reconstructs into a valid solid");
        let area_sum: f32 = hull.facet_areas().iter().sum();
        checksum += f64::from(hull.volume().mul_add(1e-3, area_sum * 1e-4));

        println!("  brep: schedule {i}: {:.2?}", t0.elapsed());
    }
    checksum
}

/// Tilt-performance sweep.
///
/// The worker's `TILT_CURVES` request and the cut app's tilt panel both call
/// [`pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth`] once per
/// [`pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG`] entry.
pub fn train_tilt(scale: f32) -> f32 {
    use pleochroma::color::metrics::{PROFILE_AZIMUTHS_DEG, evaluate_full_axis_profile_at_azimuth};

    // At very small scale, still cover at least one full axis rather than none.
    let axis_total = u32::try_from(PROFILE_AZIMUTHS_DEG.len()).expect("the azimuth count fits u32");
    let axis_count = scaled(axis_total, scale, 1).min(axis_total) as usize;

    let planes = StandardGemCuts::standard_round_brilliant();
    let materials = [
        ("Diamond", GemMaterial::diamond()),
        (
            "Alexandrite",
            sized_for_training(GemMaterial::by_name("Alexandrite").expect("built-in material")),
        ),
    ];
    let mut checksum = 0.0f32;
    for (name, material) in &materials {
        let t0 = Instant::now();
        for &azimuth_deg in &PROFILE_AZIMUTHS_DEG[..axis_count] {
            let (brilliance, extinction, windowing) = evaluate_full_axis_profile_at_azimuth(
                &planes,
                material,
                azimuth_deg,
                LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            );
            checksum = windowing.iter().sum::<f32>().mul_add(
                1e-4,
                extinction
                    .iter()
                    .sum::<f32>()
                    .mul_add(1e-4, brilliance.iter().sum::<f32>().mul_add(1e-4, checksum)),
            );
        }
        println!(
            "  tilt: {name} ({axis_count} axis/axes): {:.2?}",
            t0.elapsed()
        );
    }
    checksum
}

/// CPU-side GPU chunk orchestration, trained as one stage.
///
/// It covers `renderer::gpu::hybrid::{HybridSplit::calibrated,
/// render_hybrid}`, the dispatch and readback loop the cut and worker apps use for
/// progressive and export rendering. Built only with `--features gpu`. Returns `0.0` when no
/// adapter is present. `PGO_TRAIN_SKIP_GPU=1` skips it, to keep GPU dispatch code out of a
/// CPU-only profile. The WGSL compute shader is not trained, since LLVM PGO cannot see it.
#[cfg(feature = "gpu")]
pub fn train_gpu(scale: f32) -> f32 {
    use pleochroma::renderer::gpu::{
        GpuFrameRenderer, GpuFrameScene,
        hybrid::{HybridSplit, render_hybrid},
    };

    if std::env::var("PGO_TRAIN_SKIP_GPU").as_deref() == Ok("1") {
        println!("  gpu: skipped (PGO_TRAIN_SKIP_GPU=1)");
        return 0.0;
    }

    let mut renderer = match GpuFrameRenderer::new() {
        Ok(r) => r,
        Err(e) => {
            println!("  gpu: skipped, no adapter available ({e})");
            return 0.0;
        }
    };
    println!("  gpu: adapter = {}", renderer.adapter_label());

    let width = scaled(160, scale, 16);
    let height = scaled(120, scale, 12);
    let total_spp = scaled(32, scale, 4);
    let warmup_spp = scaled(8, scale, 2);
    let max_bounces = scaled(16, scale.max(0.5), 4);

    let camera = Camera::new(0.6, 0.45, 2.4, 42.0);
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment,
    };

    let t0 = Instant::now();
    let split = HybridSplit::calibrated(&mut renderer, &scene, total_spp, warmup_spp)
        .expect("gpu-supported material calibrates cleanly");
    let mut accum = vec![Vec3::ZERO; (width * height) as usize];
    let stats = render_hybrid(&mut renderer, &scene, split, &mut accum)
        .expect("hybrid render succeeds against a real adapter");
    println!(
        "  gpu: {width}x{height} spp={total_spp} (gpu={}, cpu={}): {:.2?}",
        stats.gpu_samples,
        stats.cpu_samples,
        t0.elapsed()
    );
    accum.iter().map(|v| v.x + v.y + v.z).sum::<f32>() * 1e-6
}

/// The training schedules: "Train A" (when the design library has it, see [`train_a`]) followed
/// by the made-up [`SCHEDULES`].
fn schedules() -> Vec<String> {
    train_a()
        .into_iter()
        .chain(SCHEDULES.iter().copied().map(String::from))
        .collect()
}

/// The "Train A" design: the five tiers of PC 45.149 Round Trichecker-12 (Fred W. Van Sant,
/// facetdiagrams.org), read from the design library, under its own header and with a table
/// tier added. `None` without the library (see `pleochroma_vault::test_designs`).
fn train_a() -> Option<String> {
    use pleochroma_vault::test_designs::{self, TestDesign};
    let text = test_designs::asc(TestDesign::RoundTrichecker12)?;
    let tiers = test_designs::pick_lines(
        &text,
        &[
            "a -41.000000",
            "a -90.000000",
            "a 29.730000",
            "a 25.000000",
            "a 10.000000",
        ],
    )?;
    Some(format!(
        "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Train A\n{tiers}a 0.000000 0.44000000 n T\n"
    ))
}
