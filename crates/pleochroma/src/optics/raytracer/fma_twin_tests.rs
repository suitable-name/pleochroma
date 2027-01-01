//! Tests of the fused (`mul_add`) per-ray sites and of the process defaults the tracer tests
//! assume. Declared from `raytracer/mod.rs`.

use super::sampling::{hash_u32, radical_inverse_base};

/// One fused CPU statement and the WGSL statement that is its twin.
struct FusedSite {
    name: &'static str,
    cpu: &'static str,
    cpu_needle: &'static str,
    wgsl: &'static str,
    wgsl_needle: &'static str,
}

const SAMPLING: &str = include_str!("sampling.rs");
const TRANSPORT: &str = include_str!("transport/mod.rs");
const BOUNCE: &str = include_str!("transport/bounce.rs");
const ZONED: &str = include_str!("zoned.rs");
const FLIGHT: &str = include_str!("zoned/flight.rs");
const ZONE_ABSORPTION_WGSL: &str =
    include_str!("../../renderer/shaders/zoning/03_zone_absorption.wgsl");
const COLOR: &str = include_str!("color.rs");
const INTERSECT: &str = include_str!("intersect.rs");
const COMPLEX: &str = include_str!("uniaxial_fresnel/complex.rs");
const FRAME: &str = include_str!("uniaxial_fresnel/frame.rs");
const INTERNAL: &str = include_str!("uniaxial_fresnel/internal.rs");
const MUELLER: &str = include_str!("uniaxial_fresnel/mueller.rs");
const RNG_WGSL: &str = include_str!("../../renderer/shaders/rng_equivalence.wgsl");
const RNG_BOUNCE_WGSL: &str =
    include_str!("../../renderer/shaders/transport_bounce/03_rng_and_spectral_tables.wgsl");
const FINALIZE_WGSL: &str =
    include_str!("../../renderer/shaders/transport_bounce/09_finalize_and_ray_gen.wgsl");
const EXTEND_WGSL: &str = concat!(
    include_str!("../../renderer/shaders/transport_bounce/08b_extend_scatter.wgsl"),
    include_str!("../../renderer/shaders/transport_bounce/08b2_extend_scatter_commit.wgsl"),
);
const EDGE_WGSL: &str =
    include_str!("../../renderer/shaders/transport_bounce/05_intersect_and_edge_rounding.wgsl");
const TILE_WGSL: &str = include_str!("../../renderer/shaders/adaptive_tile_error.wgsl");
const FRAME_WGSL: &str = include_str!("../../renderer/shaders/whitted/60_frame.wgsl");
const COMPLEX_WGSL: &str =
    include_str!("../../renderer/shaders/transport_physics/06_uniaxial_fullwave_complex.wgsl");
const SOLVE_WGSL: &str =
    include_str!("../../renderer/shaders/transport_physics/07_uniaxial_fullwave_solve.wgsl");

const fn site(
    name: &'static str,
    cpu: &'static str,
    cpu_needle: &'static str,
    wgsl: &'static str,
    wgsl_needle: &'static str,
) -> FusedSite {
    FusedSite {
        name,
        cpu,
        cpu_needle,
        wgsl,
        wgsl_needle,
    }
}

/// The CPU/WGSL twin sites of the per-ray `mul_add` code. The values of the
/// twins are compared on the GPU by `the_rng_matches_the_cpu_bit_for_bit_and_within_the_ulp_budget`
/// (`self_check_tests`, radical inverse), the `entry_solve_pair` and `internal_solve` banks of
/// `transport_check` (complex arithmetic, frame, mueller, internal cosine) and the whitted and
/// adaptive twins (tone map, LMS matrices); the CPU side is pinned here by
/// `the_fused_radical_inverse_matches_the_f64_reference` and
/// `the_fused_tone_map_matches_the_f64_reference`.
const SITES: [FusedSite; 17] = [
    site(
        "radical inverse (rng_equivalence)",
        SAMPLING,
        "(digit as f32).mul_add(inv_base, val)",
        RNG_WGSL,
        "fma(f32(digit), inv_base, val)",
    ),
    site(
        "radical inverse (transport)",
        SAMPLING,
        "(digit as f32).mul_add(inv_base, val)",
        RNG_BOUNCE_WGSL,
        "fma(f32(digit), inv_base, val)",
    ),
    site(
        "hero wavelength",
        TRANSPORT,
        "hero_rand.mul_add(SPECTRUM_SPAN, 380.0)",
        FINALIZE_WGSL,
        "fma(hero_rand, SPECTRUM_SPAN, SPECTRUM_MIN)",
    ),
    site(
        "channel offset",
        TRANSPORT,
        "(k as f32).mul_add(channel_width, lambda_hero - 380.0)",
        FINALIZE_WGSL,
        "fma(f32(k), channel_width, lambda_hero - SPECTRUM_MIN)",
    ),
    site(
        "environment radiance accumulation",
        BOUNCE,
        "mis_weight).mul_add(env_spectral[k], radiance[k])",
        EXTEND_WGSL,
        "* mis_weight, env, RAY_RADIANCE[k])",
    ),
    site(
        "zone absorption depth",
        ZONED,
        "(alpha + sigma_s).mul_add(len, *d)",
        ZONE_ABSORPTION_WGSL,
        "fma(alpha, len_z, depth)",
    ),
    site(
        "zone flight depth",
        FLIGHT,
        "depth[k].mul_add(self.length_mm, start[k])",
        EXTEND_WGSL,
        "fma(zoned_weighted_rate(partial, k), p.length_mm, prior)",
    ),
    site(
        "smooth_t",
        INTERSECT,
        "t * t * 2.0f32.mul_add(-t, 3.0)",
        EDGE_WGSL,
        "t * t * fma(-2.0, t, 3.0)",
    ),
    site(
        "tone-map curve (numerator)",
        COLOR,
        "(y * num_slope.mul_add(y, num_offset))",
        TILE_WGSL,
        "(y * fma(2.51, y, 0.03)) / fma(y, fma(2.43, y, 0.59), 0.14)",
    ),
    site(
        "tone-map curve (denominator)",
        COLOR,
        "/ y.mul_add(den_slope.mul_add(y, den_offset), den_floor)",
        TILE_WGSL,
        "(y * fma(2.51, y, 0.03)) / fma(y, fma(2.43, y, 0.59), 0.14)",
    ),
    site(
        "XYZ to LMS matrix",
        COLOR,
        "m[0][0].mul_add(xyz.x, m[0][1].mul_add(xyz.y, m[0][2] * xyz.z))",
        FRAME_WGSL,
        "fma(0.8951, xyz.x, fma(0.2664, xyz.y, -0.1614 * xyz.z))",
    ),
    site(
        "LMS to XYZ matrix",
        COLOR,
        "m[0][0].mul_add(lms.x, m[0][1].mul_add(lms.y, m[0][2] * lms.z))",
        FRAME_WGSL,
        "fma(0.986993, lms.x, fma(-0.147054, lms.y, 0.159963 * lms.z))",
    ),
    site(
        "complex norm",
        COMPLEX,
        "self.im.mul_add(self.im, self.re * self.re)",
        COMPLEX_WGSL,
        "fma(a.im, a.im, a.re * a.re)",
    ),
    site(
        "complex division",
        COMPLEX,
        "self.im.mul_add(o.im, self.re * o.re) / denom",
        COMPLEX_WGSL,
        "fma(a.im, b.im, a.re * b.re) / denom",
    ),
    site(
        "uniaxial frame denominator",
        FRAME,
        "(frame.gamma * frame.gamma).mul_add(deleps, ord_index_sq)",
        COMPLEX_WGSL,
        "fma(frame.gamma * frame.gamma, deleps, n_o2)",
    ),
    site(
        "mueller psi",
        MUELLER,
        "p_comp.mul_add(p_comp, s_comp * s_comp).max(1e-12)",
        SOLVE_WGSL,
        "max(fma(p_comp, p_comp, s_comp * s_comp), 1e-12)",
    ),
    site(
        "uniaxial internal cosine",
        INTERNAL,
        "zeta.mul_add(-zeta, 1.0).max(0.0)",
        SOLVE_WGSL,
        "fma(zeta, -zeta, 1.0), 0.0)",
    ),
];

/// Every `mul_add` of the per-ray code listed in `SITES` is the CPU half of a
/// fused twin. Each site is a statement in the CPU file and a matching `fma` statement in
/// the shader the GPU runs, so a fused site cannot lose its twin (or change its operand
/// order) on one side without this test failing.
#[test]
fn every_fused_per_ray_site_has_its_fma_twin() {
    for site in &SITES {
        assert!(
            site.cpu.contains(site.cpu_needle),
            "{}: the CPU statement `{}` is gone",
            site.name,
            site.cpu_needle
        );
        assert!(
            site.wgsl.contains(site.wgsl_needle),
            "{}: the WGSL twin `{}` is gone",
            site.name,
            site.wgsl_needle
        );
    }
}

/// The complex product, the one site pinned unfused against its twin, stays plain
/// multiplies and adds on the CPU.
#[test]
fn the_complex_product_stays_unfused() {
    for statement in [
        "let re_re = self.re * o.re;",
        "let im_im = self.im * o.im;",
        "let re_im = self.re * o.im;",
        "let im_re = self.im * o.re;",
        "re: re_re - im_im,",
        "im: re_im + im_re,",
    ] {
        assert!(COMPLEX.contains(statement), "`{statement}` is gone");
    }
}

/// The fluorescence direction `z = 1 - 2 u` has no WGSL twin (fluorescence is CPU
/// only), so its `mul_add` is safe only because it is bit for bit the plain expression: `2 u`
/// is exact in `f32`, so the fused and the plain form both round once.
#[test]
fn the_fluorescence_direction_fused_form_equals_the_plain_form() {
    let mut state = 0x9E37_79B9_u32;
    for _ in 0..100_000 {
        state = hash_u32(state);
        let u = (state >> 8) as f32 / 16_777_216.0;
        // The doubled operand is kept in its own binding so the subtraction below is the
        // separately rounded plain form.
        let two_u = std::hint::black_box(2.0 * u);
        assert_eq!(
            (-2.0f32).mul_add(u, 1.0).to_bits(),
            (1.0 - two_u).to_bits(),
            "u {u}"
        );
    }
}

/// The fused radical inverse (the CPU half of the `fma` twins in the RNG shaders) stays
/// within `f32` rounding of an `f64` evaluation of the same digit sum, for the bases the
/// tracer uses (3 and 5).
#[test]
fn the_fused_radical_inverse_matches_the_f64_reference() {
    for base in [3u32, 5] {
        for n in (0..4096u32).chain([65_535, 1_000_003, 16_777_215]) {
            let mut remaining = n;
            let mut inv_base = 1.0f64 / f64::from(base);
            let mut reference = 0.0f64;
            while remaining > 0 {
                reference = f64::from(remaining % base).mul_add(inv_base, reference);
                inv_base /= f64::from(base);
                remaining /= base;
            }
            let fused = f64::from(radical_inverse_base(n, base));
            assert!(
                (fused - reference).abs() < 1e-6,
                "base {base} n {n}: fused {fused} reference {reference}"
            );
        }
    }
}

/// The fused tone-map curve (twin of the `fma` form in `adaptive_tile_error.wgsl`)
/// equals the published Narkowicz curve evaluated in `f64`, to `f32` rounding.
#[test]
fn the_fused_tone_map_matches_the_f64_reference() {
    for i in 0..=400u32 {
        let y = i as f32 * 0.05;
        let yd = f64::from(y);
        let numerator = yd * 2.51f64.mul_add(yd, 0.03);
        let denominator = yd.mul_add(2.43f64.mul_add(yd, 0.59), 0.14);
        let reference = numerator / denominator;
        let fused = f64::from(super::aces_tonemap(y));
        assert!(
            (fused - reference).abs() < 1e-5 * reference.abs().max(1.0),
            "y {y}: fused {fused} reference {reference}"
        );
    }
}

/// The tracer tests assume the process defaults (branching estimator, optics tables
/// off). Nothing in the library's tests changes them; this guard fails first if a test ever
/// calls `set_default_estimator` or `set_default_optics_tables` without restoring the
/// default, instead of letting every other test drift.
#[test]
fn the_process_defaults_are_the_ones_the_tracer_tests_assume() {
    assert_eq!(super::default_estimator(), super::Estimator::Branching);
    assert_eq!(
        crate::optics::tables::default_optics_tables(),
        crate::optics::tables::OpticsTables::Off
    );
}
