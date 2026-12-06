//! GPU parity of the record decode of phase B (`gpu` feature, adapter needed).
//!
//! A record stores its weights and its direction step as half-precision pairs and its direction as
//! an octahedral code. `phase_b.wgsl` reads them with `unpack2x16float` and `pcb_oct_decode`; the
//! CPU twins are `record::f16_bits_to_f32` and `record::oct_decode`. The doc comments of those
//! twins claim that the two agree. This test runs a probe kernel on the device and compares:
//!
//! - the f16 decode over all 65536 bit patterns, bit for bit (a NaN matches any NaN);
//! - `pcb_unpack_oct` and `pcb_oct_decode` over a 256 x 256 lattice of codes, once as stored and
//!   once shifted by an offset that leaves the square, so the reflection branch runs as well.
//!
//! The probe is appended to the phase B unit here, in the test: the shipped shader is untouched.

use glam::Vec2;

use crate::renderer::{
    gpu::{GpuContext, compute, path_cache::phase_b_source, test_support::context_or_skip},
    path_cache::record::{f16_bits_to_f32, oct_decode, oct_unpack},
};

/// The binding of the probe's output, outside every shipped unit (the beam units end at 208).
const PROBE_BINDING: u32 = 230;

/// The probe's entry point.
const PROBE_ENTRY: &str = "pcb_probe_main";

/// Probe invocations: one per f16 bit pattern, and one per code of the 256 x 256 lattice.
const CASES: usize = 65_536;

/// Words the probe writes per invocation: two f16 decodes, then two directions of three.
const WORDS_PER_CASE: usize = 8;

/// The shift of the second oct decode: past the edge in both axes, so the position is mirrored.
const OCT_SHIFT: Vec2 = Vec2::new(0.6, -0.45);

/// Largest allowed difference of one component of a decoded unit direction.
///
/// Both sides run the same operations in the same order (the unpack, the reflection and the sign
/// selection are exact in f32), so the only difference is the final normalize: the CPU multiplies
/// by a reciprocal square root, the shader divides by `length`. Each of those is within a few ulps
/// (1 ulp of a unit vector is 1.2e-7), so about 6 ulps is the honest worst case. 4e-6 is 30 ulps:
/// loose enough for any driver's `sqrt` and division, far below the 1.5e-5 step of a 16-bit code,
/// and a wrong branch or a wrong sign is off by O(1).
const OCT_TOLERANCE: f32 = 4.0e-6;

/// The probe kernel, appended to the phase B unit.
///
/// Invocation `i` decodes the f16 pair (`i`, `65535 - i`) and the oct code
/// (`(i & 255) * 257`, `(i >> 8) * 257`), which spans the 16-bit range of both axes.
const PROBE_WGSL: &str = r"
@group(0) @binding(230) var<storage, read_write> pcb_probe_out: array<u32>;

@compute @workgroup_size(64)
fn pcb_probe_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= 65536u) {
        return;
    }
    let pair = unpack2x16float(i | ((65535u - i) << 16u));
    let base = i * 8u;
    pcb_probe_out[base + 0u] = bitcast<u32>(pair.x);
    pcb_probe_out[base + 1u] = bitcast<u32>(pair.y);
    let word = ((i & 255u) * 257u) | (((i >> 8u) * 257u) << 16u);
    let p = pcb_unpack_oct(word);
    let plain = pcb_oct_decode(p);
    let shifted = pcb_oct_decode(p + vec2<f32>(0.6, -0.45));
    pcb_probe_out[base + 2u] = bitcast<u32>(plain.x);
    pcb_probe_out[base + 3u] = bitcast<u32>(plain.y);
    pcb_probe_out[base + 4u] = bitcast<u32>(plain.z);
    pcb_probe_out[base + 5u] = bitcast<u32>(shifted.x);
    pcb_probe_out[base + 6u] = bitcast<u32>(shifted.y);
    pcb_probe_out[base + 7u] = bitcast<u32>(shifted.z);
}
";

/// Runs the probe and returns its `CASES * WORDS_PER_CASE` output words.
fn run_probe(ctx: &GpuContext) -> Vec<u32> {
    let source = format!("{}\n{PROBE_WGSL}", phase_b_source());
    let out = compute::zeroed_buffer::<u32>(
        &ctx.device,
        "path cache decode probe out",
        CASES * WORDS_PER_CASE,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline = compute::create_compute_pipeline(&ctx.device, PROBE_ENTRY, &source, PROBE_ENTRY);
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "path cache decode probe bind group",
        &pipeline,
        &[(PROBE_BINDING, &out)],
    );
    let workgroups = u32::try_from(CASES.div_ceil(64)).expect("the workgroup count fits in u32");
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    );
    compute::readback(&ctx.device, &ctx.queue, &out, CASES * WORDS_PER_CASE)
}

/// Whether two decoded halves are the same value: equal bits, or both NaN.
fn same_half(gpu: f32, cpu: f32) -> bool {
    (gpu.is_nan() && cpu.is_nan()) || gpu.to_bits() == cpu.to_bits()
}

/// The first eight bit patterns whose decode differs, as text, and how many differ in all.
fn f16_mismatches(out: &[u32]) -> (Vec<String>, usize) {
    let mut shown = Vec::new();
    let mut count = 0_usize;
    for bits in 0..=u16::MAX {
        let base = usize::from(bits) * WORDS_PER_CASE;
        // The probe pairs the pattern `bits` (low half) with `65535 - bits` (high half).
        let checks = [
            (bits, f32::from_bits(out[base])),
            (u16::MAX - bits, f32::from_bits(out[base + 1])),
        ];
        for (pattern, gpu) in checks {
            let cpu = f16_bits_to_f32(pattern);
            if !same_half(gpu, cpu) {
                count += 1;
                if shown.len() < 8 {
                    shown.push(format!(
                        "{pattern:#06x}: GPU {:#010x}, CPU {:#010x}",
                        gpu.to_bits(),
                        cpu.to_bits()
                    ));
                }
            }
        }
    }
    (shown, count)
}

/// The decoded direction of words `at..at + 3`.
fn direction_at(out: &[u32], at: usize) -> [f32; 3] {
    [0, 1, 2].map(|k| f32::from_bits(out[at + k]))
}

/// The worst component error of both oct decodes over the lattice, and the cases above
/// [`OCT_TOLERANCE`].
fn oct_worst(out: &[u32]) -> (f32, usize) {
    let mut worst = 0.0_f32;
    let mut over = 0_usize;
    for cy in 0..=255_u16 {
        for cx in 0..=255_u16 {
            let case = usize::from(cy) * 256 + usize::from(cx);
            let base = case * WORDS_PER_CASE;
            let p = oct_unpack([cx * 257, cy * 257]);
            let cpu_plain = oct_decode(p).to_array();
            let cpu_shifted = oct_decode(p + OCT_SHIFT).to_array();
            let pairs = [
                (direction_at(out, base + 2), cpu_plain),
                (direction_at(out, base + 5), cpu_shifted),
            ];
            for (gpu, cpu) in pairs {
                for (g, c) in gpu.into_iter().zip(cpu) {
                    let error = (g - c).abs();
                    worst = worst.max(error);
                    // A NaN error (a NaN on either side) counts as over.
                    if error.is_nan() || error > OCT_TOLERANCE {
                        over += 1;
                    }
                }
            }
        }
    }
    (worst, over)
}

#[test]
fn the_gpu_record_decode_matches_the_cpu_twin() {
    let Some(ctx) = context_or_skip("the_gpu_record_decode_matches_the_cpu_twin") else {
        return;
    };
    let out = run_probe(&ctx);
    assert_eq!(out.len(), CASES * WORDS_PER_CASE);

    let (shown, count) = f16_mismatches(&out);
    assert_eq!(
        count,
        0,
        "the f16 decode differs from `f16_bits_to_f32` for {count} of {} patterns, first: {shown:?}",
        2 * CASES
    );

    let (worst, over) = oct_worst(&out);
    println!("oct decode: worst component error {worst:.3e} (allowed {OCT_TOLERANCE:.1e})");
    assert_eq!(
        over, 0,
        "{over} oct components are off by more than {OCT_TOLERANCE:e} (worst {worst:e})"
    );
}
