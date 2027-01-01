//! The out-of-memory retirement hardware test of the frame renderer, a child of
//! `gpu_hardware_tests` (it shares that file's scene fixture and skip rule): it needs a real
//! adapter and skips without one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use glam::Vec3;

use super::{
    super::{
        FLOATS_PER_TUPLE, GpuFrameError, GpuFrameRenderer, GpuFrameScene, SortedSettings,
        SortedSwitch, equivalence::EnginePins, failure::GrowingEngine,
    },
    tiny_scene_material,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{Camera, LightingPreset},
    renderer::gpu::merge_tests::renderer_or_skip,
};

/// An out-of-memory error recorded on the chunk that grew the sorted pool declines the
/// frame and retires that engine for the renderer, and the next frame is the plain megakernel's,
/// bit for bit; the same error on a chunk that grew nothing declines the frame and keeps the
/// engine. The error enters at the chunk boundary (`test_oom_at_chunk`), so the growth mark of
/// `ensure_chunk_engine`, the reset of `begin_chunk` and the settling in `accumulate_turn` are
/// what decide.
#[test]
fn an_out_of_memory_chunk_retires_the_sorted_engine_that_grew_and_only_then() {
    use crate::optics::raytracer::Estimator;

    let name = "an_out_of_memory_chunk_retires_the_sorted_engine_that_grew_and_only_then";
    let Some(mut victim) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut plain) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut probe) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = tiny_scene_material();
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    victim.set_sorted(SortedSwitch::On(SortedSettings::with_pool(
        256 * 1024 * 1024,
    )));
    victim.set_stage_ends(Some(Vec::new()));
    victim.set_estimator(Some(Estimator::Branching));
    probe.set_sorted(SortedSwitch::On(SortedSettings::with_pool(
        256 * 1024 * 1024,
    )));
    probe.set_stage_ends(Some(Vec::new()));
    probe.set_estimator(Some(Estimator::Branching));
    probe.set_chunk_budget_bytes(100 * FLOATS_PER_TUPLE * size_of::<f32>());
    let try_render = |renderer: &mut GpuFrameRenderer| {
        let mut accum = vec![Vec3::ZERO; 256];
        renderer
            .accumulate(&scene, 0, 2, &mut accum)
            .map(|()| accum)
    };

    // A chunk that grew the sorted pool and then ran out of memory retires the engine.
    victim.test_oom_at_chunk = Some(0);
    assert!(
        matches!(try_render(&mut victim), Err(GpuFrameError::Declined(_))),
        "an out-of-memory chunk must decline the frame, not lose the device"
    );
    assert!(!victim.engine_memory.allows(GrowingEngine::Sorted));
    assert!(!victim.poisoned, "a declined frame does not poison");

    let mut plain = EnginePins::plain_megakernel(&mut plain);
    let got = try_render(&mut victim).expect("the frame after the retirement renders");
    let want = try_render(&mut plain).expect("the plain frame renders");
    let same = got
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(
        same,
        "the frame after the retirement differs from the plain megakernel's"
    );

    // A chunk that grew nothing leaves the engine in use: render until the pool stops growing,
    // then fail the second chunk of a frame.
    let mut settled = None;
    for _ in 0..8 {
        try_render(&mut probe).expect("the multi-chunk frame renders");
        let now = probe.sorted_pool_slots();
        if now == settled {
            break;
        }
        settled = now;
    }
    assert!(settled.is_some(), "the sorted pool was never made");
    assert_eq!(probe.sorted_pool_slots(), settled, "the pool kept growing");
    probe.test_oom_at_chunk = Some(1);
    assert!(
        matches!(try_render(&mut probe), Err(GpuFrameError::Declined(_))),
        "an out-of-memory chunk must decline the frame, not lose the device"
    );
    assert!(
        probe.test_oom_at_chunk.is_none(),
        "the frame must have a second chunk, where the seam fires"
    );
    assert!(
        probe.engine_memory.allows(GrowingEngine::Sorted),
        "a chunk that grew nothing must not retire the engine"
    );
    assert!(!probe.poisoned);
}
