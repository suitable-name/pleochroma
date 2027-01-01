//! Native GPU test of the sky axis on the event wavefront renderer, which builds its own
//! transport uniform (`accumulate/prepare.rs`, `GpuTransportParams::with_sky_axis_of`).
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::EventWavefrontRenderer;
use crate::renderer::tilt_fixture::hardware::{SIDE, SPP, assert_follows_the_cpu, cpu_total_y};

/// The brightness limit of the event wavefront against the CPU tracer (the concave tool test's).
const MEAN_LIMIT: f64 = 0.03;

/// The sum of Y over a frame.
fn total_y(frame: &[Vec3]) -> f64 {
    frame.iter().map(|v| f64::from(v.y)).sum()
}

/// A view tilted by 40 degrees under the Grading tray and in the contrast view,
/// the lighting turned for the camera, follows the CPU tracer, with the table-up control and the
/// unturned view. Fails if the kernels measure either lighting from `+y` or the chunk's uniform
/// misses the axis.
#[test]
fn a_tilted_frame_matches_the_cpu() {
    let name = "a_tilted_frame_matches_the_cpu";
    let Some(ctx) = crate::renderer::gpu::test_support::context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let adapter = renderer.context().adapter.get_info();
    println!(
        "{name}: adapter {} ({:?}), event wavefront",
        adapter.name, adapter.backend
    );

    // The Y sums of the GPU and the CPU picture of every frame.
    let mut sums = Vec::new();
    assert_follows_the_cpu("event wavefront", |scene| {
        let mut accum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
        pollster::block_on(renderer.accumulate(scene, 0, SPP, &mut accum))
            .expect("a small studio frame renders");
        sums.push((total_y(&accum), cpu_total_y(scene)));
        accum
    });
    // Three frames per lighting: turned, table up, unturned. All of one size, so the limit on
    // the mean brightness is the limit on the sum.
    assert_eq!(sums.len(), 6);
    for (got, cpu) in sums {
        assert!(
            (got - cpu).abs() <= MEAN_LIMIT * cpu,
            "event wavefront {got} against CPU {cpu}"
        );
    }
}
