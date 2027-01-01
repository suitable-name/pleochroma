//! Compact stages for the app paths the other stages leave cold.
//!
//! Each stage runs one to three small scenes (`96x72` pixels at 8 samples at `PGO_SCALE=1`, which
//! is `55,296` samples a scene; the `image` stage takes 4 samples a pixel), far fewer samples
//! than the `tracer` stage traces, so the profile sees the path while the training time grows
//! little. Every stage calls the entry point the
//! applications call for that path:
//!
//! - `ray`: the Ray-Traced engine (`renderer::whitted`), polished and with a frosted girdle.
//! - `path_cache`: the path cache (`PathCacheFrame`) built and shaded through
//!   `trace_pixels_interleaved_surface_cached`.
//! - `zoned`: zoned absorption (the built-in Ametrine).
//! - `inclusions`: oriented inclusions (silk, random needles) and the Bragg domains of
//!   labradorite.
//! - `tools`: concave tools (a ball and a cylinder subtracted from the stone).
//! - `ground`: ground and rough-polished facets with abraded edges.
//! - `nee`: next-event estimation in a scattering stone, under the sun rig and an HDR map.
//! - `tables`: the optics tables switched on.
//! - `image`: `evaluate_optical_image_threaded`, the analytical overlay, with fire and
//!   scintillation.
//!
//! Fluorescence is not trained: it is not a shipped default path. The GPU stage in `stages.rs`
//! is unchanged: it renders one scene through the hybrid split, and a second scene would only
//! repeat the dispatch code it already covers.

use crate::{
    stages::{TraceJob, frame_scene, scaled, sized_for_training, trace_frame_with},
    stages_extra::procedural_hdr_map,
};
use glam::Vec3;
use pleochroma::{
    color::metrics::{OpticalImageRequest, evaluate_optical_image_threaded},
    geometry::{
        GpuFacetPlane,
        cuts::StandardGemCuts,
        girdle_facet_finishes,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        fluorescence::Fluorescence,
        inclusions::{
            bragg::StructureSpec,
            spec::{DEFAULT_DENSITY, InclusionSpec},
        },
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, LightingPreset, build_plane_soa,
            surface::{EdgeAbrasion, FacetSurface, SurfaceScene},
        },
        tables::{OpticsTables, default_optics_tables, set_default_optics_tables},
    },
    renderer::{
        cpu_frame::trace_pixels_interleaved_surface_cached,
        engine::RayOptions,
        frame_scene::StoneExtras,
        path_cache::{CacheOptions, PathCacheFrame},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
    simd::PlanesSoA32,
};
use std::{
    fmt::Display,
    sync::atomic::{AtomicU32, Ordering},
    time::Instant,
};

/// How many scenes of these stages the engine refused. A refused scene leaves its
/// path cold in the profile, so `main` fails the run when this is not zero instead of letting the
/// instrumented build ship untrained.
static SKIPPED_SCENES: AtomicU32 = AtomicU32::new(0);

/// Prints that `stage` refused a scene for `reason` and counts it.
fn skip(stage: &str, reason: impl Display) {
    println!("  {stage}: SKIPPED ({reason})");
    SKIPPED_SCENES.fetch_add(1, Ordering::Relaxed);
}

/// The number of scenes the stages above refused so far.
pub fn skipped_scenes() -> u32 {
    SKIPPED_SCENES.load(Ordering::Relaxed)
}

/// What every compact scene shares: the round brilliant, its plane arena, the camera and the
/// frame size.
struct Rig {
    planes: Vec<GpuFacetPlane>,
    soa: PlanesSoA32,
    camera: Camera,
    width: u32,
    height: u32,
    spp: u32,
    max_bounces: u32,
}

impl Rig {
    fn new(scale: f32) -> Self {
        let planes = StandardGemCuts::standard_round_brilliant();
        let soa = build_plane_soa(&planes);
        Self {
            planes,
            soa,
            camera: Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera"),
            width: scaled(96, scale, 16),
            height: scaled(72, scale, 12),
            spp: scaled(8, scale, 1),
            max_bounces: scaled(16, scale.max(0.5), 4),
        }
    }

    /// The frame of `material` under `lighting`, with the given facet `finishes`.
    fn job<'a>(
        &'a self,
        material: &'a GemMaterial,
        finishes: &'a [FacetFinish],
        lighting: EnvironmentSource<'a>,
    ) -> TraceJob<'a> {
        TraceJob {
            camera: &self.camera,
            planes: &self.planes,
            plane_soa: &self.soa,
            finishes,
            material,
            lighting,
            width: self.width,
            height: self.height,
            spp: self.spp,
            max_bounces: self.max_bounces,
        }
    }
}

/// The studio rig every compact scene is lit with unless it names another.
const fn rig_lighting() -> EnvironmentSource<'static> {
    LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
}

/// A built-in material through the render's stone-size rule.
fn built_in(name: &str) -> GemMaterial {
    sized_for_training(GemMaterial::by_name(name).expect("built-in material"))
}

/// The summed radiance of every pixel of `radiance`, scaled into a checksum term.
fn radiance_sum(radiance: &[Vec3]) -> f32 {
    radiance.iter().map(|v| v.x + v.y + v.z).sum::<f32>() * 1e-6
}

/// Stage `ray`: the Ray-Traced engine (`WhittedPrep`, `whitted_pixels_interleaved_geom`) over a
/// polished diamond and a ruby with a frosted girdle, with the default `RayOptions` (8 taps, fire).
pub fn train_ray(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let girdle = girdle_facet_finishes(&rig.planes);
    let materials = [
        ("Diamond", sized_for_training(GemMaterial::diamond()), false),
        ("Ruby, frosted girdle", built_in("Ruby"), true),
    ];
    let mut checksum = 0.0f32;
    for (name, material, frosted) in &materials {
        let finishes: &[FacetFinish] = if *frosted { &girdle } else { &[] };
        let t0 = Instant::now();
        let job = rig.job(material, finishes, rig_lighting());
        let scene = frame_scene(&job);
        match WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default()) {
            Ok(prep) => {
                let sums = whitted_pixels_interleaved_geom(
                    &scene,
                    &[],
                    &rig.soa,
                    &prep,
                    0,
                    1,
                    pleochroma::renderer::frame_scene::SampleRange::new(0, u32::from(prep.taps)),
                );
                checksum += radiance_sum(&sums);
            }
            Err(reason) => skip(&format!("ray: {name}"), reason),
        }
        println!("  ray: {name}: {:.2?}", t0.elapsed());
    }
    checksum
}

/// Stage `path_cache`: a path cache of a polished ruby built tile by tile and shaded through
/// `trace_pixels_interleaved_surface_cached`, as the export worker's live and fixed-sample passes
/// do.
pub fn train_path_cache(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let material = built_in("Ruby");
    let job = rig.job(&material, &[], rig_lighting());
    let scene = frame_scene(&job);
    let extras = StoneExtras {
        tools: &[],
        fluorescence: Fluorescence::none(),
        surface: SurfaceScene::IDEAL,
    };
    let t0 = Instant::now();
    let frame = match PathCacheFrame::new(&scene, &rig.soa, extras, CacheOptions::default()) {
        Ok(frame) => frame,
        Err(off) => {
            skip("path_cache", off.message());
            return 0.0;
        }
    };
    let sums = match trace_pixels_interleaved_surface_cached(
        &scene,
        extras,
        &rig.soa,
        pleochroma::renderer::frame_scene::PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        pleochroma::renderer::frame_scene::SampleRange::new(0, rig.spp),
        Some(&frame),
    ) {
        Ok(sums) => sums,
        Err(error) => {
            skip("path_cache", error.message());
            return 0.0;
        }
    };
    println!(
        "  path_cache: {}x{} spp={}, {} of {} tiles, {} bytes: {:.2?}",
        rig.width,
        rig.height,
        rig.spp,
        frame.built_tiles(),
        frame.tile_count(),
        frame.built_bytes(),
        t0.elapsed()
    );
    radiance_sum(&sums)
}

/// Stage `zoned`: zoned absorption, the built-in Ametrine (amethyst and citrine zones with one
/// boundary).
pub fn train_zoned(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let material = built_in("Ametrine");
    let t0 = Instant::now();
    let job = rig.job(&material, &[], rig_lighting());
    let checksum = radiance_sum(&trace_frame_with(&job, &[], SurfaceScene::IDEAL));
    println!("  zoned: Ametrine: {:.2?}", t0.elapsed());
    checksum
}

/// Stage `inclusions`: oriented inclusions (a sapphire with fine silk, a quartz with random
/// needles) and the Bragg domains of labradorite, each resolved through the catalogue the apps use.
pub fn train_inclusions(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let silk = |preset: &str| InclusionSpec {
        preset: preset.to_owned(),
        density: DEFAULT_DENSITY,
        turn_deg: None,
        sheen: None,
        color: None,
    };
    let labradorite = built_in("Labradorite");
    let flash = StructureSpec::default_for(&labradorite.name)
        .expect("labradorite has a play-of-color structure");
    let materials = [
        (
            "Sapphire, fine silk",
            built_in("Sapphire").with_inclusion_spec(&silk("Fine Silk"), None),
        ),
        (
            "Quartz, rutilated",
            built_in("Quartz").with_inclusion_spec(&silk("Rutilated"), None),
        ),
        (
            "Labradorite, Bragg domains",
            labradorite.with_structure_spec(&flash),
        ),
    ];
    let mut checksum = 0.0f32;
    for (name, material) in &materials {
        let t0 = Instant::now();
        let job = rig.job(material, &[], rig_lighting());
        checksum += radiance_sum(&trace_frame_with(&job, &[], SurfaceScene::IDEAL));
        println!("  inclusions: {name}: {:.2?}", t0.elapsed());
    }
    checksum
}

/// Stage `tools`: concave tools, a ball and a cylinder subtracted from a diamond round brilliant.
pub fn train_tools(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let material = sized_for_training(GemMaterial::diamond());
    let tools = [
        ToolPrimitive::ball(Vec3::new(0.62, 0.30, 0.0), 0.3),
        ToolPrimitive::cylinder(Vec3::new(-0.6, -0.2, 0.0), Vec3::Z, 0.2, 0.5),
    ];
    let t0 = Instant::now();
    let job = rig.job(&material, &[], rig_lighting());
    let checksum = radiance_sum(&trace_frame_with(&job, &tools, SurfaceScene::IDEAL));
    println!("  tools: ball and cylinder: {:.2?}", t0.elapsed());
    checksum
}

/// Stage `ground`: a ground girdle, rough-polished crown and pavilion facets and abraded edges on
/// a ruby (`SurfaceScene`, the surface the apps hand the frame loop).
pub fn train_ground(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let material = built_in("Ruby");
    let surfaces: Vec<FacetSurface> = girdle_facet_finishes(&rig.planes)
        .iter()
        .map(|finish| {
            if matches!(finish, FacetFinish::Frosted) {
                FacetSurface::ground(0.25, 1.0)
            } else {
                FacetSurface::polished(3.0, 1.5)
            }
        })
        .collect();
    let surface = SurfaceScene {
        facet_surfaces: &surfaces,
        edge: EdgeAbrasion {
            width: 0.02,
            alpha: 0.2,
            halo_rq_nm: 4.0,
        },
        ..SurfaceScene::IDEAL
    };
    let t0 = Instant::now();
    let job = rig.job(&material, &[], rig_lighting());
    let checksum = radiance_sum(&trace_frame_with(&job, &[], surface));
    println!(
        "  ground: ground girdle, rough polish, edges: {:.2?}",
        t0.elapsed()
    );
    checksum
}

/// Stage `nee`: next-event estimation inside a scattering stone, a sapphire with haze
/// under the Daylight + Sun rig and under an HDR map (the two lightings that turn it on).
pub fn train_nee_scatter(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let material = built_in("Sapphire").with_scattering_amount(0.4);
    let env_map = procedural_hdr_map(256, 128);
    let lightings = [
        (
            "Daylight Sun",
            LightingPreset::DaylightSun.studio(1.0, 0.85, 0.95),
        ),
        ("HDR map", EnvironmentSource::hdr(&env_map)),
    ];
    let mut checksum = 0.0f32;
    for (name, lighting) in lightings {
        let t0 = Instant::now();
        let job = rig.job(&material, &[], lighting);
        checksum += radiance_sum(&trace_frame_with(&job, &[], SurfaceScene::IDEAL));
        println!("  nee: {name}: {:.2?}", t0.elapsed());
    }
    checksum
}

/// Stage `tables`: the optics tables switched on (`set_default_optics_tables`), over a diamond and
/// a ruby. The process default is set back when the stage ends.
pub fn train_tables(scale: f32) -> f32 {
    let rig = Rig::new(scale);
    let materials = [
        ("Diamond", sized_for_training(GemMaterial::diamond())),
        ("Ruby", built_in("Ruby")),
    ];
    let previous = default_optics_tables();
    set_default_optics_tables(OpticsTables::On);
    let mut checksum = 0.0f32;
    for (name, material) in &materials {
        let t0 = Instant::now();
        let job = rig.job(material, &[], rig_lighting());
        checksum += radiance_sum(&trace_frame_with(&job, &[], SurfaceScene::IDEAL));
        println!("  tables: {name}: {:.2?}", t0.elapsed());
    }
    set_default_optics_tables(previous);
    checksum
}

/// Stage `image`: the analytical overlay (`evaluate_optical_image_threaded`) of an
/// alexandrite with fire and the scintillation term, as the overlay worker runs it.
pub fn train_optical_image(scale: f32) -> f32 {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.6, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = built_in("Alexandrite");
    let request = OpticalImageRequest {
        camera: &camera,
        width: scaled(96, scale, 16),
        height: scaled(72, scale, 12),
        samples: scaled(4, scale, 1),
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry::planes_only(&planes),
        finishes: &[],
        material: &material,
        environment: rig_lighting(),
        want_fire: true,
        want_scintillation: true,
        pose: Some([0.6, 0.45, 2.4]),
    };
    let threads = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let t0 = Instant::now();
    let checksum = match evaluate_optical_image_threaded(&request, threads, || false) {
        Ok(image) => {
            (image.total.hits as f32).mul_add(1e-6, image.scintillation_pct().unwrap_or(0.0))
        }
        Err(error) => {
            skip("image", error);
            0.0
        }
    };
    println!(
        "  image: {}x{} samples={}: {:.2?}",
        request.width,
        request.height,
        request.samples,
        t0.elapsed()
    );
    checksum
}
