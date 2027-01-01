//! Cost of one A-Trous denoise per frame size, with and without the path signature.
//!
//! The guides come from the real guide pass on a round brilliant. The color is
//! deterministic synthetic noise at 16 spp, so the edge-stopping terms do real work. The
//! "sig" variants add the path signature (`n_d = 1.76`). One persistent [`AtrousDenoiser`]
//! is reused across iterations, as in the live loop. The 4K case shows the cost at the largest
//! frame, and the `_2_passes` case the cost of a shorter pass chain (`num_passes = 2`).
//!
//! Run: `cargo bench -p pleochroma --bench denoise`.

use divan::black_box;
use glam::Vec3;
use pleochroma::{
    geometry::StandardGemCuts,
    optics::Camera,
    renderer::{
        denoise::{AtrousDenoiser, AtrousParams, GBuffers},
        guide_pass::generate_guide_buffers_with_index,
    },
};

fn main() {
    divan::main();
}

/// Deterministic noisy color: xorshift32 per pixel, values in `0.0..2.0` per channel.
fn noisy_color(len: usize) -> Vec<Vec3> {
    let mut state = 0x9e37_79b9_u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f32::from(u16::try_from(state >> 16).unwrap_or(0)) / 32768.0
    };
    (0..len)
        .map(|_| Vec3::new(next(), next(), next()))
        .collect()
}

/// Denoises `width` x `height` repeatedly; `use_sig` passes the path signature.
fn run(bencher: divan::Bencher, width: u32, height: u32, use_sig: bool) {
    run_with_passes(
        bencher,
        width,
        height,
        use_sig,
        AtrousParams::default().num_passes,
    );
}

/// [`run`] with an explicit number of A-Trous passes.
fn run_with_passes(
    bencher: divan::Bencher,
    width: u32,
    height: u32,
    use_sig: bool,
    num_passes: u32,
) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.60, 0.45, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let n_d = if use_sig { 1.76 } else { 0.0 };
    let guide = generate_guide_buffers_with_index(width, height, &camera, &planes, n_d);
    let color = noisy_color(width as usize * height as usize);
    let inputs = GBuffers {
        color: &color,
        depth: &guide.depth,
        normal: &guide.normal,
        facet_id: &guide.facet_id,
        path_sig: use_sig.then_some(guide.path_sig.as_slice()),
        width: width as usize,
        height: height as usize,
        spp: 16,
    };
    let params = AtrousParams {
        num_passes,
        ..AtrousParams::default()
    };
    let mut denoiser = AtrousDenoiser::new();
    let mut out = Vec::new();
    bencher.bench_local(|| {
        denoiser.denoise_into(black_box(&inputs), black_box(&params), &mut out);
        black_box(&out);
    });
}

/// 800x600, no signature.
#[divan::bench(sample_count = 15)]
fn w800(bencher: divan::Bencher) {
    run(bencher, 800, 600, false);
}

/// 800x600, with the path signature.
#[divan::bench(sample_count = 15)]
fn w800_sig(bencher: divan::Bencher) {
    run(bencher, 800, 600, true);
}

/// 1920x1080, no signature.
#[divan::bench(sample_count = 8)]
fn w1080p(bencher: divan::Bencher) {
    run(bencher, 1920, 1080, false);
}

/// 1920x1080, with the path signature.
#[divan::bench(sample_count = 8)]
fn w1080p_sig(bencher: divan::Bencher) {
    run(bencher, 1920, 1080, true);
}

/// 3840x2160, no signature.
#[divan::bench(sample_count = 5)]
fn w4k(bencher: divan::Bencher) {
    run(bencher, 3840, 2160, false);
}

/// 1920x1080, no signature, 2 passes instead of the default 5.
#[divan::bench(sample_count = 8)]
fn w1080p_2_passes(bencher: divan::Bencher) {
    run_with_passes(bencher, 1920, 1080, false, 2);
}
