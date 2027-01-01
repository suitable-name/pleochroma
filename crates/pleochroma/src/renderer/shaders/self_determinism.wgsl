// GPU self-determinism self-test kernel, driven by `renderer::gpu::determinism_check`. Not a
// physics kernel.
//
// Shows the pattern real GPU kernels must use: each thread owns one output slot and sums into it
// in a sequential, in-thread loop, with neither floating-point atomic addition nor cross-thread
// reduction. The loop sums in the same order on every run. A separate atomic counter audits each
// output write.
//
// The per-sample term comes from the RNG in `rng_equivalence.wgsl`, only to give realistic float
// work. The determinism does not depend on it.

struct Params {
    num_pixels: u32,
    num_samples: u32,
    _pad0: u32,
    _pad1: u32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read_write> out_sums: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> write_counts: array<atomic<u32>>;

fn write_sum(pixel: u32, sum: f32) {
    // Atomics only audit the final store. The accumulation above it is thread-local.
    atomicStore(&out_sums[pixel], bitcast<u32>(sum));
    atomicAdd(&write_counts[pixel], 1u);
}

fn hash_u32(x_in: u32) -> u32 {
    var x = x_in;
    x = x * 0x85ebca6bu;
    x = x ^ (x >> 13u);
    x = x * 0xc2b2ae35u;
    x = x ^ (x >> 16u);
    return x;
}

const LARGEST_BELOW_ONE: f32 = 0.99999994;

fn below_one(x: f32) -> f32 {
    return select(LARGEST_BELOW_ONE, x, x < LARGEST_BELOW_ONE);
}

// optics::raytracer::sampling::unit_from_u32.
fn unit_from_u32(h: u32) -> f32 {
    return below_one(f32(h) / 4294967295.0);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let pixel = gid.x;
    if (pixel >= params.num_pixels) {
        return;
    }

    var sum: f32 = 0.0;
    for (var s: u32 = 0u; s < params.num_samples; s = s + 1u) {
        let seed = hash_u32((pixel * 0x9e3779b9u) ^ (s * 0x85ebca6bu));
        let v = unit_from_u32(hash_u32(seed));
        // Sequential per-thread accumulation, see the header.
        sum = sum + v;
    }
    write_sum(pixel, sum);
}
