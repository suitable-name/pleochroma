//! A pass split between the processor and the card, without a card.

use super::*;
use crate::{
    bridge::render_thread::{
        pass_end::PassDecline,
        test_materials::broken,
    },
    harness_support::refuse_next_thread,
};
use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::{GemMaterial, MaterialProblem},
        raytracer::{
            Camera, DEFAULT_FOV_DEG, LightingPreset, surface::SurfaceScene,
            transport::PreparedMaterialError,
        },
    },
};

const PIXELS: usize = 8 * 8;

/// The buffers of one pass of the 8 x 8 frame, zeroed as a pass gets them.
#[derive(Debug, PartialEq)]
struct Buffers {
    accum: Vec<Vec3>,
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet: Vec<i32>,
}

impl Buffers {
    fn new() -> Self {
        Self {
            accum: vec![Vec3::ZERO; PIXELS],
            depth: vec![0.0; PIXELS],
            normal: vec![Vec3::ZERO; PIXELS],
            facet: vec![0; PIXELS],
        }
    }

    fn outputs(&mut self) -> FrameOutputs<'_> {
        FrameOutputs {
            accum: &mut self.accum,
            depth: &mut self.depth,
            normal: &mut self.normal,
            facet_id: &mut self.facet,
        }
    }
}

/// Runs `run` on four samples of the round brilliant in `material`.
fn with_split_frame<R>(material: &GemMaterial, run: impl FnOnce(&BackendFrame<'_>) -> R) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, DEFAULT_FOV_DEG).expect("a valid camera");
    run(&BackendFrame {
        width: 8,
        height: 8,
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
        material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: 4,
        sample_offset: 0,
        scene_generation: None,
    })
}

fn spinel() -> GemMaterial {
    GemMaterial::by_name("Spinel").expect("a built-in material")
}

/// The processor's tracer alone over the `(first sample, count)` ranges, in that order.
fn cpu_reference(frame: &BackendFrame<'_>, ranges: &[(u32, u32)]) -> Buffers {
    let mut buffers = Buffers::new();
    for &(first, count) in ranges {
        let mut outputs = buffers.outputs();
        let (accum, guides) = outputs.split();
        let part = BackendFrame {
            sample_offset: first,
            spp: count,
            ..*frame
        };
        let traced = render_frame_scanlines_cancellable(
            &part,
            (accum, Some(guides)),
            &AtomicBool::new(false),
        );
        assert!(matches!(traced, PassEnd::Done(_)), "the reference is traced");
    }
    buffers
}

/// One pass with a card share of two samples on a disabled backend.
fn split_pass(
    frame: &BackendFrame<'_>,
    cancelled: bool,
) -> (PassEnd, Buffers, HybridPacing, ViewportGpu) {
    let mut backend = ViewportGpu::without_card();
    let mut hybrid = HybridPacing::new();
    let mut buffers = Buffers::new();
    let end = hybrid_frame(
        &mut backend,
        frame,
        &mut buffers.outputs(),
        &mut hybrid,
        2,
        &AtomicBool::new(cancelled),
    );
    (end, buffers, hybrid, backend)
}

/// A refused thread costs time, not samples, and says nothing against the card.
#[test]
fn a_refused_gpu_half_is_traced_by_the_processor() {
    with_split_frame(&spinel(), |frame| {
        let fault = refuse_next_thread("live-gpu-half");
        let (end, buffers, hybrid, backend) = split_pass(frame, false);
        assert!(fault.reached());
        assert_eq!(end, PassEnd::Done(()));
        assert_eq!(buffers, cpu_reference(frame, &[(2, 2), (0, 2)]));
        assert!(!hybrid.gpu_dead);
        assert!(!backend.card.retired);
        assert_eq!(backend.status_message(), None);
    });
}

/// The two halves only count together, and a declined card is remembered.
#[test]
fn each_end_of_the_cpu_half_ends_the_split_pass() {
    with_split_frame(&spinel(), |frame| {
        let (end, buffers, hybrid, _) = split_pass(frame, false);
        assert_eq!(end, PassEnd::Done(()));
        assert_eq!(buffers, cpu_reference(frame, &[(2, 2), (0, 2)]));
        assert!(hybrid.gpu_dead);

        let (end, ..) = split_pass(frame, true);
        assert_eq!(end, PassEnd::Cancelled);
    });
    with_split_frame(&broken(), |frame| {
        let (end, ..) = split_pass(frame, false);
        assert_eq!(
            end,
            PassEnd::Declined(PassDecline::Material(PreparedMaterialError::Material(
                MaterialProblem::Birefringence
            )))
        );
    });
}

/// The processor's half of a split pass writes no guide, so the guides of a pass are those of
/// the card's range.
#[test]
fn a_split_pass_leaves_the_guides_to_the_card_half() {
    with_split_frame(&spinel(), |frame| {
        let (_, buffers, ..) = split_pass(frame, false);
        let card_range = cpu_reference(frame, &[(0, 2)]);
        assert_eq!(buffers.depth, card_range.depth);
        assert_eq!(buffers.normal, card_range.normal);
        assert_eq!(buffers.facet, card_range.facet);
    });
}
