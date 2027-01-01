//! The divan glue of the GPU host cases. The acceptance and timing logic is
//! `pleochroma::renderer::gpu::bench_measurement`, which `tests/gpu_host_measurement.rs` also runs.

use divan::{Bencher, counter::ItemsCount};
use pleochroma::renderer::gpu::bench_measurement::run_gpu_case;
pub use pleochroma::renderer::gpu::bench_measurement::{
    Buffers, Completion, FrameExpectation, Workload, completed_gpu_pass, measure_setup,
};

/// Runs one case: warm-up, then the iterations that `bencher` repeats.
pub fn bench_gpu(
    bencher: Bencher<'_, '_>,
    case: &str,
    workload: Workload,
    with_half: bool,
    run: impl FnMut(u32, &mut Buffers) -> Result<Completion, String>,
) {
    run_gpu_case(case, workload, with_half, run, |tuples, iteration| {
        bencher
            .counter(ItemsCount::new(tuples))
            .bench_local(iteration);
    });
}
