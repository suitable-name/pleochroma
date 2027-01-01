//! End-to-end spectral estimator self-tests -- driven by
//! `shaders/spectral_transport.wgsl`'s `transport_main` entry point.
//!
//! - [`run_determinism`]: two dispatches against identical input, byte-for-byte.
//! - [`run_furnace`]: energy-conservation furnace anchor -- a colorless, non-dispersive,
//!   non-absorbing cubic gem (Standard Round Brilliant) inside a uniform environment
//!   must return exactly that uniform radiance in expectation, exercising
//!   Fresnel/TIR/Russian-roulette/spectral-MIS against the analytic target (not just
//!   CPU-vs-GPU).
//! - [`run_image_comparison`]: Tier 3 statistical image equivalence -- Welford mean/M2
//!   on CPU and GPU DISJOINT sample ranges, per-pixel z-score, and connected-component
//!   clustering of failing pixels -- against a dispersive, absorbing gem (Spinel).
//! - [`run_spectral_debug`]: see its own doc comment for the scope limit given the CPU
//!   visibility-only constraint.
//!
//! Split into one file per topic (see each submodule's doc comment); this file holds
//! what's shared: test scenes/materials, GPU dispatch, CPU reference sampling, and the
//! per-channel `WelfordXyz` bundle. The Welford/z-score/cluster statistics themselves
//! live in `renderer::gpu::z_stats`, shared with the cross-backend merge test.
//!
//! Per-channel exit-transmission primitives get their own kernel-level Tier 2 ULP
//! checks in `renderer::gpu::transport_check::exit_splitting`, not here.

use crate::{
    geometry::{
        GpuFacetPlane,
        cuts::{STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS, StandardGemCuts},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, HERO_WAVELENGTH_ROTATION_STREAM,
            PIXEL_JITTER_X_ROTATION_STREAM, PIXEL_JITTER_Y_ROTATION_STREAM, TraceRay,
            cranley_patterson_rotate, hash_u32, low_discrepancy_base2, radical_inverse_base,
            trace_spectral_ray_with_finish,
        },
        tables::OpticsTables,
    },
    renderer::{
        buffers::{GpuCameraParams, GpuGemMaterial, GpuTransportParams, encode_facet_finishes},
        gpu::{
            compute,
            self_check_error::{InCheck, SelfCheck, SelfCheckError},
        },
    },
};
use glam::Vec3;

use super::z_stats::{Welford, z_score};

#[cfg(test)]
mod carry_probe;
mod determinism;
#[cfg(test)]
mod dispatch_mechanism_tests;
mod event_wavefront_reference;
mod furnace;
mod furnace_components;
#[cfg(test)]
mod furnace_measurement;
mod image_comparison;
mod image_comparison_concave;
mod image_comparison_oriented;
mod image_comparison_specialisation;
#[cfg(test)]
mod image_comparison_tables;
mod pipelines;
mod reference_materials;
mod spectral_debug;

use pipelines::TransportPipelines;

pub use determinism::{DeterminismResult, run_determinism};
pub use event_wavefront_reference::run_event_wavefront_cpu_comparisons;
pub use furnace::{
    FurnaceResult, run_furnace, run_furnace_edge_rounding, run_furnace_frosted_girdle,
    run_furnace_nee_equality_frosted, run_furnace_nee_equality_scattering, run_furnace_scattering,
    run_furnace_scattering_same_estimator_at_the_default_cap,
};
pub use furnace_components::{FurnaceComponentSample, FurnaceComponents};
pub use image_comparison::{
    ImageComparisonResult, compute_image_comparison_result, run_image_comparison,
    run_image_comparison_absorption_path_scale, run_image_comparison_alexandrite,
    run_image_comparison_aset, run_image_comparison_biaxial_scattering,
    run_image_comparison_daylight_dome, run_image_comparison_daylight_sun,
    run_image_comparison_daylight_sun_frosted_girdle, run_image_comparison_edge_rounding,
    run_image_comparison_frosted_girdle, run_image_comparison_hdr_nee,
    run_image_comparison_iso_hemisphere, run_image_comparison_light_tent,
    run_image_comparison_quartz, run_image_comparison_rutile, run_image_comparison_scattering,
    run_image_comparison_surface_glare, run_image_comparison_synthetic_moissanite,
    run_image_comparison_tanzanite, run_image_comparison_topaz, run_image_comparison_tourmaline,
    run_image_comparison_tray_mirror, run_image_comparison_tray_shadow,
    run_image_comparison_zircon, run_image_comparison_zoned,
};
pub use image_comparison_specialisation::{
    SpecialisationFeatureCase, run_specialisation_feature_image_comparison,
    run_specialisation_image_comparison,
};

pub use image_comparison_concave::run_image_comparison_concave;
pub use image_comparison_oriented::{
    run_image_comparison_labradorite_hdr, run_image_comparison_opal_hdr,
    run_image_comparison_star_diamond, run_image_comparison_star_ruby,
    run_image_comparison_star_ruby_hdr, run_image_comparison_star_zoned_rim,
    run_image_comparison_zoned_opal, run_image_comparison_zoned_opal_hdr,
};
pub use reference_materials::{
    alexandrite_material, furnace_material, quartz_material, rutile_material, tanzanite_material,
    tier3_material, topaz_material, tourmaline_material, zircon_material,
};
pub use spectral_debug::{SpectralDebugResult, run_spectral_debug};

// `spectral_transport.wgsl` alone isn't valid WGSL: it assumes
// `shaders/transport_physics.wgsl`'s functions are already in scope. `build.rs`
// concatenates the two into `$OUT_DIR/spectral_transport.generated.wgsl`, compiled here
// via `frame::SHADER_SRC` (re-exported, not `include_str!`d again) so this check and the
// renderer provably compile the same source text.
use crate::renderer::gpu::frame;

// ---------------------------------------------------------------------------------
// Test scenes.
// ---------------------------------------------------------------------------------

/// Fixed camera shared by the estimator checks.
///
/// # Panics
///
/// Never for the fixed pose; the pose is a valid camera by construction.
#[must_use]
pub fn test_camera() -> Camera {
    // distance=5.0 against the ~1-unit SRB (girdle radius ~1.0, table at y=0.32);
    // narrow fov so most rays hit the gem, not just the miss branch.
    Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera")
}

fn round_brilliant_planes() -> Vec<GpuFacetPlane> {
    StandardGemCuts::standard_round_brilliant()
}

/// All-`Polished` `facet_finish::*` buffer sized to `planes.len()`, so the
/// megakernel's ground arm (`surf_is_ground`) is never taken.
#[must_use]
fn all_polished_finishes(num_planes: usize) -> Vec<u32> {
    encode_facet_finishes(&[], num_planes)
}

/// `FacetFinish::Polished` everywhere except the girdle band
/// (`STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS`), which is `Frosted` -- the source of truth
/// this module's frosted GPU self-tests build both their CPU reference and
/// GPU-encoded buffer from, and that the pin tests in `renderer::gpu` reuse.
#[must_use]
pub(crate) fn bruted_girdle_finishes(num_planes: usize) -> Vec<FacetFinish> {
    let mut finishes = vec![FacetFinish::Polished; num_planes];
    for i in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
        finishes[i] = FacetFinish::Frosted;
    }
    finishes
}

// ---------------------------------------------------------------------------------
// Shared GPU dispatch.
// ---------------------------------------------------------------------------------

struct TransportDispatch {
    xyz: Vec<f32>,
    radiance: Vec<f32>,
    lambdas: Vec<f32>,
    path_pdf: Vec<f32>,
    /// `out_compat`'s readback: one `compat[k]` mask per channel, same indexing as
    /// `radiance`/`lambdas`/`path_pdf` above. See `spectral_debug::run_spectral_debug`.
    compat: Vec<u32>,
    /// What each submitted piece of the dispatch ran, recorded where it was submitted.
    #[cfg(test)]
    submitted: Vec<DispatchKey>,
}

/// The key of one submitted piece: the class of the pipeline that ran and whether the optics
/// table words were bound to it.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DispatchKey {
    class: u32,
    table_words: bool,
}

impl TransportDispatch {
    /// An empty readback with room for `total_tuples` tuples. The four per-channel debug vectors
    /// (eight values a tuple) reserve room only when `debug_writes` says the kernel writes them;
    /// a check that does not read them holds none of their bytes. A reservation the host cannot
    /// make is a [`SelfCheckError`], not an abort.
    fn with_capacity(total_tuples: usize, debug_writes: bool) -> SelfCheck<Self> {
        fn reserved<T>(count: usize, what: &str) -> SelfCheck<Vec<T>> {
            let mut values = Vec::new();
            values.try_reserve_exact(count).map_err(|error| {
                SelfCheckError::new(format!(
                    "estimator_check::dispatch_transport: cannot reserve {count} values for {what}: {error}"
                ))
            })?;
            Ok(values)
        }
        let debug_values = if debug_writes { total_tuples * 8 } else { 0 };
        Ok(Self {
            xyz: reserved(total_tuples * 3, "the xyz readback")?,
            radiance: reserved(debug_values, "the radiance readback")?,
            lambdas: reserved(debug_values, "the lambdas readback")?,
            path_pdf: reserved(debug_values, "the path pdf readback")?,
            compat: reserved(debug_values, "the compat readback")?,
            #[cfg(test)]
            submitted: Vec::new(),
        })
    }
}

/// Scene inputs of one `transport_main` dispatch, as the GPU buffers they are uploaded to.
#[derive(Clone, Copy)]
struct SceneBuffersForDispatch<'a> {
    planes: &'a [GpuFacetPlane],
    facet_finishes: &'a [u32],
    hdr_env: Option<&'a crate::renderer::env_map_gpu::HdrEnvGpuData>,
    tray_shadow: Option<&'a crate::optics::raytracer::environment::TrayShadowMap>,
    /// The Tray Reflection of the scene; with or without a shadow it selects the tray variant and
    /// sets header words 10 through 12 of binding 190.
    tray_mirror: Option<crate::optics::raytracer::environment::TrayMirror>,
}

/// Dispatches `transport_main` with the GENERIC (`MATERIAL_CLASS = 0`) pipeline.
///
/// Self-tests use it to exercise the general runtime-dispatch kernel rather than a specialised
/// pipeline; see [`dispatch_transport_for_class`].
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
fn dispatch_transport(
    pipelines: &mut TransportPipelines<'_>,
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    material: &GpuGemMaterial,
    planes: &[GpuFacetPlane],
    facet_finishes: &[u32],
    total_tuples: usize,
) -> SelfCheck<TransportDispatch> {
    dispatch_transport_for_class(
        pipelines,
        camera_params,
        params,
        MaterialForDispatch {
            encoded: material,
            class: frame::material_class::GENERIC,
        },
        SceneBuffersForDispatch {
            planes,
            facet_finishes,
            hdr_env: None,
            tray_shadow: None,
            tray_mirror: None,
        },
        total_tuples,
    )
}

/// An encoded material with the `MATERIAL_CLASS` pipeline constant its dispatch uses.
///
/// Bundling keeps [`dispatch_transport_for_class`] within clippy's `too_many_arguments`
/// limit. `Copy`: a reference and a `u32`, cheap to pass by value.
#[derive(Clone, Copy)]
struct MaterialForDispatch<'a> {
    encoded: &'a GpuGemMaterial,
    class: u32,
}

/// Like [`dispatch_transport`], but compiles the pipeline with `MATERIAL_CLASS` set to
/// `material.class` rather than GENERIC. [`dispatch_transport`] is this function with
/// `frame::material_class::GENERIC`.
///
/// The Tier 3 and specialisation checks pass the class from `frame::classify_material`, the
/// pipeline `GpuFrameRenderer::accumulate` picks, so they exercise the production path
/// rather than a lookalike GENERIC dispatch.
///
/// Compiles the class at most once per [`TransportPipelines`].
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
fn dispatch_transport_for_class(
    pipelines: &mut TransportPipelines<'_>,
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    material: MaterialForDispatch<'_>,
    scene: SceneBuffersForDispatch<'_>,
    total_tuples: usize,
) -> SelfCheck<TransportDispatch> {
    let class = dispatch_class(material, &scene, OpticsTables::Off);
    dispatch_transport_with_pipeline_class(
        pipelines,
        camera_params,
        params,
        (material.encoded, class),
        scene,
        total_tuples,
    )
}

/// The complete `MATERIAL_CLASS` pipeline constant of a dispatch of `material` over `scene`.
///
/// The feature bits (the oriented estimator among them) are compiled in exactly when the
/// uploaded material uses them, as `classify_material` decides for a production render
/// (GENERIC included, so the self-tests run the same kernel shape as production). The
/// optics-table bit (`OPTICS_TABLES`) follows `tables`: [`OpticsTables::On`] compiles the table
/// variant, which [`dispatch_transport_with_tables`] feeds with the material's table buffer;
/// every other dispatch passes [`OpticsTables::Off`] and the kernels evaluate the closed forms.
const fn dispatch_class(
    material: MaterialForDispatch<'_>,
    scene: &SceneBuffersForDispatch<'_>,
    tables: OpticsTables,
) -> u32 {
    (material.class & frame::material_class::KIND_MASK)
        | frame::material_class::feature_bits(material.encoded)
        | if matches!(tables, OpticsTables::On) {
            frame::material_class::OPTICS_TABLES
        } else {
            0
        }
        | if scene.tray_shadow.is_some() {
            frame::material_class::TRAY_SHADOW
        } else {
            0
        }
        | if scene.tray_mirror.is_some() {
            frame::material_class::TRAY_MIRROR
        } else {
            0
        }
}

/// [`dispatch_transport`] `RUNS` times with the same inputs and ONE compiled pipeline.
///
/// # Errors
///
/// The failure of the first dispatch or readback that fails, naming the check.
fn dispatch_transport_repeated<const RUNS: usize>(
    pipelines: &mut TransportPipelines<'_>,
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    material: &GpuGemMaterial,
    planes: &[GpuFacetPlane],
    facet_finishes: &[u32],
    total_tuples: usize,
) -> SelfCheck<[TransportDispatch; RUNS]> {
    let scene = SceneBuffersForDispatch {
        planes,
        facet_finishes,
        hdr_env: None,
        tray_shadow: None,
        tray_mirror: None,
    };
    let class = dispatch_class(
        MaterialForDispatch {
            encoded: material,
            class: frame::material_class::GENERIC,
        },
        &scene,
        OpticsTables::Off,
    );
    let ctx = pipelines.ctx();
    let keyed = pipelines.get(class);
    let mut runs = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        runs.push(dispatch_with_pipeline(
            ctx,
            keyed,
            camera_params,
            params,
            (material, None),
            scene,
            total_tuples,
        )?);
    }
    runs.try_into().map_err(|_| {
        SelfCheckError::new("estimator_check::dispatch_transport_repeated: wrong run count")
    })
}

/// [`dispatch_transport_for_class`] with the pipeline's complete class value (kind AND feature
/// bits) given by the caller instead of derived from the material.
///
/// `class == material_class::GENERIC` is the pipeline with every feature compiled in, the
/// `override` defaults of `01_header_and_constants.wgsl`: what the specialised pipelines are
/// checked against in [`image_comparison_specialisation`].
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
fn dispatch_transport_with_pipeline_class(
    pipelines: &mut TransportPipelines<'_>,
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    encoded_and_class: (&GpuGemMaterial, u32),
    scene: SceneBuffersForDispatch<'_>,
    total_tuples: usize,
) -> SelfCheck<TransportDispatch> {
    let (material, class) = encoded_and_class;
    let ctx = pipelines.ctx();
    let keyed = pipelines.get(class);
    dispatch_with_pipeline(
        ctx,
        keyed,
        camera_params,
        params,
        (material, None),
        scene,
        total_tuples,
    )
}

/// [`dispatch_transport_for_class`] with the optics lookup tables of `table_material` compiled
/// in and bound (the `OPTICS_TABLES` variant of the megakernel, fed by the same packed words a
/// production frame uploads).
///
/// Returns `None` when this device or the shipped shader cannot run the table variant
/// ([`frame::tables_supported_by`], `frame::megakernel_uses_tables`): the caller then has no
/// table run to check. Present in the unit tests only.
///
/// # Errors
///
/// The failure of the dispatch or of a readback, naming the check.
#[cfg(test)]
fn dispatch_transport_with_tables(
    pipelines: &mut TransportPipelines<'_>,
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    material: (MaterialForDispatch<'_>, &GemMaterial),
    scene: SceneBuffersForDispatch<'_>,
    total_tuples: usize,
) -> SelfCheck<Option<TransportDispatch>> {
    let (material, table_material) = material;
    let class = dispatch_class(material, &scene, OpticsTables::On);
    let ctx = pipelines.ctx();
    if !frame::tables_supported_by(&ctx.device) || !frame::megakernel_uses_tables(class) {
        return Ok(None);
    }
    let buffer = crate::optics::tables::upload_gpu_buffer(
        &ctx.device,
        &crate::optics::tables::pack_gpu_words(
            &crate::optics::tables::OpticsTableSet::for_material(table_material),
        ),
    );
    let keyed = pipelines.get(class);
    dispatch_with_pipeline(
        ctx,
        keyed,
        camera_params,
        params,
        (material.encoded, Some(&buffer)),
        scene,
        total_tuples,
    )
    .map(Some)
}

/// Compiles `transport_main` with the `MATERIAL_CLASS` pipeline constants of `class`.
fn transport_pipeline(ctx: &crate::renderer::gpu::GpuContext, class: u32) -> wgpu::ComputePipeline {
    let source =
        frame::tray_shadow_source::megakernel_source_for(class).expect("variant anchors match");
    compute::create_compute_pipeline_with_constants(
        &ctx.device,
        "transport_main",
        &source,
        "transport_main",
        &frame::material_class::pipeline_constants(class),
    )
}

/// Dispatches `transport_main` on an already compiled `keyed` pipeline in pieces of whole pixels
/// and reads the outputs back. `keyed` is [`TransportPipelines::get`]'s pair: the class the
/// pipeline was compiled with and the pipeline.
///
/// # Errors
///
/// The failure of a dispatch or of a readback, naming the check.
fn dispatch_with_pipeline(
    ctx: &crate::renderer::gpu::GpuContext,
    keyed: (u32, &wgpu::ComputePipeline),
    camera_params: &GpuCameraParams,
    params: &GpuTransportParams,
    material_and_tables: (&GpuGemMaterial, Option<&wgpu::Buffer>),
    scene: SceneBuffersForDispatch<'_>,
    total_tuples: usize,
) -> SelfCheck<TransportDispatch> {
    // `tables` is the buffer of the table variant, bound at `OPTICS_TABLES_BINDING`.
    let (material, tables) = material_and_tables;
    // Binding 190: the shadow map, the mirror header words or both (`pack_gpu_words_with_mirror`
    // is `pack_gpu_words` exactly when there is no mirror).
    let shadow_buffer = (scene.tray_shadow.is_some() || scene.tray_mirror.is_some()).then(|| {
        compute::upload(
            &ctx.device,
            "tray frame twin buffer",
            &crate::optics::raytracer::environment::tray_shadow::pack_gpu_words_with_mirror(
                scene.tray_shadow,
                scene.tray_mirror,
            ),
            wgpu::BufferUsages::STORAGE,
        )
    });
    let dummy_hdr = scene
        .hdr_env
        .is_none()
        .then(|| crate::renderer::env_map_gpu::HdrEnvGpuData::dummy(&ctx.device))
        .transpose()?;
    let hdr_env = scene
        .hdr_env
        .or(dummy_hdr.as_ref())
        .expect("dummy HDR allocated when scene.hdr_env is None");

    // Dispatched in pieces of whole pixels, like a production frame (`params.pixel_offset`):
    // one dispatch of a whole Tier 3 image of an oriented, zoned stone ran long enough for
    // Windows to reset the GPU. Every (pixel, sample) seeds from its global indices, so the
    // pieces add up to the same image (`frame::run_chunk_equivalence` checks this for the
    // production path).
    let spp = camera_params.num_samples.max(1) as usize;
    // Only a dispatch that covers exactly `params.num_pixels` whole pixels is split.
    let whole_pixels = params.num_pixels as usize * spp == total_tuples;
    let chunk_tuples = if whole_pixels {
        (SELF_TEST_CHUNK_TUPLES / spp).max(1) * spp
    } else {
        // Any other shape of self-test: one dispatch.
        total_tuples
    };
    let debug_writes = params.write_debug_buffers & GpuTransportParams::DEBUG_WRITES_BIT != 0;
    let mut result = TransportDispatch::with_capacity(total_tuples, debug_writes)?;
    let mut done = 0usize;
    while done < total_tuples {
        let tuples = chunk_tuples.min(total_tuples - done);
        let mut chunk_params = *params;
        if whole_pixels {
            chunk_params = params.with_pixel_offset(
                params.pixel_offset + u32::try_from(done / spp).expect("pixel index fits u32"),
            );
            chunk_params.num_pixels = u32::try_from(tuples / spp).expect("pixel count fits u32");
        }
        let outputs = frame::TransportOutputs::new(&ctx.device, tuples);
        frame::encode_and_dispatch_with_tables(
            &frame::TransportDispatchArgs {
                ctx,
                pipeline: keyed.1,
                camera_params,
                params: &chunk_params,
                material,
                planes: scene.planes,
                facet_finishes: scene.facet_finishes,
                outputs: &outputs,
                hdr_env,
                tray_shadow: shadow_buffer.as_ref(),
            },
            tables,
            tuples,
        )
        .in_check("estimator_check::dispatch_transport")?;
        #[cfg(test)]
        result.submitted.push(DispatchKey {
            class: keyed.0,
            table_words: tables.is_some(),
        });
        let read = |buffer: &wgpu::Buffer, len: usize| {
            ctx.checked_readback::<f32>(buffer, len, "estimator_check::dispatch_transport")
        };
        result.xyz.extend(read(outputs.xyz(), tuples * 3)?);
        // The four per-channel debug buffers hold data only when the kernel was told to write
        // them (`GpuTransportParams::DEBUG_WRITES_BIT`); a check that does not read them clears
        // the bit and skips their 32 floats a tuple.
        if debug_writes {
            result
                .radiance
                .extend(read(outputs.radiance(), tuples * 8)?);
            result.lambdas.extend(read(outputs.lambdas(), tuples * 8)?);
            result
                .path_pdf
                .extend(read(outputs.path_pdf(), tuples * 8)?);
            result.compat.extend(ctx.checked_readback::<u32>(
                outputs.compat(),
                tuples * 8,
                "estimator_check::dispatch_transport",
            )?);
        }
        done += tuples;
    }
    Ok(result)
}

/// The (pixel, sample) threads of one self-test dispatch piece in
/// [`dispatch_transport_for_class`]: 64 pixels at the Tier 3 checks' 500 samples.
const SELF_TEST_CHUNK_TUPLES: usize = 32_000;

const fn camera_params_for(
    camera: &Camera,
    width: u32,
    height: u32,
    samples: u32,
) -> GpuCameraParams {
    GpuCameraParams {
        origin: camera.origin.to_array(),
        fov_tan: camera.fov_tan,
        forward: camera.forward.to_array(),
        width: width as f32,
        right: camera.right.to_array(),
        height: height as f32,
        up: camera.up.to_array(),
        num_samples: samples,
    }
}

// ---------------------------------------------------------------------------------
// CPU reference sample generation: mirrors the seed, jitter and hero-wavelength derivation
// of `apps/pleochroma-worker`'s `render_core::trace_samples` (stratified), and calls
// `trace_spectral_ray_with_finish` directly.
// ---------------------------------------------------------------------------------

/// Bundles the fixed-for-a-run scene inputs [`cpu_sample_xyz`] needs, keeping its
/// argument count within clippy's `too_many_arguments` limit.
#[derive(Clone, Copy)]
struct CpuScene<'a> {
    camera: &'a Camera,
    width: u32,
    height: u32,
    planes: &'a [GpuFacetPlane],
    /// `&[]` is exactly equivalent to the all-`Polished` behavior (see
    /// [`trace_spectral_ray_with_finish`]'s doc), so routing every CPU reference sample
    /// through this unconditionally is a no-op except for the frosted girdle checks.
    facet_finishes: &'a [FacetFinish],
    material: &'a GemMaterial,
    max_bounces: u32,
}

fn cpu_sample_xyz(
    scene: &CpuScene<'_>,
    pixel: u32,
    sample_num: u32,
    environment: EnvironmentSource<'_>,
) -> Vec3 {
    trace_spectral_ray_with_finish(
        cpu_sample_ray(scene, pixel, sample_num, environment),
        scene.planes,
        scene.facet_finishes,
        scene.material,
        None,
    )
}

/// The camera ray, seed and hero draw of sample `sample_num` of `pixel`.
fn cpu_sample_ray<'e>(
    scene: &CpuScene<'_>,
    pixel: u32,
    sample_num: u32,
    environment: EnvironmentSource<'e>,
) -> TraceRay<'e> {
    let CpuScene {
        camera,
        width,
        height,
        max_bounces,
        ..
    } = *scene;
    let x = pixel % width;
    let y = pixel / width;
    let seed = hash_u32(pixel.wrapping_mul(0x9e37_79b9) ^ sample_num.wrapping_mul(0x85eb_ca6b));

    // Stratified pixel jitter and hero wavelength, as `render_core::trace_samples` derives them.
    let rot_across = low_discrepancy_base2(hash_u32(pixel ^ PIXEL_JITTER_X_ROTATION_STREAM));
    let rot_down = low_discrepancy_base2(hash_u32(pixel ^ PIXEL_JITTER_Y_ROTATION_STREAM));
    let rot_hero = low_discrepancy_base2(hash_u32(pixel ^ HERO_WAVELENGTH_ROTATION_STREAM));
    let jx = cranley_patterson_rotate(low_discrepancy_base2(sample_num), rot_across) - 0.5;
    let jy = cranley_patterson_rotate(radical_inverse_base(sample_num, 3), rot_down) - 0.5;
    let hero_rand = cranley_patterson_rotate(radical_inverse_base(sample_num, 5), rot_hero);

    TraceRay {
        initial_ray: camera.generate_ray(x as f32, y as f32, width as f32, height as f32, jx, jy),
        max_bounces,
        environment,
        rng_seed: seed,
        hero_rand,
    }
}

/// Threaded CPU reference: `num_pixels * samples_per_pixel` samples in pixel-major order
/// (the GPU readback layout, `idx = pixel * samples_per_pixel + sample`), with sample
/// indices `[sample_offset, sample_offset + samples_per_pixel)`.
fn cpu_samples<F>(
    width: u32,
    height: u32,
    samples_per_pixel: u32,
    sample_offset: u32,
    trace_one: F,
) -> Vec<Vec3>
where
    F: Fn(u32, u32) -> Vec3 + Sync,
{
    let num_pixels = width * height;
    let num_threads = std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(16);
    let mut out = vec![Vec3::ZERO; (num_pixels as usize) * (samples_per_pixel as usize)];
    let rows_per_chunk = (num_pixels as usize).div_ceil(num_threads);
    std::thread::scope(|s| {
        let chunks: Vec<&mut [Vec3]> = out
            .chunks_mut(rows_per_chunk * samples_per_pixel as usize)
            .collect();
        for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
            let start_pixel = u32::try_from(chunk_idx * rows_per_chunk)
                .expect("a chunk starts at a pixel below num_pixels, which is a u32");
            let trace_one = &trace_one;
            s.spawn(move || {
                for (local_pixel, pixel_slot) in
                    chunk.chunks_mut(samples_per_pixel as usize).enumerate()
                {
                    let pixel = start_pixel
                        + u32::try_from(local_pixel).expect("a chunk holds fewer pixels than u32");
                    if pixel >= num_pixels {
                        break;
                    }
                    for (local_sample, slot) in pixel_slot.iter_mut().enumerate() {
                        let sample_num = sample_offset
                            + u32::try_from(local_sample)
                                .expect("samples per pixel is a u32, so the index fits");
                        *slot = trace_one(pixel, sample_num);
                    }
                }
            });
        }
    });
    out
}

// ---------------------------------------------------------------------------------
// Welford online mean/M2 and the two-sample z-score live in `renderer::gpu::z_stats`,
// shared with the cross-backend merge test; `WelfordXyz` is this module's own
// per-channel bundle of them.
// ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct WelfordXyz {
    x: Welford,
    y: Welford,
    z: Welford,
}

impl WelfordXyz {
    fn update(&mut self, v: Vec3) {
        self.x.update(f64::from(v.x));
        self.y.update(f64::from(v.y));
        self.z.update(f64::from(v.z));
    }

    /// The means as f32, the estimator's comparison precision; they are in the normal float range.
    fn mean(&self) -> Vec3 {
        Vec3::new(
            crate::cast::f64_to_f32(self.x.mean),
            crate::cast::f64_to_f32(self.y.mean),
            crate::cast::f64_to_f32(self.z.mean),
        )
    }
}
