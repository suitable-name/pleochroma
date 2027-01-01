//! [`BiaxialIndicatrix`] wave-index tests: the `f64` solve of Fresnel's equation, the principal
//! planes and optic axes, and the bit-for-bit reference forms of the modes and the mode memo.

use crate::{
    cast::f64_to_f32,
    optics::birefringence::{BiaxialIndicatrix, BirefringenceParams, poynting_direction},
};
use glam::{Mat3, Vec3};

/// Biaxial indicatrices (real gem entries and a strongly birefringent one) with two
/// gamma axes each: the cases the wave-index tests share.
fn wave_index_test_indicatrices() -> Vec<BiaxialIndicatrix> {
    let tilted = Vec3::new(0.35, 0.82, -0.45).normalize();
    let mut out = Vec::new();
    for (n_alpha, n_beta, n_gamma) in [
        (1.740_778_7_f32, 1.742_729_4_f32, 1.748_359_4_f32),
        (1.610, 1.613, 1.620),
        (1.654, 1.672, 1.690),
        (1.629, 1.633, 1.639),
        (1.90, 1.95, 2.05),
    ] {
        for gamma_axis in [Vec3::Y, tilted] {
            out.push(BiaxialIndicatrix::from_gamma_axis(
                n_alpha, n_beta, n_gamma, gamma_axis,
            ));
        }
    }
    out
}

/// The two indices of Fresnel's equation solved in `f64` with the classic quadratic
/// formula, from the squared direction cosines `local` (renormalised to sum 1) and the
/// principal indices. Returns `(n_slow, n_fast)`.
fn fresnel_indices_f64(n: [f32; 3], local: Vec3) -> (f64, f64) {
    let (lx, ly, lz) = (f64::from(local.x), f64::from(local.y), f64::from(local.z));
    let (mut s1, mut s2, mut s3) = (lx * lx, ly * ly, lz * lz);
    let sum = s1 + s2 + s3;
    s1 /= sum;
    s2 /= sum;
    s3 /= sum;
    let b1 = 1.0 / (f64::from(n[0]) * f64::from(n[0]));
    let b2 = 1.0 / (f64::from(n[1]) * f64::from(n[1]));
    let b3 = 1.0 / (f64::from(n[2]) * f64::from(n[2]));
    let big_b = s1.mul_add(b2 + b3, s2.mul_add(b1 + b3, s3 * (b1 + b2)));
    let big_c = (s1 * b2).mul_add(b3, (s2 * b1).mul_add(b3, s3 * b1 * b2));
    let disc = big_b.mul_add(big_b, -4.0 * big_c).max(0.0).sqrt();
    let x_lo = 0.5 * (big_b - disc);
    let x_hi = f64::midpoint(big_b, disc);
    (1.0 / x_lo.sqrt(), 1.0 / x_hi.sqrt())
}

/// Both indices of `wave_indices` agree with an `f64` solve of Fresnel's equation on the
/// same `f32` direction cosines, over a deterministic spread of directions (a hand-rolled
/// LCG, uniform on the sphere), including directions next to the optic axes.
#[test]
fn the_biaxial_wave_indices_match_an_f64_solve_of_fresnels_equation() {
    const DIRECTIONS_PER_INDICATRIX: usize = 2_500;
    const TOLERANCE: f64 = 1e-6;

    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next_unit = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // The top 16 bits as a fraction in [0, 1).
        f32::from(u16::try_from(state >> 48).expect("sixteen bits fit u16")) / 65_536.0
    };

    let mut worst = 0.0f64;
    for indicatrix in wave_index_test_indicatrices() {
        let n = [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma];
        for _ in 0..DIRECTIONS_PER_INDICATRIX {
            let z = 2.0f32.mul_add(next_unit(), -1.0);
            let phi = std::f32::consts::TAU * next_unit();
            let r = z.mul_add(-z, 1.0).max(0.0).sqrt();
            let direction = Vec3::new(r * phi.cos(), r * phi.sin(), z);
            let k = direction.normalize_or_zero();
            let local = indicatrix.axes.transpose() * k;
            let (slow64, fast64) = fresnel_indices_f64(n, local);
            let (slow, fast) = indicatrix.wave_indices(direction);
            let err_slow = (f64::from(slow) - slow64).abs();
            let err_fast = (f64::from(fast) - fast64).abs();
            worst = worst.max(err_slow).max(err_fast);
            assert!(
                err_slow <= TOLERANCE && err_fast <= TOLERANCE,
                "indices {n:?} direction {direction:?}: f32 ({slow}, {fast}) against \
                 f64 ({slow64}, {fast64})"
            );
        }
    }
    println!("worst wave-index difference against the f64 solve: {worst:e}");
}

/// Along each principal axis the two indices are the other two principal indices, and in
/// the alpha-gamma plane one index is `n_beta` (the plane's ordinary-like mode).
#[test]
fn the_biaxial_wave_indices_are_exact_in_the_principal_planes() {
    // A few `f32` steps of an index up to 2.05 (one step there is 2.4e-7).
    const TOLERANCE: f32 = 1e-6;

    for indicatrix in wave_index_test_indicatrices() {
        let BiaxialIndicatrix {
            n_alpha,
            n_beta,
            n_gamma,
            axes,
        } = indicatrix;
        let sorted = |a: f32, b: f32| if a >= b { (a, b) } else { (b, a) };

        for (axis, other_a, other_b) in [
            (axes.x_axis, n_beta, n_gamma),
            (axes.y_axis, n_alpha, n_gamma),
            (axes.z_axis, n_alpha, n_beta),
        ] {
            let (slow, fast) = indicatrix.wave_indices(axis);
            let (want_slow, want_fast) = sorted(other_a, other_b);
            assert!(
                (slow - want_slow).abs() <= TOLERANCE && (fast - want_fast).abs() <= TOLERANCE,
                "indices ({n_alpha}, {n_beta}, {n_gamma}) along {axis:?}: got \
                 ({slow}, {fast}), expected ({want_slow}, {want_fast})"
            );
        }

        for step in 1..16 {
            let t = std::f32::consts::FRAC_PI_2 * (step as f32) / 16.0;
            let direction = axes.x_axis * t.sin() + axes.z_axis * t.cos();
            let (slow, fast) = indicatrix.wave_indices(direction);
            let nearest = (slow - n_beta).abs().min((fast - n_beta).abs());
            assert!(
                nearest <= TOLERANCE,
                "indices ({n_alpha}, {n_beta}, {n_gamma}) in the alpha-gamma plane at \
                 t={t}: ({slow}, {fast}) holds no index within {TOLERANCE} of {n_beta}"
            );
        }
    }
}

/// On an optic axis (`s2 = 0`, `s1 = p / (p + q)` with `p = b_alpha - b_beta` and
/// `q = b_beta - b_gamma`) both indices equal `n_beta`.
#[test]
fn the_biaxial_wave_indices_meet_on_an_optic_axis() {
    const TOLERANCE: f32 = 1e-6;

    for indicatrix in wave_index_test_indicatrices() {
        let BiaxialIndicatrix {
            n_alpha,
            n_beta,
            n_gamma,
            axes,
        } = indicatrix;
        let b_alpha = 1.0 / (f64::from(n_alpha) * f64::from(n_alpha));
        let b_beta = 1.0 / (f64::from(n_beta) * f64::from(n_beta));
        let b_gamma = 1.0 / (f64::from(n_gamma) * f64::from(n_gamma));
        let p = b_alpha - b_beta;
        let q = b_beta - b_gamma;
        let s1 = p / (p + q);
        let s3 = 1.0 - s1;
        for sign in [1.0f64, -1.0] {
            // The direction is rounded to f32.
            let local = Vec3::new(f64_to_f32(s1.sqrt()), 0.0, f64_to_f32(sign * s3.sqrt()));
            let direction = axes * local;
            let (slow, fast) = indicatrix.wave_indices(direction);
            assert!(
                (slow - n_beta).abs() <= TOLERANCE && (fast - n_beta).abs() <= TOLERANCE,
                "indices ({n_alpha}, {n_beta}, {n_gamma}) on the optic axis {direction:?}: \
                 ({slow}, {fast}) against n_beta {n_beta}"
            );
        }
    }
}

/// The `1/n_i^2` coefficients computed directly from the three indices.
fn reference_b_coeffs(n: [f32; 3]) -> [f32; 3] {
    [
        1.0 / (n[0] * n[0]),
        1.0 / (n[1] * n[1]),
        1.0 / (n[2] * n[2]),
    ]
}

/// The two-root test the closed forms are selected by.
fn reference_degenerate(a: f32, b: f32) -> bool {
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= f32::EPSILON.sqrt() * scale
}

/// The uniaxial closed form, `(n_slow, n_fast)`.
fn reference_uniaxial(k: Vec3, c_axis: Vec3, n_o: f32, n_e: f32) -> (f32, f32) {
    let theta = k.dot(c_axis).clamp(-1.0, 1.0).abs().acos();
    let n_eff = BirefringenceParams::effective_extraordinary_index(n_o, n_e, theta);
    (n_o.max(n_eff), n_o.min(n_eff))
}

/// `wave_indices` with every constant recomputed from the three indices on the call.
fn reference_wave_indices(n: [f32; 3], axes: Mat3, wave_normal: Vec3) -> (f32, f32) {
    let k = wave_normal.normalize_or_zero();
    let alpha_beta = reference_degenerate(n[0], n[1]);
    let beta_gamma = reference_degenerate(n[1], n[2]);
    if alpha_beta && beta_gamma {
        let mean = (n[0] + n[1] + n[2]) / 3.0;
        return (mean, mean);
    }
    if alpha_beta {
        return reference_uniaxial(k, axes.z_axis, f32::midpoint(n[0], n[1]), n[2]);
    }
    if beta_gamma {
        return reference_uniaxial(k, axes.x_axis, f32::midpoint(n[1], n[2]), n[0]);
    }

    let local = axes.transpose() * k;
    let (a2, b2, g2) = (local.x * local.x, local.y * local.y, local.z * local.z);
    let [n_alpha, n_beta, n_gamma] = n;
    let nb2 = n_beta * n_beta;
    let b_mid = 1.0 / nb2;
    let p = (n_beta - n_alpha) * (n_beta + n_alpha) / ((n_alpha * n_alpha) * nb2);
    let q = (n_gamma - n_beta) * (n_gamma + n_beta) / (nb2 * (n_gamma * n_gamma));
    let lin = q.mul_add(a2 + b2, -(p * (b2 + g2)));
    let prod = b2 * p * q;
    let disc = lin.mul_add(lin, 4.0 * prod).max(0.0).sqrt();
    let (y_lo, y_hi) = if lin >= 0.0 {
        let y_lo = -0.5 * (lin + disc);
        (y_lo, if y_lo == 0.0 { 0.0 } else { -prod / y_lo })
    } else {
        let y_hi = 0.5 * (disc - lin);
        (if y_hi == 0.0 { 0.0 } else { -prod / y_hi }, y_hi)
    };
    let x_lo = b_mid + y_lo;
    let x_hi = b_mid + y_hi;
    (1.0 / x_lo.max(1e-12).sqrt(), 1.0 / x_hi.max(1e-12).sqrt())
}

/// A hashed unit direction for the sample `i` of the stream `seed`.
fn hashed_unit_direction(seed: u32, i: u32) -> Vec3 {
    let mut state = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    let mut component = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let top = u16::try_from(state >> 16).expect("16 bits");
        f32::from(top) / 32_768.0 - 1.0
    };
    let v = Vec3::new(component(), component(), component());
    if v.length_squared() > 1e-4 {
        v.normalize()
    } else {
        Vec3::X
    }
}

/// The components of a vector as bit patterns.
fn vec_bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

/// Every index, eigenvector and Poynting direction equals, bit for bit, the reference forms
/// kept beside this test: a guard for any later change of where the constants are computed.
#[test]
fn the_modes_equal_their_reference_forms() {
    let tilted = Vec3::new(0.35, 0.82, -0.45).normalize();
    let indicatrices = [
        BiaxialIndicatrix::from_gamma_axis(1.619, 1.620, 1.627, Vec3::Y),
        BiaxialIndicatrix::from_gamma_axis(1.65, 1.70, 1.76, Vec3::Z),
        BiaxialIndicatrix::from_gamma_axis(1.65, 1.70, 1.76, tilted),
    ];

    for (seed, indicatrix) in (1u32..).zip(indicatrices) {
        let n = [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma];
        let want_b = reference_b_coeffs(n);
        assert_eq!(
            indicatrix.b_coeffs().map(f32::to_bits),
            want_b.map(f32::to_bits),
            "b_coeffs for indices {n:?}"
        );

        for i in 0..2_000 {
            let k = hashed_unit_direction(seed, i);

            let (slow, fast) = indicatrix.wave_indices(k);
            let (want_slow, want_fast) = reference_wave_indices(n, indicatrix.axes, k);
            assert_eq!(
                (slow.to_bits(), fast.to_bits()),
                (want_slow.to_bits(), want_fast.to_bits()),
                "wave_indices for indices {n:?} along {k:?}"
            );

            let (d_slow, d_fast) = indicatrix.eigen_polarizations(k);
            for want_slow_mode in [true, false] {
                let (index, d_hat) = if want_slow_mode {
                    (slow, d_slow)
                } else {
                    (fast, d_fast)
                };
                let e_hat = indicatrix.d_to_e_direction(d_hat);
                let poynting = poynting_direction(k, e_hat);

                let state = indicatrix.mode_state(k, want_slow_mode);
                assert_eq!(
                    state.index.to_bits(),
                    index.to_bits(),
                    "mode index for indices {n:?} along {k:?}"
                );
                assert_eq!(vec_bits(state.d_hat), vec_bits(d_hat), "d_hat along {k:?}");
                assert_eq!(vec_bits(state.e_hat), vec_bits(e_hat), "e_hat along {k:?}");
                assert_eq!(
                    vec_bits(state.poynting),
                    vec_bits(poynting),
                    "poynting along {k:?}"
                );
            }
        }
    }
}
