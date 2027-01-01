//! Guide prepass (depth, normal, facet id and path signature) at two reference indices.
//!
//! `n_d = 0.0` is the plain first-hit capture. `n_d = 1.76` also fills the interior path
//! signature (the `K = 3` TIR walk), the expensive variant the live loop runs on a pose
//! change. Rows are split into per-thread chunks, so thread imbalance shows in these numbers.
//!
//! The plain cases allocate the four output buffers inside the timed call (they include four
//! buffer allocations); the `_into` cases reuse one buffer set, as the live loop does, and
//! time the pass alone.
//!
//! Run: `cargo bench -p pleochroma --bench guide_pass`.

use divan::black_box;
use pleochroma::{
    geometry::{GpuFacetPlane, StandardGemCuts},
    optics::Camera,
    renderer::guide_pass::{
        generate_guide_buffers_into_with_index, generate_guide_buffers_with_index,
    },
};
use std::sync::atomic::AtomicBool;

fn main() {
    divan::main();
}

/// Pose the cut app's default view uses (see the unit tests of the pass).
fn camera() -> Camera {
    Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera")
}

/// One guide pass at `width` x `height` with reference index `n_d`.
fn run(bencher: divan::Bencher, width: u32, height: u32, n_d: f32) {
    let planes: Vec<GpuFacetPlane> = StandardGemCuts::standard_round_brilliant();
    let camera = camera();
    bencher.bench_local(|| {
        black_box(generate_guide_buffers_with_index(
            black_box(width),
            black_box(height),
            black_box(&camera),
            black_box(&planes),
            black_box(n_d),
        ))
    });
}

/// One guide pass into a reused buffer set, so no allocation is timed.
fn run_into(bencher: divan::Bencher, width: u32, height: u32, n_d: f32) {
    let planes: Vec<GpuFacetPlane> = StandardGemCuts::standard_round_brilliant();
    let camera = camera();
    let mut out = generate_guide_buffers_with_index(width, height, &camera, &planes, n_d);
    let never = AtomicBool::new(false);
    bencher.bench_local(|| {
        let finished = generate_guide_buffers_into_with_index(
            black_box(width),
            black_box(height),
            black_box(&camera),
            black_box(&planes),
            black_box(n_d),
            &never,
            &mut out,
        );
        assert!(
            finished,
            "a cancel flag that is never set cannot cancel the pass"
        );
        black_box(&out);
    });
}

/// 800x600, no signature.
#[divan::bench(sample_count = 20)]
fn w800_nd0(bencher: divan::Bencher) {
    run(bencher, 800, 600, 0.0);
}

/// 800x600, path signature (index 1.76, a typical colored corundum or garnet).
#[divan::bench(sample_count = 20)]
fn w800_nd176(bencher: divan::Bencher) {
    run(bencher, 800, 600, 1.76);
}

/// 1920x1080, no signature.
#[divan::bench(sample_count = 10)]
fn w1080p_nd0(bencher: divan::Bencher) {
    run(bencher, 1920, 1080, 0.0);
}

/// 1920x1080, path signature.
#[divan::bench(sample_count = 10)]
fn w1080p_nd176(bencher: divan::Bencher) {
    run(bencher, 1920, 1080, 1.76);
}

/// 800x600, path signature, into a reused buffer set.
#[divan::bench(sample_count = 20)]
fn w800_nd176_into(bencher: divan::Bencher) {
    run_into(bencher, 800, 600, 1.76);
}

/// 1920x1080, path signature, into a reused buffer set.
#[divan::bench(sample_count = 10)]
fn w1080p_nd176_into(bencher: divan::Bencher) {
    run_into(bencher, 1920, 1080, 1.76);
}
