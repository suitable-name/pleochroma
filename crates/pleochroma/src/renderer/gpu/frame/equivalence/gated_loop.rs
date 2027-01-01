//! The gated-loop equivalence check: the gated megakernel against the ungated one. Unit tests
//! only; it is not part of the `gpu_equivalence_harness`.

use glam::Vec3;

use super::EnginePins;
use crate::{
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::gpu::frame::{GpuFrameScene, classify_material, renderer::GpuFrameRenderer},
};

/// Result of [`run_gated_loop_equivalence`].
pub struct GatedLoopEquivalenceResult {
    /// Pixels that differed between two dispatches of the gated pipeline (must be 0).
    pub gated_determinism_differing_pixels: usize,
    /// Pixels with a component that differs between the gated and the ungated pipeline by more
    /// than rounding ([`Self::COMPONENT_RELATIVE_TOLERANCE`]).
    ///
    /// Both runs share the same draws, so only a random decision that compiler rounding tipped
    /// over may separate them by more than that; such flips are rare.
    pub gated_vs_ungated_differing_pixels: usize,
    /// Diagnostic only, NOT part of [`Self::passed`]: pixels whose bits differ at all.
    ///
    /// The two kernels are compiled from different code (the gated loop inlines the arms in
    /// another place), so the driver may round them differently, as it does GENERIC and the
    /// specialised kernels (see `SpecialisationCaseResult`).
    pub gated_vs_ungated_bitwise_differing_pixels: usize,
    /// Largest absolute component difference between the gated and the ungated image.
    pub gated_vs_ungated_max_abs_diff: f32,
    /// Summed luminance of the ungated image.
    pub ungated_total: f32,
    /// Summed luminance of the gated image.
    pub gated_total: f32,
    /// Total number of pixels compared.
    pub total_pixels: usize,
}

impl GatedLoopEquivalenceResult {
    /// Largest share of pixels (1 in 20) that rounding flips may move.
    pub const MAX_DIFFERING_FRACTION_DENOMINATOR: usize = 20;
    /// Largest relative difference of the two frame totals.
    pub const MAX_TOTAL_RELATIVE_DIFF: f32 = 0.01;
    /// Relative component difference up to which a pixel counts as equal: far above compiler
    /// rounding, far below a flipped random decision of one of its samples.
    pub const COMPONENT_RELATIVE_TOLERANCE: f32 = 1e-3;
    /// Absolute floor of that tolerance, for components near zero.
    pub const COMPONENT_ABSOLUTE_TOLERANCE: f32 = 1e-6;

    /// Whether the gated loop is deterministic and agrees with the ungated one within the bound.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.gated_determinism_differing_pixels == 0
            && self.gated_vs_ungated_differing_pixels * Self::MAX_DIFFERING_FRACTION_DENOMINATOR
                <= self.total_pixels
            && self.ungated_total > 0.0
            && (self.gated_total - self.ungated_total).abs()
                <= Self::MAX_TOTAL_RELATIVE_DIFF * self.ungated_total
    }
}

/// Renders one uniaxial stone through the gated and the ungated production megakernel.
///
/// The two runs share the same draws, so the image must be the same up to compiler
/// rounding. The gated pipeline is dispatched twice as a determinism gate (bitwise), then the
/// ungated one once, and the pixels that differ by more than rounding are counted (the bitwise
/// count is reported as a diagnostic). Both pipelines are built directly
/// ([`GpuFrameRenderer::build_specialised_pipeline`]), independent of
/// `PLEOCHROMA_STAGED` and `PLEOCHROMA_SORTED`; the renderer's cached
/// pipeline for the class is dropped afterwards so the next frame builds the one the switch asks
/// for.
///
/// # Panics
///
/// Panics if `"Zircon"` is ever removed from [`GemMaterial::all_materials`], or if the scene
/// is not GPU-supported (self-test scaffolding).
#[must_use]
pub fn run_gated_loop_equivalence(renderer: &mut GpuFrameRenderer) -> GatedLoopEquivalenceResult {
    use crate::geometry::cuts::StandardGemCuts;

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height) = (32u32, 32u32);
    let spp = 3u32;
    let num_pixels = (width * height) as usize;
    let material = GemMaterial::by_name("Zircon").expect("Zircon is a built-in material");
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
    // Always the plain megakernel, whatever `PLEOCHROMA_STAGED` or `PLEOCHROMA_SORTED` say:
    // the staged kernel and the sorted wavefront would ignore the pipelines swapped in below.
    // The caller's switches are restored when the guard drops, also on a panic below.
    let mut renderer = EnginePins::plain_megakernel(renderer);
    let render = |renderer: &mut GpuFrameRenderer, gated: bool| {
        let pipeline = renderer.build_specialised_pipeline(class, gated);
        renderer.pipelines_specialised.insert(class, pipeline);
        let mut accum = vec![Vec3::ZERO; num_pixels];
        renderer
            .accumulate_via_pipeline(&scene, class, 0, spp, &mut accum, None)
            .expect("Zircon is GPU-supported under the studio rig");
        accum
    };
    let gated_1 = render(&mut renderer, true);
    let gated_2 = render(&mut renderer, true);
    let ungated = render(&mut renderer, false);
    renderer.pipelines_specialised.remove(&class);
    drop(renderer);

    let differs = |a: &Vec3, b: &Vec3| {
        a.to_array()
            .iter()
            .zip(b.to_array().iter())
            .any(|(x, y)| x.to_bits() != y.to_bits())
    };
    let gated_determinism_differing_pixels = gated_1
        .iter()
        .zip(&gated_2)
        .filter(|(a, b)| differs(a, b))
        .count();
    let beyond_rounding = |a: &Vec3, b: &Vec3| {
        a.to_array().iter().zip(b.to_array().iter()).any(|(x, y)| {
            (x - y).abs()
                > GatedLoopEquivalenceResult::COMPONENT_RELATIVE_TOLERANCE.mul_add(
                    x.abs().max(y.abs()),
                    GatedLoopEquivalenceResult::COMPONENT_ABSOLUTE_TOLERANCE,
                )
        })
    };
    let mut gated_vs_ungated_differing_pixels = 0usize;
    let mut gated_vs_ungated_bitwise_differing_pixels = 0usize;
    let mut gated_vs_ungated_max_abs_diff = 0.0f32;
    for (a, b) in gated_1.iter().zip(&ungated) {
        if differs(a, b) {
            gated_vs_ungated_bitwise_differing_pixels += 1;
            gated_vs_ungated_max_abs_diff =
                gated_vs_ungated_max_abs_diff.max((*a - *b).abs().max_element());
        }
        if beyond_rounding(a, b) {
            gated_vs_ungated_differing_pixels += 1;
        }
    }
    GatedLoopEquivalenceResult {
        gated_determinism_differing_pixels,
        gated_vs_ungated_differing_pixels,
        gated_vs_ungated_bitwise_differing_pixels,
        gated_vs_ungated_max_abs_diff,
        ungated_total: ungated.iter().map(|p| p.y).sum(),
        gated_total: gated_1.iter().map(|p| p.y).sum(),
        total_pixels: num_pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::run_gated_loop_equivalence;
    use crate::renderer::gpu::merge_tests::renderer_or_skip;

    #[test]
    fn the_gated_loop_agrees_with_the_ungated_loop() {
        let Some(mut renderer) = renderer_or_skip("the_gated_loop_agrees_with_the_ungated_loop")
        else {
            return;
        };
        let result = run_gated_loop_equivalence(&mut renderer);
        assert!(
            result.passed(),
            "gated determinism diff {}, gated vs ungated {} of {} pixels beyond rounding ({} differ bitwise, max abs {}), totals {} vs {}",
            result.gated_determinism_differing_pixels,
            result.gated_vs_ungated_differing_pixels,
            result.total_pixels,
            result.gated_vs_ungated_bitwise_differing_pixels,
            result.gated_vs_ungated_max_abs_diff,
            result.gated_total,
            result.ungated_total
        );
    }
}
