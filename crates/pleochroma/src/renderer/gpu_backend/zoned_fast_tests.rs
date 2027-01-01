//! The fast zoned-opal row of the GPU backend (`gpu` feature): it runs in every regular test run,
//! next to the long rows of `zoned_tests` that stay on request.

use super::{
    GpuAccumulate,
    tests::acquire_or_skip,
    zoned_tests::{assert_channels_close, render_cpu, render_gpu, totals},
};
use crate::{optics::inclusions::InclusionSet, renderer::gpu::zoned_cases::zoned_opal_material};

/// The fast row renders 24 x 24 px at 24 spp, a quarter of the samples of the long rows, so the
/// sampling noise of a total is twice theirs; the bound is twice `ZONED_GPU_VS_CPU_MEAN_REL_TOL`.
/// The fault this row exists for moves the totals by 15 percent and more.
const ZONED_OPAL_FAST_REL_TOL: f64 = 0.06;

/// The zoned Bragg route (`bounce_scatter_sample_zoned_bragg` against
/// `maybe_scatter_oriented_zoned_bragg`) is compared GPU against CPU in every regular run, on a
/// frame small enough to stay under 60 s.
#[test]
fn a_small_zoned_opal_renders_on_the_gpu_like_on_the_cpu_in_every_run() {
    let Some(backend) =
        acquire_or_skip("a_small_zoned_opal_renders_on_the_gpu_like_on_the_cpu_in_every_run")
    else {
        return;
    };
    let size = (24u32, 24u32);
    let width = size.0;
    let spp = 24;
    let whole = 0..width;
    let material = zoned_opal_material();
    assert!(material.gpu_supported());
    let (outcome, gpu) = render_gpu(&backend, &material, size, spp);
    assert_eq!(outcome, GpuAccumulate::Done);
    let cpu = render_cpu(&material, size, spp);
    // The control runs on the GPU only, which is fast: a GPU total equal to the structure-free
    // stone's total says the structure is inert on the GPU.
    let plain_material = zoned_opal_material().with_inclusions(InclusionSet::EMPTY);
    let (plain_outcome, plain_gpu) = render_gpu(&backend, &plain_material, size, spp);
    assert_eq!(plain_outcome, GpuAccumulate::Done);
    println!(
        "small zoned opal totals (X, Y, Z): GPU {:?} vs CPU {:?}; without structure: GPU {:?}",
        totals(&gpu, width, &whole),
        totals(&cpu, width, &whole),
        totals(&plain_gpu, width, &whole),
    );
    assert!(
        gpu.iter().all(|pixel| pixel.is_finite()),
        "a GPU pixel of the small zoned opal is not finite"
    );
    assert_channels_close(
        "small zoned opal",
        ("GPU", totals(&gpu, width, &whole)),
        ("CPU", totals(&cpu, width, &whole)),
        ZONED_OPAL_FAST_REL_TOL,
    );
    assert_ne!(
        totals(&gpu, width, &whole),
        totals(&plain_gpu, width, &whole),
        "the structure must change the zoned opal's render on the GPU"
    );
}
