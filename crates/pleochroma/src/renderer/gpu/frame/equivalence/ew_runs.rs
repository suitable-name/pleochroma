//! The event wavefront checks: [`run_event_wavefront_equivalence`] and its per-scene diagnosis
//! [`diagnose_event_wavefront`].

use glam::Vec3;

use crate::{
    optics::raytracer::{Camera, LightingPreset},
    renderer::gpu::{
        event_wavefront::compare::{FrameDiff, TwinTier, compare_frames},
        self_check_error::{SelfCheck, SelfCheckError},
    },
};

use super::{
    super::{material_class, renderer::GpuFrameRenderer},
    EnginePins, PipelineEquivalenceResult, SceneTwinReport,
    diagnose_helpers::worst_pixel_lines,
    ew_cases, in_frame,
};
/// Renders representative scenes for `class` through both pipelines and checks equivalence.
///
/// `class` is 1 = isotropic, 2 = uniaxial, 3 = biaxial. The scenes go through
/// [`GpuPipelineKind::Megakernel`](super::super::GpuPipelineKind::Megakernel) and
/// [`EventWavefrontRenderer`](crate::renderer::gpu::event_wavefront::EventWavefrontRenderer),
/// and their outputs must agree under the twin rule ([`FrameDiff::twin_passed`]); every scene's
/// tier is reported.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// and the scene when a renderer cannot be built or a render fails.
///
/// # Panics
///
/// If representative materials are missing from the built-in catalogue.
pub fn run_event_wavefront_equivalence(
    ctx: &crate::renderer::gpu::GpuContext,
    class: u32,
) -> SelfCheck<PipelineEquivalenceResult> {
    use crate::{
        geometry::cuts::{STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS, StandardGemCuts},
        optics::raytracer::FacetFinish,
        renderer::gpu::event_wavefront::EventWavefrontRenderer,
    };

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let spp = 2u32;
    let num_pixels = (ew_cases::SIDE * ew_cases::SIDE) as usize;
    let studio_env = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

    let synthetic_hdr = ew_cases::synthetic_hdr_map();

    let mut frosted_finishes = vec![FacetFinish::Polished; planes.len()];
    for idx in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
        frosted_finishes[idx] = FacetFinish::Frosted;
    }

    let cases = ew_cases::equivalence_cases(class, studio_env, &frosted_finishes, &synthetic_hdr);
    ew_cases::preflight(&cases, class, &camera, &planes).map_err(|(name, why)| {
        SelfCheckError::new(format!("run_event_wavefront_equivalence: {name} failed GPU admission: {why}"))
    })?;

    let mut built = in_frame(
        GpuFrameRenderer::with_context(ctx.clone()),
        "run_event_wavefront_equivalence",
        "building the megakernel renderer",
    )?;
    let mut mega_renderer = EnginePins::plain_megakernel(&mut built);
    let mut ew_renderer = EventWavefrontRenderer::new_diagnostic(ctx.clone());

    let mut total_differing = 0usize;
    let mut total_compared = 0usize;
    let mut max_abs_diff = 0.0f32;
    let mut total_tol_failing = 0usize;
    let mut total_rounding_failing = 0usize;
    let mut worst_tier = TwinTier::Exact;
    let mut scenes = Vec::with_capacity(cases.len());

    for case in cases {
        // The case material's own feature bits, as a production render picks them.
        let class = case.kernel_class(class);
        let scene = case.scene(&camera, &planes);

        let mut mega_out = vec![Vec3::ZERO; num_pixels];
        in_frame(
            mega_renderer.accumulate_via_pipeline(&scene, class, 0, spp, &mut mega_out, None),
            "run_event_wavefront_equivalence",
            &format!("the megakernel frame of {}", case.name),
        )?;

        let mut ew_out = vec![Vec3::ZERO; num_pixels];
        in_frame(
            pollster::block_on(ew_renderer.accumulate_via_class(
                &scene,
                class,
                0,
                spp,
                &mut ew_out,
            )),
            "run_event_wavefront_equivalence",
            &format!("the event wavefront frame of {}", case.name),
        )?;

        // NaN/Inf anywhere is a failure (never a tier); see `compare_frames`.
        let diff = compare_frames(&mega_out, &ew_out, spp);
        let tier = diff.twin_tier(num_pixels);
        worst_tier = worst_tier.max(tier);
        scenes.push(SceneTwinReport {
            name: case.name,
            diff,
            tier,
        });

        total_differing += diff.differing_pixels;
        total_compared += num_pixels;
        max_abs_diff = max_abs_diff.max(diff.max_abs_diff);
        total_tol_failing += diff.tol_failing_pixels;
        total_rounding_failing += diff.rounding_failing_pixels;
    }

    Ok(PipelineEquivalenceResult {
        differing_pixels: total_differing,
        total_pixels: total_compared,
        max_abs_diff,
        tol_failing_pixels: total_tol_failing,
        rounding_failing_pixels: total_rounding_failing,
        tol_passed: worst_tier != TwinTier::Failed,
        tier: worst_tier,
        scenes,
        bit_exact: false,
        submitted: Vec::new(),
        expected: Vec::new(),
    })
}

/// The five frames of one scene of [`diagnose_event_wavefront`]: the megakernel twice, its GENERIC
/// build, and the event wavefront twice.
struct DiagnoseFrames {
    mega_a: Vec<Vec3>,
    mega_b: Vec<Vec3>,
    mega_generic: Vec<Vec3>,
    ew_a: Vec<Vec3>,
    ew_b: Vec<Vec3>,
}

impl DiagnoseFrames {
    /// One report line per measurement over the five frames, in the order of the report.
    fn comparison_lines(&self, spp: u32, num_pixels: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for (label, a, b) in [
            ("megakernel vs event wavefront", &self.mega_a, &self.ew_a),
            ("megakernel vs itself", &self.mega_a, &self.mega_b),
            ("event wavefront vs itself", &self.ew_a, &self.ew_b),
            (
                "megakernel vs its GENERIC build",
                &self.mega_a,
                &self.mega_generic,
            ),
        ] {
            let d = compare_frames(a, b, spp);
            lines.push(format!(
                "  {label}: {:?}; {} differ, {} beyond golden (allowed {}), {} beyond rounding (allowed {}), {} non-finite, max |delta| {:e}",
                d.twin_tier(num_pixels),
                d.differing_pixels,
                d.tol_failing_pixels,
                FrameDiff::allowed_tol_failing(num_pixels),
                d.rounding_failing_pixels,
                FrameDiff::allowed_rounding_outliers(num_pixels),
                d.non_finite_pixels,
                d.max_abs_diff
            ));
        }
        lines
    }
}

/// A per-scene breakdown of [`run_event_wavefront_equivalence`] for `class`, one report line
/// per measurement, for diagnosing a failure the aggregate result cannot place.
///
/// For each scene: megakernel vs event wavefront, each pipeline against itself (dispatch
/// determinism), and the megakernel against its GENERIC build with the same feature bits; then
/// the three pixels that differ most between the two pipelines with every value.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// and the scene when a renderer cannot be built or a render fails.
///
/// # Panics
///
/// If representative materials are missing from the built-in catalogue.
pub fn diagnose_event_wavefront(
    ctx: &crate::renderer::gpu::GpuContext,
    class: u32,
) -> SelfCheck<Vec<String>> {
    use crate::{
        geometry::cuts::{STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS, StandardGemCuts},
        optics::raytracer::FacetFinish,
        renderer::gpu::event_wavefront::EventWavefrontRenderer,
    };

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let spp = 2u32;
    let num_pixels = (ew_cases::SIDE * ew_cases::SIDE) as usize;
    let studio_env = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    let synthetic_hdr = ew_cases::synthetic_hdr_map();
    let mut frosted_finishes = vec![FacetFinish::Polished; planes.len()];
    for idx in STANDARD_ROUND_BRILLIANT_GIRDLE_FACETS {
        frosted_finishes[idx] = FacetFinish::Frosted;
    }
    let cases = ew_cases::equivalence_cases(class, studio_env, &frosted_finishes, &synthetic_hdr);
    ew_cases::preflight(&cases, class, &camera, &planes).map_err(|(name, why)| {
        SelfCheckError::new(format!("diagnose_event_wavefront: {name} failed GPU admission: {why}"))
    })?;

    let mut built = in_frame(
        GpuFrameRenderer::with_context(ctx.clone()),
        "diagnose_event_wavefront",
        "building the megakernel renderer",
    )?;
    // Always the plain megakernel, whatever `PLEOCHROMA_STAGED` or `PLEOCHROMA_SORTED` say:
    // the staged kernel and the sorted wavefront are not the build this diagnosis compares.
    let mut mega_renderer = EnginePins::plain_megakernel(&mut built);
    let mut ew_renderer = EventWavefrontRenderer::new_diagnostic(ctx.clone());
    let mut lines = Vec::new();
    for case in cases {
        let class = case.kernel_class(class);
        let features = case.material_features();
        let scene = case.scene(&camera, &planes);
        let mut mega = |class: u32| -> SelfCheck<Vec<Vec3>> {
            let mut out = vec![Vec3::ZERO; num_pixels];
            in_frame(
                mega_renderer.accumulate_via_pipeline(&scene, class, 0, spp, &mut out, None),
                "diagnose_event_wavefront",
                &format!("the megakernel frame of {}", case.name),
            )?;
            Ok(out)
        };
        let mega_a = mega(class)?;
        let mega_b = mega(class)?;
        let mega_generic = mega(material_class::GENERIC | features)?;
        let mut ew = || -> SelfCheck<Vec<Vec3>> {
            let mut out = vec![Vec3::ZERO; num_pixels];
            in_frame(
                pollster::block_on(
                    ew_renderer.accumulate_via_class(&scene, class, 0, spp, &mut out),
                ),
                "diagnose_event_wavefront",
                &format!("the event wavefront frame of {}", case.name),
            )?;
            Ok(out)
        };
        let ew_a = ew()?;
        let ew_b = ew()?;
        let frames = DiagnoseFrames {
            mega_a,
            mega_b,
            mega_generic,
            ew_a,
            ew_b,
        };

        lines.push(format!("== {} (class {class:#x})", case.name));
        lines.extend(frames.comparison_lines(spp, num_pixels));
        lines.extend(worst_pixel_lines(
            ew_cases::SIDE as usize,
            &frames.mega_a,
            &frames.ew_a,
            &frames.mega_generic,
        ));
    }
    Ok(lines)
}
