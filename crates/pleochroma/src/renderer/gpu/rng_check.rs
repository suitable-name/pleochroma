//! RNG and integer bit-exactness self-test, plus a ULP-budget check for the float fields of the
//! same dispatch.
//!
//! Dispatches `shaders/rng_equivalence.wgsl` over ~10^6 `(pixel, sample, bounce)` tuples and
//! compares every value with the same computation on the CPU, using this crate's own hashing,
//! seed, low-discrepancy and wavelength functions. [`cpu_record`] calls `optics::raytracer`
//! directly rather than a reimplementation, so a bug shared by both sides cannot pass.
//!
//! # Two tiers, two tolerances, in one dispatch
//!
//! [`compare_record`] (Tier 1, [`RngCheckResult`]) covers `seed`, the rotation hashes,
//! `sample_reversed` and the per-bounce hash draws. These are pure `u32` arithmetic, exact in
//! WGSL, so the tolerance is zero: any disagreement is a bug.
//!
//! [`FloatUlpAccumulator`] (Tier 2) covers `jx`, `jy`, `hero_rand` and `lambdas`, which are built
//! from float arithmetic (division, the Cranley-Patterson add/floor/subtract, or `fma`). The
//! shader compiler does not always fuse `fma()` into a single-rounding hardware FMA as
//! `f32::mul_add` does on the CPU, so GPU values can differ by a few ULP. See
//! [`FLOAT_ULP_BUDGET`].

use crate::{
    optics::raytracer::{
        BIREFRINGENT_SPLIT_STREAM, FRESNEL_BRANCH_STREAM, FROSTED_DIR_U_STREAM,
        FROSTED_DIR_V_STREAM, HERO_WAVELENGTH_ROTATION_STREAM, MODE_COUPLING_STREAM,
        PIXEL_JITTER_X_ROTATION_STREAM, PIXEL_JITTER_Y_ROTATION_STREAM, RUSSIAN_ROULETTE_STREAM,
        cranley_patterson_rotate, hash_u32, low_discrepancy_base2, radical_inverse_base,
        wrapped_hero_wavelengths,
    },
    renderer::gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
    },
};

const SHADER_SRC: &str = include_str!("../shaders/rng_equivalence.wgsl");

/// Must match `shaders/rng_equivalence.wgsl`'s `RngRecord` field-for-field. Every field
/// is a plain scalar/array, so `#[repr(C)]` packing already agrees with WGSL here --
/// no vec3/vec4 alignment pitfall.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RngRecord {
    /// Seed.
    pub seed: u32,
    /// `hash_u32(pixel ^ PIXEL_JITTER_X_ROTATION_STREAM)`, Tier 1 (pure integer).
    pub rot_jx_hash: u32,
    /// As [`Self::rot_jx_hash`], for `PIXEL_JITTER_Y_ROTATION_STREAM`.
    pub rot_jy_hash: u32,
    /// As [`Self::rot_jx_hash`], for `HERO_WAVELENGTH_ROTATION_STREAM`.
    pub rot_hero_hash: u32,
    /// `sample.reverse_bits()`, the base-2 van der Corput term index, Tier 1.
    pub sample_reversed: u32,
    /// Stratified pixel-jitter-X draw fed to `Camera::generate_ray`. Tier 2 (float).
    pub jx: f32,
    /// As [`Self::jx`], for pixel-jitter-Y.
    pub jy: f32,
    /// Stratified hero-wavelength draw fed to `wrapped_hero_wavelengths`. Tier 2.
    pub hero_rand: f32,
    /// Lambdas.
    pub lambdas: [f32; 8],
    /// Fresnel draws.
    pub fresnel_draws: [u32; 4],
    /// Rr draws.
    pub rr_draws: [u32; 4],
    /// Biref draws.
    pub biref_draws: [u32; 4],
    /// Tier 1 integer draw for the o<->e (uniaxial) / mode-A<->mode-B (biaxial)
    /// re-coupling decision -- see `apply_internal_mode_coupling`.
    pub mode_coupling_draws: [u32; 4],
    /// Girdle finish: Tier 1 draws for `apply_frosted_bounce`'s cosine-weighted
    /// hemisphere sample -- see `optics::raytracer::FROSTED_DIR_U_STREAM`.
    pub frosted_dir_u_draws: [u32; 4],
    /// As [`Self::frosted_dir_u_draws`], for `optics::raytracer::FROSTED_DIR_V_STREAM`.
    pub frosted_dir_v_draws: [u32; 4],
}

// Five `u32` (20 bytes), three `f32` (12), eight `f32` lambdas (32) and six arrays of four
// `u32` (96): 160 bytes, a multiple of the struct's 4-byte WGSL alignment.
const _: () = assert!(size_of::<RngRecord>() == 160);

/// Must match `shaders/rng_equivalence.wgsl`'s `Params` uniform.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    num_samples: u32,
    num_bounces: u32,
    _pad0: u32,
    _pad1: u32,
}

/// Number of bounces exercised per `(pixel, sample)` pair. Fixed at 4 to match
/// `RngRecord`'s fixed-capacity per-bounce arrays.
pub const NUM_BOUNCES: u32 = 4;

/// Computes the exact CPU-side equivalent of one GPU `RngRecord`.
///
/// Calls straight into `optics::raytracer`'s real hashing/wavelength functions rather
/// than a parallel reimplementation, since a bug shared by both would never be caught
/// by comparing them.
#[must_use]
pub fn cpu_record(pixel: u32, sample: u32) -> RngRecord {
    let seed = hash_u32(pixel.wrapping_mul(0x9e37_79b9) ^ sample.wrapping_mul(0x85eb_ca6b));

    // Stratified pixel jitter and hero wavelength each use a different prime base
    // (2, 3, 5): same base for all three measured worse variance on high-variance pixels.
    let rot_jx_hash = hash_u32(pixel ^ PIXEL_JITTER_X_ROTATION_STREAM);
    let jitter_y_rot_hash = hash_u32(pixel ^ PIXEL_JITTER_Y_ROTATION_STREAM);
    let rot_hero_hash = hash_u32(pixel ^ HERO_WAVELENGTH_ROTATION_STREAM);
    // Tier 1 precursor for `jx` (base 2) only -- `jy`/`hero_rand` (bases 3/5) have no
    // comparably cheap pure-integer precursor since `radical_inverse_base` interleaves
    // digit extraction with float accumulation instead of resolving to one integer.
    let sample_reversed = sample.reverse_bits();

    let rot_jx = low_discrepancy_base2(rot_jx_hash);
    let jitter_y_rot = low_discrepancy_base2(jitter_y_rot_hash);
    let rot_hero = low_discrepancy_base2(rot_hero_hash);
    let jx = cranley_patterson_rotate(low_discrepancy_base2(sample), rot_jx) - 0.5;
    let jy = cranley_patterson_rotate(radical_inverse_base(sample, 3), jitter_y_rot) - 0.5;
    let hero_rand = cranley_patterson_rotate(radical_inverse_base(sample, 5), rot_hero);

    let lambdas: [f32; 8] = wrapped_hero_wavelengths(hero_rand);

    let mut fresnel_draws = [0u32; 4];
    let mut rr_draws = [0u32; 4];
    let mut biref_draws = [0u32; 4];
    let mut mode_coupling_draws = [0u32; 4];
    let mut frosted_dir_u_draws = [0u32; 4];
    let mut frosted_v_draws = [0u32; 4];
    for bounce in 0..NUM_BOUNCES {
        let b = bounce;
        fresnel_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ FRESNEL_BRANCH_STREAM));
        rr_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ RUSSIAN_ROULETTE_STREAM));
        biref_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ BIREFRINGENT_SPLIT_STREAM));
        mode_coupling_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ MODE_COUPLING_STREAM));
        frosted_dir_u_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ FROSTED_DIR_U_STREAM));
        frosted_v_draws[bounce as usize] = hash_u32(seed ^ hash_u32(b ^ FROSTED_DIR_V_STREAM));
    }

    RngRecord {
        seed,
        rot_jx_hash,
        rot_jy_hash: jitter_y_rot_hash,
        rot_hero_hash,
        sample_reversed,
        jx,
        jy,
        hero_rand,
        lambdas,
        fresnel_draws,
        rr_draws,
        biref_draws,
        mode_coupling_draws,
        frosted_dir_u_draws,
        frosted_dir_v_draws: frosted_v_draws,
    }
}

/// One (pixel, sample) record's disagreement between GPU and CPU, with enough detail
/// to diagnose without re-running anything.
#[derive(Debug, Clone)]
pub struct RngMismatch {
    /// Index of the pixel.
    pub pixel: u32,
    /// Index of the sample within the pixel.
    pub sample: u32,
    /// Field.
    pub field: &'static str,
    /// Value produced by the CPU reference.
    pub cpu: String,
    /// Value produced by the GPU shader.
    pub gpu: String,
}

/// Tier 1's zero-tolerance integer result, plus Tier 2's float-field ULP-budget result,
/// from the same GPU dispatch and CPU comparison loop in [`run`].
#[derive(Debug, Clone)]
pub struct RngCheckResult {
    /// Total records.
    pub total_records: usize,
    /// Tier 1: pure-integer fields, zero tolerance.
    pub mismatches: Vec<RngMismatch>,
    /// Tier 2: `jx`/`jy`/`hero_rand`/`lambdas` against [`FLOAT_ULP_BUDGET`].
    pub float_ulp: FloatUlpResult,
}

impl RngCheckResult {
    /// Tier 1 alone: true iff every pure-integer field matched exactly.
    #[must_use]
    pub const fn tier1_passed(&self) -> bool {
        self.mismatches.is_empty()
    }

    /// Both tiers: Tier 1 exact AND Tier 2 within [`FLOAT_ULP_BUDGET`].
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.tier1_passed() && self.float_ulp.passed()
    }
}

/// Tier 1 only: the pure-integer fields, with zero tolerance. The float fields are checked by
/// [`FloatUlpAccumulator`].
fn compare_record(
    pixel: u32,
    sample: u32,
    cpu: &RngRecord,
    gpu: &RngRecord,
    out: &mut Vec<RngMismatch>,
) {
    macro_rules! check {
        ($field:ident, $name:literal) => {
            if cpu.$field != gpu.$field {
                out.push(RngMismatch {
                    pixel,
                    sample,
                    field: $name,
                    cpu: format!("{:?}", cpu.$field),
                    gpu: format!("{:?}", gpu.$field),
                });
            }
        };
    }
    check!(seed, "seed");
    check!(rot_jx_hash, "rot_jx_hash");
    check!(rot_jy_hash, "rot_jy_hash");
    check!(rot_hero_hash, "rot_hero_hash");
    check!(sample_reversed, "sample_reversed");
    check!(fresnel_draws, "fresnel_draws");
    check!(rr_draws, "rr_draws");
    check!(biref_draws, "biref_draws");
    check!(mode_coupling_draws, "mode_coupling_draws");
    check!(frosted_dir_u_draws, "frosted_dir_u_draws");
    check!(frosted_dir_v_draws, "frosted_dir_v_draws");
}

/// Tier 2 ULP budget for `jx`/`jy`/`hero_rand`/`lambdas`: fields built from float arithmetic.
///
/// The observed divergence on the development GPU is 1 ULP, from the shader compiler not always
/// fusing `fma()`. 4 ULP leaves margin for other drivers, while a real algebra bug shows as
/// thousands of ULP. See [`crate::renderer::gpu::ulp`] for why ULP rather than a relative epsilon.
pub const FLOAT_ULP_BUDGET: u32 = 4;

/// Absolute tolerance of a unit-interval draw (`jx`, `jy`, `hero_rand`): [`FLOAT_ULP_BUDGET`]
/// ULP of a value in `[0.5, 1)`, which is `f32::EPSILON / 2` apart.
///
/// `jx`/`jy` are a draw in `[0, 1)` minus `0.5`, so a one-ULP difference of the draw (6e-8 near
/// `0.5`) becomes hundreds of thousands of ULP when the result lands near zero. The error of the
/// draw itself is bounded by its own spacing, so the comparison is absolute: the same tolerance
/// holds at every value of the draw, and a draw of order one is judged at the same
/// [`FLOAT_ULP_BUDGET`] ULP. The wavelength fields stay in `[380, 780]` and are judged
/// by ULP distance alone.
pub const DRAW_ABS_TOLERANCE: f32 = FLOAT_ULP_BUDGET as f32 * f32::EPSILON / 2.0;

/// Whether a CPU and a GPU unit-interval draw agree within [`DRAW_ABS_TOLERANCE`]. A value that
/// is not finite on either side never agrees.
#[must_use]
pub fn draw_agrees(cpu: f32, gpu: f32) -> bool {
    cpu.is_finite() && gpu.is_finite() && (cpu - gpu).abs() <= DRAW_ABS_TOLERANCE
}

/// Whether a CPU and a GPU wavelength agree within [`FLOAT_ULP_BUDGET`] ULP.
#[must_use]
pub fn wavelength_agrees(cpu: f32, gpu: f32) -> bool {
    crate::renderer::gpu::ulp::ulp_distance(cpu, gpu) <= FLOAT_ULP_BUDGET
}

/// One float field's ULP distance from the CPU reference, kept only when it's the
/// running argmax -- see [`FloatUlpResult`].
///
/// `field` names the `RngRecord` field
/// (`"jx"`, `"jy"`, `"hero_rand"`, `"lambdas"`); `channel` is the `lambdas` array index
/// and `0` otherwise.
#[derive(Debug, Clone, Copy)]
pub struct FloatUlpArgmax {
    /// Index of the pixel.
    pub pixel: u32,
    /// Index of the sample within the pixel.
    pub sample: u32,
    /// Field.
    pub field: &'static str,
    /// Channel.
    pub channel: usize,
    /// Value produced by the CPU reference.
    pub cpu: f32,
    /// Value produced by the GPU shader.
    pub gpu: f32,
    /// Distance between the CPU and GPU values in units in the last place.
    pub ulp: u32,
}

/// Outcome of the float ulp check.
#[derive(Debug, Clone, Copy)]
pub struct FloatUlpResult {
    /// Maximum tolerated ULP distance.
    pub budget: u32,
    /// Max ULP among comparisons that are not draws exempted by [`DRAW_ABS_TOLERANCE`].
    pub max_ulp: u32,
    /// Max ULP among ALL comparisons, including exempted ones -- purely informational.
    pub max_raw_ulp: u32,
    /// Comparison with the largest ULP distance.
    pub argmax: Option<FloatUlpArgmax>,
    /// Number of comparisons that exceeded the budget.
    pub over_budget_count: usize,
    /// Number of draws inside [`DRAW_ABS_TOLERANCE`] whose ULP distance is past the budget.
    pub exempted_count: usize,
    /// Total values compared.
    pub total_values_compared: usize,
    /// Worst absolute difference of a unit-interval draw (`jx`, `jy`, `hero_rand`).
    pub max_abs_draw: f32,
    /// Worst absolute difference of a wavelength (scale 380 to 780).
    pub max_abs_wavelength: f32,
}

impl FloatUlpResult {
    /// Whether every compared value stayed within its budget.
    #[must_use]
    pub const fn passed(&self) -> bool {
        self.over_budget_count == 0
    }
}

/// Streaming accumulator for the Tier 2 float-field ULP check -- fed one record pair
/// at a time from the same loop [`compare_record`] runs in, so `run` never holds all
/// `total` record pairs in memory at once.
#[derive(Debug, Default)]
struct FloatUlpAccumulator {
    max_ulp: u32,
    max_raw_ulp: u32,
    argmax: Option<FloatUlpArgmax>,
    over_budget_count: usize,
    exempted_count: usize,
    total_values_compared: usize,
    max_abs_draw: f32,
    max_abs_wavelength: f32,
}

impl FloatUlpAccumulator {
    fn record_one(
        &mut self,
        pixel: u32,
        sample: u32,
        field: &'static str,
        channel: usize,
        c: f32,
        g: f32,
    ) {
        use crate::renderer::gpu::ulp::ulp_distance;

        self.total_values_compared += 1;
        let ulp = ulp_distance(c, g);
        self.max_raw_ulp = self.max_raw_ulp.max(ulp);
        let is_wavelength = field == "lambdas";
        let diff = (c - g).abs();
        if diff.is_finite() {
            if is_wavelength {
                self.max_abs_wavelength = self.max_abs_wavelength.max(diff);
            } else {
                self.max_abs_draw = self.max_abs_draw.max(diff);
            }
        }

        let agrees = if is_wavelength {
            wavelength_agrees(c, g)
        } else {
            draw_agrees(c, g)
        };
        if agrees {
            if ulp > FLOAT_ULP_BUDGET {
                // A draw inside the absolute tolerance only: a near-zero exemption.
                self.exempted_count += 1;
            } else {
                self.max_ulp = self.max_ulp.max(ulp);
            }
            return;
        }

        self.over_budget_count += 1;
        if ulp > self.max_ulp {
            self.max_ulp = ulp;
            self.argmax = Some(FloatUlpArgmax {
                pixel,
                sample,
                field,
                channel,
                cpu: c,
                gpu: g,
                ulp,
            });
        }
    }

    fn record(&mut self, pixel: u32, sample: u32, cpu: &RngRecord, gpu: &RngRecord) {
        self.record_one(pixel, sample, "jx", 0, cpu.jx, gpu.jx);
        self.record_one(pixel, sample, "jy", 0, cpu.jy, gpu.jy);
        self.record_one(pixel, sample, "hero_rand", 0, cpu.hero_rand, gpu.hero_rand);
        for (channel, (&c, &g)) in cpu.lambdas.iter().zip(gpu.lambdas.iter()).enumerate() {
            self.record_one(pixel, sample, "lambdas", channel, c, g);
        }
    }

    const fn finish(self) -> FloatUlpResult {
        FloatUlpResult {
            budget: FLOAT_ULP_BUDGET,
            max_ulp: self.max_ulp,
            max_raw_ulp: self.max_raw_ulp,
            argmax: self.argmax,
            over_budget_count: self.over_budget_count,
            exempted_count: self.exempted_count,
            total_values_compared: self.total_values_compared,
            max_abs_draw: self.max_abs_draw,
            max_abs_wavelength: self.max_abs_wavelength,
        }
    }
}

/// Runs the RNG bit-exactness self-test against a live GPU.
///
/// Exercises `num_pixels * num_samples` `(pixel, sample)` pairs, each carrying
/// [`NUM_BOUNCES`] bounces.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// On `wgpu` API misuse.
pub fn run(
    ctx: &crate::renderer::gpu::GpuContext,
    num_pixels: u32,
    num_samples: u32,
) -> SelfCheck<RngCheckResult> {
    let total = (num_pixels as usize) * (num_samples as usize);

    let params = Params {
        num_samples,
        num_bounces: NUM_BOUNCES,
        _pad0: 0,
        _pad1: 0,
    };
    let params_buf = compute::upload(
        &ctx.device,
        "rng_equivalence params",
        std::slice::from_ref(&params),
        wgpu::BufferUsages::UNIFORM,
    );
    let out_buf = compute::zeroed_buffer::<RngRecord>(
        &ctx.device,
        "rng_equivalence output",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );

    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "rng_equivalence", SHADER_SRC, "main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "rng_equivalence bind group",
        &pipeline,
        &[(0, &params_buf), (1, &out_buf)],
    );

    let workgroups = u32::try_from(total).expect("a few samples").div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("rng_check::run")?;

    let gpu_records: Vec<RngRecord> = ctx.checked_readback(&out_buf, total, "rng_check::run")?;

    // Both tiers walk every record in one pass. Tier 1's diagnostic list caps at 64
    // entries (plenty to diagnose a break), but that cap must not cut the Tier 2 scan
    // short -- a real bug can corrupt both tiers at once, so Tier 2 still needs an
    // accurate reading.
    let mut mismatches = Vec::new();
    let mut float_acc = FloatUlpAccumulator::default();
    for (idx, gpu_record) in gpu_records.iter().enumerate() {
        let tuple = u32::try_from(idx).expect("pixels times samples is small");
        let pixel = tuple / num_samples;
        let sample = tuple % num_samples;
        let cpu = cpu_record(pixel, sample);
        if mismatches.len() < 64 {
            compare_record(pixel, sample, &cpu, gpu_record, &mut mismatches);
        }
        float_acc.record(pixel, sample, &cpu, gpu_record);
    }

    Ok(RngCheckResult {
        total_records: total,
        mismatches,
        float_ulp: float_acc.finish(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A unit-interval draw is judged by an absolute tolerance of
    /// `FLOAT_ULP_BUDGET` ULP of `[0.5, 1)`, so 0.75 against 0.75 + 8 ULP fails, 0.001 against
    /// 0.001 + 2e-7 passes, 0.001 against 0.001 + 5e-7 fails; a wavelength is judged by ULP alone,
    /// so 550 against 550 + 8 ULP fails.
    #[test]
    fn the_float_floor_leaves_the_ulp_budget_in_charge_for_draws_of_order_one() {
        let draw = 0.75_f32;
        let off = f32::from_bits(draw.to_bits() + 8);
        assert!(!draw_agrees(draw, off));
        assert!(draw_agrees(0.001, 0.001 + 2e-7));
        assert!(!draw_agrees(0.001, 0.001 + 5e-7));
        assert!(!draw_agrees(f32::NAN, 0.5));
        let wavelength = 550.0_f32;
        let off = f32::from_bits(wavelength.to_bits() + 8);
        assert!(!wavelength_agrees(wavelength, off));
        assert!(wavelength_agrees(
            wavelength,
            f32::from_bits(wavelength.to_bits() + FLOAT_ULP_BUDGET)
        ));
    }

    /// The header of `rng_equivalence.wgsl` states the float budget the check enforces
    /// (it said 1 ULP while the check allows [`FLOAT_ULP_BUDGET`]).
    #[test]
    fn the_shader_header_states_the_float_ulp_budget_the_check_enforces() {
        let expected = format!("`FLOAT_ULP_BUDGET` ({FLOAT_ULP_BUDGET} ULP)");
        assert!(
            SHADER_SRC.contains(&expected),
            "the shader header must contain {expected}"
        );
    }

    /// The GPU computes the CPU's seed, rotations and per-bounce hash draws bit for bit
    /// (Tier 1 of this module). Skips without an adapter; `PLEOCHROMA_REQUIRE_GPU=1` makes
    /// that a failure.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_gpu_draws_the_cpu_integer_fields() {
        let Some(ctx) = crate::renderer::gpu::merge_tests::context_or_skip(
            "the_gpu_draws_the_cpu_integer_fields",
        ) else {
            return;
        };
        let result = run(&ctx, 257, 96).expect("the rng self-check runs");
        assert_eq!(result.total_records, 257 * 96);
        assert!(
            result.tier1_passed(),
            "integer fields differ between the GPU and the CPU: {:#?}",
            result.mismatches
        );
        assert!(
            result.float_ulp.passed(),
            "float fields exceed the ULP budget: {:#?}",
            result.float_ulp
        );
    }
}
