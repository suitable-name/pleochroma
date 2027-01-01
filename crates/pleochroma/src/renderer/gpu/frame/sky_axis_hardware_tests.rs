//! Hardware tests of the sky axis on the megakernel: it reads the frame's axis from the
//! transport uniform (`GpuTransportParams::sky_axis`). Each test acquires its own renderer
//! through [`renderer_or_skip`](crate::renderer::gpu::merge_tests::renderer_or_skip) (a clean
//! skip without an adapter, a failure with `PLEOCHROMA_REQUIRE_GPU=1`).

use glam::Vec3;

use crate::{
    optics::raytracer::Estimator,
    renderer::{
        frame_scene::FrameScene,
        gpu::merge_tests::renderer_or_skip,
        tilt_fixture::hardware::{
            SIDE, SPP, assert_follows_the_cpu, assert_keeps_the_dome_over_the_table,
        },
    },
};

use super::{GpuFrameRenderer, GpuPipelineKind};

/// The megakernel's sample sums of `scene`, after checking that a chunk was dispatched.
fn megakernel_frame(renderer: &mut GpuFrameRenderer, scene: &FrameScene<'_>) -> Vec<Vec3> {
    let before = renderer.chunks_dispatched();
    let mut accum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
    renderer
        .accumulate(scene, 0, SPP, &mut accum)
        .expect("a small studio frame renders");
    assert!(
        renderer.chunks_dispatched() > before,
        "nothing was dispatched"
    );
    accum
}

/// The renderer on the megakernel with the branching estimator, which names its adapter.
fn megakernel(name: &str) -> Option<GpuFrameRenderer> {
    let mut renderer = renderer_or_skip(name)?;
    renderer.set_estimator(Some(Estimator::Branching));
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    println!("{name}: adapter {}, megakernel", renderer.adapter_label());
    Some(renderer)
}

/// A view tilted by 40 degrees under the Grading tray and in the contrast view,
/// the lighting turned for the camera, follows the CPU tracer. Fails if the kernel measures
/// either lighting from `+y` or the frame's uniform misses the axis.
#[test]
fn a_tilted_frame_matches_the_cpu() {
    let Some(mut renderer) = megakernel("a_tilted_frame_matches_the_cpu") else {
        return;
    };
    assert_follows_the_cpu("megakernel", |scene| megakernel_frame(&mut renderer, scene));
}

/// The same tilted view under the lighting as built keeps the dome over the
/// table, because no engine turns a description by itself.
#[test]
fn an_unturned_tilted_frame_keeps_the_dome_over_the_table() {
    let name = "an_unturned_tilted_frame_keeps_the_dome_over_the_table";
    let Some(mut renderer) = megakernel(name) else {
        return;
    };
    assert_keeps_the_dome_over_the_table("megakernel", |scene| {
        megakernel_frame(&mut renderer, scene)
    });
}
