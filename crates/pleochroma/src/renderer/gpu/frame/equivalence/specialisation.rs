//! The specialisation equivalence check: [`run_specialisation_equivalence`] and its result types.

use glam::Vec3;

use crate::optics::{
    materials::GemMaterial,
    raytracer::{Camera, LightingPreset},
};

use super::{
    super::{
        FramePath, GpuFrameScene, classify_material, material_class, renderer::GpuFrameRenderer,
    },
    EnginePins, SubmittedKey, submitted_frame,
};
use crate::renderer::gpu::self_check_error::SelfCheck;

/// One material's result within [`SpecialisationEquivalenceResult`].
///
/// # Why this is self-determinism, not GENERIC-vs-specialised bit-identity
///
/// GENERIC and specialised pipelines are not guaranteed to be byte-identical. On AMD Vulkan
/// drivers they are not for the isotropic pipeline: dead-code elimination in the specialised
/// kernel changes scheduling enough to flip a stochastic branch by 1 ULP. No driver guarantees
/// bit-identity, so this check does not rely on it. The GENERIC-vs-specialised correctness
/// gate is `estimator_check::run_specialisation_image_comparison`.
///
/// What GPU dispatch determinism DOES guarantee -- and what [`Self::passed`] gates on --
/// is that the SAME compiled pipeline, dispatched twice against identical input,
/// produces byte-identical output: no thread ever reads another thread's output, so
/// scheduling order can never matter WITHIN one pipeline. A specialised pipeline
/// failing that would mean dead-code elimination left something genuinely broken, not
/// merely a differently-scheduled but internally-consistent kernel.
#[derive(Debug, Clone)]
pub struct SpecialisationCaseResult {
    /// Material name.
    pub material_name: String,
    /// The [`material_class`] kind of the pipeline the first frame was submitted with.
    pub material_class: u32,
    /// The kind this material has to run.
    pub expected_kind: u32,
    /// What the first, the repeated and the GENERIC frame submitted.
    pub submitted: [SubmittedKey; 3],
    /// Pixels that differed between two dispatches of the SAME specialised pipeline
    /// against identical input -- see this struct's own doc comment. Must be 0 for
    /// [`Self::passed`].
    pub self_determinism_differing_pixels: usize,
    /// Diagnostic only, NOT part of [`Self::passed`]: how many pixels differed between
    /// the GENERIC pipeline and the specialised one, and the largest per-component
    /// difference seen. The rigorous pass/fail gate for this comparison is
    /// `estimator_check::run_specialisation_image_comparison`.
    pub generic_vs_specialised_differing_pixels: usize,
    /// Total number of pixels compared.
    pub total_pixels: usize,
    /// Generic vs specialised max abs diff.
    pub generic_vs_specialised_max_abs_diff: f32,
}

impl SpecialisationCaseResult {
    /// Whether the two specialised frames are bit for bit the same and were submitted alike with
    /// a megakernel of the expected kind, and the third with the GENERIC kind.
    #[must_use]
    pub fn passed(&self) -> bool {
        let [first, again, generic] = &self.submitted;
        self.self_determinism_differing_pixels == 0
            && first == again
            && first.path == FramePath::Megakernel
            && first.pipeline_class & material_class::KIND_MASK == self.expected_kind
            && generic.path == FramePath::Megakernel
            && generic.pipeline_class & material_class::KIND_MASK
                == material_class::GENERIC & material_class::KIND_MASK
    }
}

/// Result of [`run_specialisation_equivalence`].
pub struct SpecialisationEquivalenceResult {
    /// Cases.
    pub cases: Vec<SpecialisationCaseResult>,
}

impl SpecialisationEquivalenceResult {
    /// Whether every case passed and no two cases ran the same class.
    #[must_use]
    pub fn passed(&self) -> bool {
        !self.cases.is_empty()
            && self.cases.iter().all(SpecialisationCaseResult::passed)
            && self.cases.iter().enumerate().all(|(index, case)| {
                self.cases[..index]
                    .iter()
                    .all(|earlier| earlier.material_class != case.material_class)
            })
    }
}

/// Whether the two sums differ in any bit.
fn differs(a: Vec3, b: Vec3) -> bool {
    a.to_array().map(f32::to_bits) != b.to_array().map(f32::to_bits)
}

/// The case of one material: its specialised pipeline twice and GENERIC once over `scene`.
fn specialisation_case(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    spp: u32,
    name: &str,
    expected_kind: u32,
) -> SelfCheck<SpecialisationCaseResult> {
    let num_pixels = (scene.width * scene.height) as usize;
    let class = classify_material(scene.material);
    let mut frame = |class: u32, which: &str| -> SelfCheck<(Vec<Vec3>, SubmittedKey)> {
        let mut accum = vec![Vec3::ZERO; num_pixels];
        let key = submitted_frame(
            renderer,
            scene,
            class,
            spp,
            &mut accum,
            "run_specialisation_equivalence",
            &format!("the {which} {name} frame"),
        )?;
        Ok((accum, key))
    };

    // Self-determinism: the SAME specialised pipeline, dispatched twice against identical
    // input -- must be byte-identical.
    let (run1, first) = frame(class, "first")?;
    let (run2, again) = frame(class, "second")?;
    let self_determinism_differing_pixels = run1
        .iter()
        .zip(&run2)
        .filter(|&(&a, &b)| differs(a, b))
        .count();

    // Diagnostic only: GENERIC vs specialised, same input -- see SpecialisationCaseResult's
    // doc comment for why this is NOT required to be zero. GENERIC with the same
    // oriented-inclusion bit as the specialised class, so the two kernels differ only in the
    // material class.
    let generic_class = material_class::GENERIC | (class & material_class::FEATURE_MASK);
    let (generic, generic_key) = frame(generic_class, "GENERIC")?;
    let mut generic_vs_specialised_differing_pixels = 0usize;
    let mut generic_vs_specialised_max_abs_diff = 0.0f32;
    for (&a, &b) in generic.iter().zip(&run1) {
        if differs(a, b) {
            generic_vs_specialised_differing_pixels += 1;
            generic_vs_specialised_max_abs_diff =
                generic_vs_specialised_max_abs_diff.max((a - b).abs().max_element());
        }
    }

    Ok(SpecialisationCaseResult {
        material_name: name.to_string(),
        material_class: first.pipeline_class & material_class::KIND_MASK,
        expected_kind,
        submitted: [first, again, generic_key],
        self_determinism_differing_pixels,
        generic_vs_specialised_differing_pixels,
        total_pixels: num_pixels,
        generic_vs_specialised_max_abs_diff,
    })
}

/// For each of one representative isotropic, uniaxial, and biaxial built-in material,
/// checks GPU dispatch determinism and records a diagnostic diff count.
///
/// Dispatches that material's specialised pipeline TWICE against identical input (must
/// be byte-identical -- GPU dispatch determinism, see [`SpecialisationCaseResult`]'s doc
/// comment for why that is the right invariant, not GENERIC-vs-specialised bit-identity),
/// and additionally records how many pixels differ against a GENERIC dispatch, purely as
/// a diagnostic.
///
/// Diamond stands in for isotropic, Zircon for uniaxial (largest built-in birefringence),
/// and Alexandrite for biaxial (a populated `beta_ray` band set, exercising the
/// biaxial-only pleochroic absorption path too).
///
/// Renders through the frame loop of [`GpuFrameRenderer::accumulate`] with the audit of
/// [`GpuFrameRenderer::accumulate_observed`] rather than an ad hoc dispatch
/// routine, so this check exercises the SAME chunking/bind/dispatch code
/// [`GpuFrameRenderer::accumulate`] ships, differing only in which pipeline is forced.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// and the material when a render fails.
///
/// # Panics
///
/// If `"Diamond"`, `"Zircon"`, or `"Alexandrite"` is ever removed from
/// [`GemMaterial::all_materials`] -- self-test scaffolding, not a code path a real
/// caller can reach with a name that might legitimately be missing.
pub fn run_specialisation_equivalence(
    renderer: &mut GpuFrameRenderer,
) -> SelfCheck<SpecialisationEquivalenceResult> {
    use crate::geometry::cuts::StandardGemCuts;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height) = (32u32, 32u32);
    let spp = 3u32;
    let environment = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);

    let representative_materials = [
        ("Diamond", material_class::ISOTROPIC),
        ("Zircon", material_class::UNIAXIAL),
        ("Alexandrite", material_class::BIAXIAL),
    ];

    let mut renderer = EnginePins::plain_megakernel(renderer);
    let mut cases = Vec::with_capacity(representative_materials.len());
    for (name, expected_kind) in representative_materials {
        // Bare built-in material, without the `material_for_stone` color scale: only GPU
        // parity matters here.
        let material = GemMaterial::by_name(name).unwrap_or_else(|| {
            panic!("{name:?} is a built-in material in GemMaterial::all_materials()")
        });
        let scene = GpuFrameScene {
            camera: &camera,
            width,
            height,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 8,
            environment,
        };
        cases.push(specialisation_case(
            &mut renderer,
            &scene,
            spp,
            name,
            expected_kind,
        )?);
    }

    drop(renderer);
    Ok(SpecialisationEquivalenceResult { cases })
}
