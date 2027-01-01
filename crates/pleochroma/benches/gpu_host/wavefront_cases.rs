//! The event wavefront cases and the sorted and legacy wavefront cases of `gpu_host`.

use divan::Bencher;

use super::{
    Engine, FrameCase, WavefrontCase, carve_tools, diamond, run_frames, run_wavefront, topaz,
};

/// The event wavefront on a frame where the stone is small and the bounce cap is 4.
///
/// Most rays miss the stone and end in the first round. A kernel whose flag is
/// clear dispatches no workgroup, so a dispatch over dead rays costs no pass over the ray slots.
/// With 4 bounces a chunk needs about 50 dispatches. This case is the short-cap reference of
/// `wavefront_small_stone_bounces_64`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_small_stone_bounces_4(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_small_stone_bounces_4",
        &WavefrontCase {
            distance: 12.0,
            max_bounces: 4,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront on the same small-stone frame with a bounce cap of 64.
///
/// About 770 dispatches and 66 submits per chunk, though only a few percent of
/// the rays are alive after the first rounds. A kernel whose flag is clear dispatches no
/// workgroup, so the later rounds cost their dispatch and submit overhead, not a pass over the
/// ray slots.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_small_stone_bounces_64(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_small_stone_bounces_64",
        &WavefrontCase {
            distance: 12.0,
            max_bounces: 64,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront on a frame the stone fills, with a bounce cap of 64.
///
/// The reference with most rays alive for many rounds: few dispatches have a clear
/// flag here, so it is the control of the small-stone 64-bounce case.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_full_stone_bounces_64(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_full_stone_bounces_64",
        &WavefrontCase {
            max_bounces: 64,
            ..WavefrontCase::new(diamond())
        },
    );
}

/// The event wavefront: 16 samples as 16 calls of one sample each on a 64x64 frame.
///
/// Each call packs the planes and hashes them; the bind groups of the kernels and
/// the reduction are built once for a scene and kept across calls. The mobile backend works this
/// way. Against `wavefront_1_call_spp16` the difference is the per-call cost times
/// fifteen.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_16_calls_spp1(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_16_calls_spp1",
        &WavefrontCase {
            spp: 1,
            calls: 16,
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// The event wavefront: the same 16 samples as one call on a 64x64 frame.
///
/// The reference for `wavefront_16_calls_spp1`: one call pays the per-call
/// cost once.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_1_call_spp16(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_1_call_spp16",
        &WavefrontCase {
            spp: 16,
            calls: 1,
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// As `wavefront_16_calls_spp1`, for a stone carved with eight tools.
///
/// The tools ride in the plane binding, so every call also packs and hashes the
/// planes with the tool records, so this case pays more per call than the convex one.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_16_calls_spp1_with_tools(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_16_calls_spp1_with_tools",
        &WavefrontCase {
            spp: 1,
            calls: 16,
            tools: carve_tools(),
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// As `wavefront_1_call_spp16`, for a stone carved with eight tools.
///
/// The reference for `wavefront_16_calls_spp1_with_tools`.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn wavefront_1_call_spp16_with_tools(bencher: Bencher) {
    run_wavefront(
        bencher,
        "wavefront_1_call_spp16_with_tools",
        &WavefrontCase {
            spp: 16,
            calls: 1,
            tools: carve_tools(),
            ..WavefrontCase::per_call(diamond())
        },
    );
}

/// The sorted wavefront on a biaxial stone (Topaz).
///
/// The front kernel and the arm kernel of every bounce each run the hoist of the
/// per-ray constants, two full dispersion and absorption evaluations for eight channels per
/// bounce, and a biaxial stone makes them dearest, so this case measures that hoist on the
/// dearest stone. The sorted engine is pinned, but a device that declines it runs the megakernel
/// instead.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn sorted_biaxial(bencher: Bencher) {
    run_frames(
        bencher,
        "sorted_biaxial",
        &FrameCase::new(topaz(), Engine::Sorted).wavefront(),
    );
}

/// The sorted wavefront on an isotropic stone (Diamond).
///
/// The reference for `sorted_biaxial`: the same hoist runs per bounce with
/// less to evaluate.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn sorted_isotropic(bencher: Bencher) {
    run_frames(
        bencher,
        "sorted_isotropic",
        &FrameCase::new(diamond(), Engine::Sorted).wavefront(),
    );
}

/// The legacy bounce wavefront on a biaxial stone (Topaz).
///
/// The bounce kernel reads the observer direction from the spare lanes of the ray
/// record; only the generate kernel builds a camera ray (random draws, jitter, wavelengths). The
/// legacy wavefront runs `Branching` only.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn legacy_wavefront_biaxial(bencher: Bencher) {
    run_frames(
        bencher,
        "legacy_wavefront_biaxial",
        &FrameCase::new(topaz(), Engine::LegacyWavefront).wavefront(),
    );
}

/// The legacy bounce wavefront on an isotropic stone (Diamond).
///
/// The reference for `legacy_wavefront_biaxial`; the observer read is the
/// same, so the difference between the two is the stone's own work.
#[divan::bench(sample_size = 1, sample_count = 10)]
fn legacy_wavefront_isotropic(bencher: Bencher) {
    run_frames(
        bencher,
        "legacy_wavefront_isotropic",
        &FrameCase::new(diamond(), Engine::LegacyWavefront).wavefront(),
    );
}
