//! Equivalence self-tests for this module tree.
//!
//! They are bit-exact where one kernel runs twice, and follow the twin rule of
//! `event_wavefront::compare` where two kernels run the same expressions:
//! [`run_chunk_equivalence`] (chunked vs.
//! single-dispatch), [`run_pipeline_equivalence`]/[`run_wavefront_determinism`]
//! (megakernel vs. wavefront, and the wavefront pipeline against itself), and
//! [`run_specialisation_equivalence`] (GPU dispatch determinism for each specialised
//! material-class pipeline). Every function here needs a real `wgpu` adapter (via the
//! `renderer` the caller passes in). The module is compiled only with the cargo feature
//! `gpu-self-test` and in this crate's unit tests. The `gpu_equivalence_harness` example runs
//! the checks.
//!
//! Each check pins the engine switches it depends on (the plain megakernel, no staged ends, no
//! sorted wavefront, the branching estimator) and gives the process defaults back at the end, so
//! the result does not depend on `PLEOCHROMA_STAGED`, `PLEOCHROMA_SORTED` or the process
//! estimator.

use glam::Vec3;

use crate::optics::{
    materials::GemMaterial,
    raytracer::{Camera, LightingPreset},
};

use super::{
    CHUNK_BUDGET_BYTES, FLOATS_PER_TUPLE, FrameExecution, FramePath, GpuFrameScene,
    GpuPipelineKind, classify_material, material_class, renderer::GpuFrameRenderer,
};
use crate::renderer::gpu::{
    event_wavefront::compare::{FrameDiff, TwinTier, compare_frames},
    self_check_error::{SelfCheck, SelfCheckError},
};

/// Turns the failure of one render step of the check `check` into a [`SelfCheckError`] naming the
/// check and the step, so a lost device reaches the caller's report instead of a panic.
fn in_frame<T, E: std::fmt::Display>(
    outcome: Result<T, E>,
    check: &str,
    step: &str,
) -> SelfCheck<T> {
    outcome.map_err(|error| SelfCheckError::new(format!("{check}: {step} failed: {error}")))
}

/// What one frame of a check submitted, recorded where each chunk was submitted: the engine that
/// dispatched it and the class of the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedKey {
    /// The dispatch path the chunk took.
    pub path: FramePath,
    /// The class of the pipeline that ran.
    pub pipeline_class: u32,
}

/// Renders `spp` samples of `scene` from sample 0 with the pipeline of `class` into `accum` and
/// returns the one key every chunk of the frame was submitted with.
fn submitted_frame(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    class: u32,
    spp: u32,
    accum: &mut [Vec3],
    check: &str,
    step: &str,
) -> SelfCheck<SubmittedKey> {
    let mut observed = FrameExecution::default();
    in_frame(
        renderer.accumulate_class_observed(scene, class, spp, accum, &mut observed),
        check,
        step,
    )?;
    let mut keys = observed.chunks().iter().map(|chunk| SubmittedKey {
        path: chunk.path.clone(),
        pipeline_class: chunk.pipeline_class,
    });
    let first = keys
        .next()
        .ok_or_else(|| SelfCheckError::new(format!("{check}: {step} submitted no chunk")))?;
    if keys.any(|key| key != first) {
        return Err(SelfCheckError::new(format!(
            "{check}: the chunks of {step} were not all submitted alike"
        )));
    }
    Ok(first)
}

/// Result of [`run_chunk_equivalence`].
pub struct ChunkEquivalenceResult {
    /// How many chunks the deliberately-small budget made the renderer dispatch, counted by the
    /// renderer. A run where this is 1 proves nothing, so [`Self::passed`] requires more.
    pub chunks_forced: usize,
    /// Pixels whose accumulated XYZ differed between the two runs, in raw bits.
    pub differing_pixels: usize,
    /// Total number of pixels compared.
    pub total_pixels: usize,
    /// Largest absolute component difference seen, for a failure message that says how
    /// far off it was rather than only that it differed.
    pub max_abs_diff: f32,
}

impl ChunkEquivalenceResult {
    /// Bit-exact equality, over a run that actually chunked.
    ///
    /// Exact rather than tolerant on purpose: chunking must be a pure partition of the
    /// same threads, since each thread's output depends only on its own
    /// `(pixel, sample_num)` and nothing else. Any difference at all means
    /// `pixel_offset` is not reconstructing the global pixel index correctly, and a
    /// tolerance would hide exactly the off-by-one that would produce.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.chunks_forced > 1 && self.differing_pixels == 0
    }
}

/// Renders one frame twice -- once in a single dispatch, once forced into many small
/// chunks -- and requires the two to be bit-identical.
///
/// This checks `GpuTransportParams::pixel_offset`. Every other GPU self-test dispatches a
/// whole frame at once, so it runs with `pixel_offset == 0` and never exercises the chunked
/// path. An off-by-one would misplace camera rays and jitter rotations at a chunk boundary,
/// visible as a seam only at resolutions large enough to chunk.
///
/// # Errors
///
/// A [`SelfCheckError`] naming the check when a render fails (a lost device, a declined frame).
///
/// # Panics
///
/// If a fixed input is invalid (the camera pose or the built-in Spinel): a bug in this function,
/// not a runtime condition.
pub fn run_chunk_equivalence(renderer: &mut GpuFrameRenderer) -> SelfCheck<ChunkEquivalenceResult> {
    use crate::geometry::cuts::StandardGemCuts;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let (width, height) = (64u32, 64u32);
    let spp = 2u32;
    let num_pixels = (width * height) as usize;

    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    let mut renderer = EnginePins::plain_megakernel(renderer);
    let mut whole = vec![Vec3::ZERO; num_pixels];
    renderer.set_chunk_budget_bytes(CHUNK_BUDGET_BYTES);
    in_frame(
        renderer.accumulate(&scene, 0, spp, &mut whole),
        "run_chunk_equivalence",
        "the single-dispatch frame",
    )?;

    // Small enough to force several chunks, and deliberately NOT a divisor of the pixel
    // count, so the last chunk is short and a boundary lands mid-row.
    let budget = 700 * FLOATS_PER_TUPLE * size_of::<f32>();
    let mut chunked = vec![Vec3::ZERO; num_pixels];
    renderer.set_chunk_budget_bytes(budget);
    let dispatched_before = renderer.chunks_dispatched();
    in_frame(
        renderer.accumulate(&scene, 0, spp, &mut chunked),
        "run_chunk_equivalence",
        "the chunked frame",
    )?;
    let chunks_forced = renderer.chunks_dispatched() - dispatched_before;
    drop(renderer);

    let mut differing_pixels = 0usize;
    let mut max_abs_diff = 0.0f32;
    for (a, b) in whole.iter().zip(&chunked) {
        if a.to_array()
            .iter()
            .zip(b.to_array().iter())
            .any(|(x, y)| x.to_bits() != y.to_bits())
        {
            differing_pixels += 1;
            max_abs_diff = max_abs_diff.max((*a - *b).abs().max_element());
        }
    }

    Ok(ChunkEquivalenceResult {
        chunks_forced,
        differing_pixels,
        total_pixels: num_pixels,
        max_abs_diff,
    })
}

/// One scene of [`run_event_wavefront_equivalence`]: its name, the frame difference and the tier
/// the two pipelines agree at.
#[derive(Debug, Clone, Copy)]
pub struct SceneTwinReport {
    /// The scene's name in the case table.
    pub name: &'static str,
    /// The megakernel's frame against the event wavefront's.
    pub diff: FrameDiff,
    /// The tier of `diff` ([`FrameDiff::twin_tier`]).
    pub tier: TwinTier,
}

/// Result of the pipeline comparisons: [`run_pipeline_equivalence`],
/// [`run_wavefront_determinism`] and [`run_event_wavefront_equivalence`].
pub struct PipelineEquivalenceResult {
    /// Differing pixels.
    pub differing_pixels: usize,
    /// Total number of pixels compared.
    pub total_pixels: usize,
    /// Largest absolute component difference seen, for a failure message that says how
    /// far off it was rather than only that it differed.
    pub max_abs_diff: f32,
    /// Number of pixels beyond the golden tolerance:
    /// `|a - b| <= 1e-5 * max(|a|, |b|) + 1e-6 * spp`.
    pub tol_failing_pixels: usize,
    /// Number of pixels beyond the rounding bound ([`FrameDiff::ROUNDING_RELATIVE_BOUND`]).
    pub rounding_failing_pixels: usize,
    /// Whether every tested scene passed its rule: the twin rule ([`FrameDiff::twin_passed`])
    /// for two different kernels, bit-exactness for one kernel against itself.
    pub tol_passed: bool,
    /// The weakest tier any scene agreed at.
    pub tier: TwinTier,
    /// One report per scene ([`run_event_wavefront_equivalence`] only; empty otherwise).
    pub scenes: Vec<SceneTwinReport>,
    /// Whether the rule is bit-exactness (one kernel against itself): [`Self::passed`] then
    /// accepts no differing pixel at all.
    pub bit_exact: bool,
    /// What the frames under comparison submitted, in order (the pipeline and determinism
    /// checks; empty for the event wavefront, which observes its own dispatches).
    pub submitted: Vec<SubmittedKey>,
    /// The path and material kind each of those frames has to have run.
    pub expected: Vec<(FramePath, u32)>,
}

impl PipelineEquivalenceResult {
    /// Bit-exact equality for a one-kernel check; else bit-exact equality, a handful of ULPs
    /// (`<= 5e-6`), or every scene passing its rule. A check that names what its frames had to
    /// run fails on any other submission, however alike the pictures are.
    #[must_use]
    pub fn passed(&self) -> bool {
        if !self.ran_as_expected() {
            return false;
        }
        if self.bit_exact {
            return self.tol_passed;
        }
        self.differing_pixels == 0 || self.max_abs_diff <= 5e-6 || self.tol_passed
    }

    /// Whether every frame ran the path and material kind expected of it, all of them with one
    /// class.
    fn ran_as_expected(&self) -> bool {
        self.submitted.len() == self.expected.len()
            && self
                .submitted
                .iter()
                .zip(&self.expected)
                .all(|(key, (path, kind))| {
                    key.path == *path && key.pipeline_class & material_class::KIND_MASK == *kind
                })
            && self
                .submitted
                .windows(2)
                .all(|pair| pair[0].pipeline_class == pair[1].pipeline_class)
    }

    /// The result of one kernel run twice over identical input: bit-exact or failed. A pixel
    /// with a non-finite channel in either run is a difference ([`compare_frames`] counts it),
    /// so a NaN in one run against a finite value in the other never passes.
    pub(super) fn of_determinism(diff: &FrameDiff, total_pixels: usize) -> Self {
        let mut result = Self::of_one_scene(diff, total_pixels);
        result.tol_passed = result.tier == TwinTier::Exact;
        result.bit_exact = true;
        result
    }

    /// The result of one scene compared under the twin rule.
    fn of_one_scene(diff: &FrameDiff, total_pixels: usize) -> Self {
        let tier = diff.twin_tier(total_pixels);
        Self {
            differing_pixels: diff.differing_pixels,
            total_pixels,
            max_abs_diff: diff.max_abs_diff,
            tol_failing_pixels: diff.tol_failing_pixels,
            rounding_failing_pixels: diff.rounding_failing_pixels,
            tol_passed: tier != TwinTier::Failed,
            tier,
            scenes: Vec::new(),
            bit_exact: false,
            submitted: Vec::new(),
            expected: Vec::new(),
        }
    }
}

/// Renders the same chunk through [`GpuPipelineKind::Megakernel`] and
/// [`GpuPipelineKind::Wavefront`] and requires the twin rule ([`FrameDiff::twin_passed`]).
///
/// The megakernel is the production pipeline kind. The wavefront runs the same per-ray
/// physics (`transport_bounce_step`) in a differently compiled kernel, so a driver may round
/// the two differently.
///
/// A real divergence would mean the wavefront's ray-state round trip (load from
/// `WavefrontRayBuffers`, call the shared functions, write back) lost a value that the
/// megakernel's local variables keep. It would not mean the physics differs.
///
/// Uses the fixture of [`run_chunk_equivalence`] (a cubic material under the studio rig),
/// small enough to run in one chunk under both pipelines. This check covers per-ray physics,
/// not chunking.
///
/// # Errors
///
/// A [`SelfCheckError`] naming the check when a render fails, or when the device cannot run the
/// wavefront pipeline (the comparison would then set the megakernel against itself).
///
/// # Panics
///
/// If a fixed input is invalid (the camera pose or the built-in Spinel).
pub fn run_pipeline_equivalence(
    renderer: &mut GpuFrameRenderer,
) -> SelfCheck<PipelineEquivalenceResult> {
    use crate::geometry::cuts::StandardGemCuts;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let (width, height) = (32u32, 32u32);
    let spp = 2u32;
    let num_pixels = (width * height) as usize;

    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    let class = classify_material(&material);
    let mut renderer = EnginePins::plain_megakernel(renderer);
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    let mut megakernel = vec![Vec3::ZERO; num_pixels];
    let first = submitted_frame(
        &mut renderer,
        &scene,
        class,
        spp,
        &mut megakernel,
        "run_pipeline_equivalence",
        "the megakernel frame",
    )?;

    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if renderer.pipeline_kind() != GpuPipelineKind::Wavefront {
        return Err(SelfCheckError::new(
            "run_pipeline_equivalence: this device cannot run the wavefront pipeline, so the \
             comparison would set the megakernel against itself",
        ));
    }
    let mut wavefront = vec![Vec3::ZERO; num_pixels];
    let second = submitted_frame(
        &mut renderer,
        &scene,
        class,
        spp,
        &mut wavefront,
        "run_pipeline_equivalence",
        "the wavefront frame",
    )?;
    drop(renderer);

    let diff = compare_frames(&megakernel, &wavefront, spp);
    let mut result = PipelineEquivalenceResult::of_one_scene(&diff, num_pixels);
    result.submitted = vec![first, second];
    result.expected = vec![
        (FramePath::Megakernel, material_class::ISOTROPIC),
        (FramePath::LegacyWavefront, material_class::ISOTROPIC),
    ];
    Ok(result)
}

/// Renders the same chunk through [`GpuPipelineKind::Wavefront`] TWICE and requires
/// bit-identical `out_xyz`.
///
/// The wavefront-pipeline counterpart of `estimator_check::run_determinism`'s
/// megakernel self-determinism check. See `shaders/wavefront_transport.wgsl`'s module
/// doc comment ("Determinism") for the
/// invariant this proves end to end: no ray's result depends on scheduling, which
/// workgroup it lands in, or the order `wavefront_compact_*` processes rays in -- so two
/// runs against byte-identical input must agree to the bit, exactly as the megakernel's
/// own no-cross-thread-communication guarantee already does.
///
/// The rule is bit-exactness: any differing pixel fails ([`PipelineEquivalenceResult::passed`]).
///
/// # Errors
///
/// Same conditions as [`run_pipeline_equivalence`]'s.
///
/// # Panics
///
/// If a fixed input is invalid (the camera pose or the built-in Spinel).
pub fn run_wavefront_determinism(
    renderer: &mut GpuFrameRenderer,
) -> SelfCheck<PipelineEquivalenceResult> {
    use crate::geometry::cuts::StandardGemCuts;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let (width, height) = (32u32, 32u32);
    let spp = 2u32;
    let num_pixels = (width * height) as usize;

    let scene = GpuFrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    let class = classify_material(&material);
    let mut renderer = EnginePins::plain_megakernel(renderer);
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if renderer.pipeline_kind() != GpuPipelineKind::Wavefront {
        return Err(SelfCheckError::new(
            "run_wavefront_determinism: this device cannot run the wavefront pipeline, so the \
             determinism check would run the megakernel instead",
        ));
    }
    let mut first = vec![Vec3::ZERO; num_pixels];
    let first_key = submitted_frame(
        &mut renderer,
        &scene,
        class,
        spp,
        &mut first,
        "run_wavefront_determinism",
        "the first frame",
    )?;
    let mut second = vec![Vec3::ZERO; num_pixels];
    let second_key = submitted_frame(
        &mut renderer,
        &scene,
        class,
        spp,
        &mut second,
        "run_wavefront_determinism",
        "the second frame",
    )?;
    drop(renderer);

    // One kernel twice over identical input: the twin tiers collapse to exact or failed.
    let diff = compare_frames(&first, &second, spp);
    let mut result = PipelineEquivalenceResult::of_determinism(&diff, num_pixels);
    result.submitted = vec![first_key, second_key];
    result.expected = vec![(FramePath::LegacyWavefront, material_class::ISOTROPIC); 2];
    Ok(result)
}

// The guard that pins and restores the engine switches.
mod pins;
pub(super) use pins::EnginePins;
// The specialisation check and its result types.
mod specialisation;
pub use specialisation::{
    SpecialisationCaseResult, SpecialisationEquivalenceResult, run_specialisation_equivalence,
};
// The event wavefront check and its diagnosis.
mod ew_runs;
pub use ew_runs::{diagnose_event_wavefront, run_event_wavefront_equivalence};
// The scene table of `run_event_wavefront_equivalence`.
mod ew_cases;
// The two helpers of `diagnose_event_wavefront`.
mod diagnose_helpers;

#[cfg(test)]
mod determinism_tests;
// The gated loop against the ungated one (unit tests only).
#[cfg(test)]
mod gated_loop;
// The checks above as unit tests on a real adapter.
#[cfg(test)]
mod hardware_tests;
