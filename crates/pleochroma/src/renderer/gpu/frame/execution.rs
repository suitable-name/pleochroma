//! Opt-in facts from a native frame's submitted and synchronized transport chunks.

use crate::optics::raytracer::Estimator;

/// The transport actually submitted for a chunk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FramePath {
    /// A single transport dispatch.
    Megakernel,
    /// Successive bounce stages, in order, including the final bounce cap.
    Staged(Vec<u32>),
    /// The sorted wavefront.
    Sorted,
    /// The legacy wavefront.
    LegacyWavefront,
}

/// One chunk of a completed native frame.
#[derive(Clone, Debug)]
pub struct FrameDispatch {
    /// Selected dispatch path, after fallback decisions.
    pub path: FramePath,
    /// Effective estimator from the uploaded parameters.
    pub estimator: Estimator,
    /// The material specialization used for the dispatch.
    pub pipeline_class: u32,
    /// Number of submitted pixel and sample pairs whose reduction was read back.
    pub tuples: usize,
}

/// Observations published only after the entire frame has completed.
#[derive(Debug, Default)]
pub struct FrameExecution {
    pub(super) chunks: Vec<FrameDispatch>,
}

impl FrameExecution {
    /// The transport chunks that completed, in submission order.
    #[must_use]
    pub fn chunks(&self) -> &[FrameDispatch] {
        &self.chunks
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::{
        geometry::StandardGemCuts,
        optics::{
            GemMaterial,
            raytracer::{Camera, LightingPreset},
        },
        renderer::gpu::{
            GpuFrameRenderer, GpuFrameScene,
            frame::{GpuPipelineKind, SortedSwitch, material_class},
            test_support::context_or_skip,
        },
    };

    #[test]
    fn observed_frame_matches_normal_dispatch_and_clears_after_an_invalid_request() {
        let Some(context) = context_or_skip(
            "observed_frame_matches_normal_dispatch_and_clears_after_an_invalid_request",
        ) else {
            return;
        };
        let mut renderer = GpuFrameRenderer::with_context(context).expect("frame renderer");
        renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
        renderer.set_stage_ends(Some(Vec::new()));
        renderer.set_sorted(SortedSwitch::Off);
        renderer.set_estimator(Some(Estimator::ExitCollection));
        let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("valid camera");
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let scene = GpuFrameScene {
            camera: &camera,
            width: 7,
            height: 5,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 8,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        };
        let mut output = vec![Vec3::ZERO; 35];
        let mut expected = output.clone();
        let mut observed = FrameExecution::default();
        renderer
            .accumulate(&scene, 0, 3, &mut expected)
            .expect("ordinary frame");
        renderer
            .accumulate_observed(&scene, &[], 0, 3, &mut output, &mut observed)
            .expect("observed frame");
        assert!(output.iter().all(|pixel| pixel.is_finite()));
        assert!(output.iter().any(|pixel| pixel.max_element() > 0.0));
        assert_eq!(output, expected);
        assert_eq!(
            observed
                .chunks()
                .iter()
                .map(|chunk| chunk.tuples)
                .sum::<usize>(),
            105
        );
        for chunk in observed.chunks() {
            assert_eq!(chunk.path, FramePath::Megakernel);
            assert_eq!(chunk.estimator, Estimator::ExitCollection);
            assert_eq!(
                chunk.pipeline_class,
                crate::renderer::gpu::frame::classify_material(&material)
            );
            assert_eq!(
                chunk.pipeline_class & material_class::KIND_MASK,
                material_class::ISOTROPIC
            );
        }
        assert!(
            renderer
                .accumulate_observed(&scene, &[], 0, 3, &mut output[..1], &mut observed)
                .is_err()
        );
        assert!(observed.chunks().is_empty());
        assert_eq!(output, expected);
    }
}
