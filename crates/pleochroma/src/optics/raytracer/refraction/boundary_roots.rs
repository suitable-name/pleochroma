//! Normal wave numbers at fixed tangential wavevector for a symmetric dielectric.

use super::boundary_math::Complex;
use glam::{DMat3, DVec2, DVec3};

/// Crystal data in interface coordinates. Principal indices are retained to handle exact
/// uniaxial and isotropic limits without subtracting nearly repeated quartic roots.
#[derive(Clone, Copy)]
pub(super) struct Dielectric {
    pub(super) indices: DVec3,
    pub(super) axes: DMat3,
    pub(super) isotropic: bool,
    pub(super) optic_axis: Option<DVec3>,
}

impl Dielectric {
    pub(super) fn tensor(self) -> DMat3 {
        let n2 = self.indices * self.indices;
        self.axes * DMat3::from_diagonal(n2) * self.axes.transpose()
    }

    pub(super) fn roots(self, tangent: DVec2) -> [Complex; 4] {
        let n2 = self.indices * self.indices;
        if self.isotropic {
            let root = Complex::signed_sqrt(n2.y - tangent.length_squared());
            return [-root, -root, root, root];
        }
        if let Some(axis) = self.optic_axis {
            let d = if n2.x == n2.y { n2.z } else { n2.x };
            let delta = d - n2.y;
            let transverse = tangent.dot(axis.truncate());
            // Fused where the WGSL twin (`crystal_roots`) uses `fma`.
            let a = delta.mul_add(axis.z * axis.z, n2.y);
            let b = delta * axis.z * transverse;
            let c = n2.y.mul_add(
                tangent.length_squared() - d,
                delta * transverse * transverse,
            );
            let ordinary = Complex::signed_sqrt(n2.y - tangent.length_squared());
            let center = Complex::real(-b / a);
            let span = Complex::signed_sqrt(b.mul_add(b, -a * c)) * a.recip();
            return [-ordinary, center - span, ordinary, center + span];
        }
        NormalQuartic::new(self, tangent).roots()
    }
}

struct NormalQuartic {
    principal_tangent: DVec3,
    principal_normal: DVec3,
    offset: DVec3,
    middle: f64,
    tangent_sq: f64,
    monic: [f64; 4],
    limit: f64,
}

impl NormalQuartic {
    fn new(crystal: Dielectric, tangent: DVec2) -> Self {
        let n2 = crystal.indices * crystal.indices;
        let adj = DVec3::new(n2.y * n2.z, n2.x * n2.z, n2.x * n2.y);
        let trace_adjugate = adj.element_sum();
        let k = crystal.axes.transpose() * tangent.extend(0.0);
        let z = crystal.axes.transpose() * DVec3::Z;
        let k2 = tangent.length_squared();
        let e0 = (k * k).dot(n2);
        let e1 = 2.0 * (k * z).dot(n2);
        let e2 = (z * z).dot(n2);
        // The WGSL twin (`crystal_quartic`) rounds each product and sum separately here.
        let k2_e2 = k2 * e2;
        let k2_e1 = k2 * e1;
        let k2_trace = k2 * trace_adjugate;
        let k2_e0 = k2 * e0;
        let cross_adj = 2.0 * (k * z).dot(adj);
        let monic = [
            e1 / e2,
            (e0 + k2_e2 + (z * z).dot(adj) - trace_adjugate) / e2,
            (k2_e1 + cross_adj) / e2,
            (n2.element_product() - k2_trace + (k * k).dot(adj) + k2_e0) / e2,
        ];
        Self {
            principal_tangent: k,
            principal_normal: z,
            offset: n2 - DVec3::splat(n2.y),
            middle: n2.y,
            tangent_sq: k2,
            monic,
            // A real wave number has length bounded by the largest principal index.
            limit: 2.0 * crystal.indices.max_element(),
        }
    }

    fn evaluate(&self, wave: f64) -> (f64, f64) {
        let (split_x, split_z) = (self.offset.x, self.offset.z);
        let full = self.principal_tangent + wave * self.principal_normal;
        let radial = wave.mul_add(wave, self.tangent_sq - self.middle);
        // Separate roundings, as in the WGSL twin (`crystal_quartic_value`).
        let wave_sq = wave * wave;
        // Expand at epsilon_beta. Each product scales with the splitting, so evaluating
        // close to repeated roots does not subtract terms of order epsilon_beta cubed.
        let terms = DVec3::new(
            (self.middle + split_x + split_z) * radial * radial,
            -radial
                * ((split_x + split_z).mul_add(self.tangent_sq + wave_sq, split_x * split_z)
                    - (full * full).dot(self.offset)),
            split_x * split_z * full.y * full.y,
        );
        let value = terms.element_sum();
        let epsilon_middle = self.middle * f64::EPSILON;
        let radial_scale = radial.abs() + epsilon_middle;
        let middle_sq = self.middle * self.middle;
        let middle_term = middle_sq * radial_scale;
        let roundoff = 64.0 * f64::EPSILON * (terms.abs().element_sum() + middle_term);
        (value, roundoff)
    }

    fn real_root(&self, mut lo: f64, mut hi: f64) -> f64 {
        let negative = self.evaluate(lo).0 < 0.0;
        for _ in 0..60 {
            let mid = f64::midpoint(lo, hi);
            let value = self.evaluate(mid).0;
            if value == 0.0 {
                return mid;
            }
            if (value < 0.0) == negative {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        f64::midpoint(lo, hi)
    }

    fn roots(&self) -> [Complex; 4] {
        let [cubic, quadratic_coef, linear, _] = self.monic;
        let (critical, critical_count) =
            real_cubic_roots(0.75 * cubic, 0.5 * quadratic_coef, 0.25 * linear);
        let mut points = [-self.limit, self.limit, self.limit, self.limit, self.limit];
        let mut point_count = 1;
        for point in critical.into_iter().take(critical_count) {
            if point.abs() < self.limit {
                points[point_count] = point;
                point_count += 1;
            }
        }
        let mut real = [0.0; 4];
        let mut count = 0;
        for index in 0..point_count {
            let (lo, hi) = (points[index], points[index + 1]);
            let (lo_value, lo_error) = self.evaluate(lo);
            let (hi_value, hi_error) = self.evaluate(hi);
            if index != 0 && lo_value.abs() <= lo_error && count <= 2 {
                real[count] = lo;
                real[count + 1] = lo;
                count += 2;
            } else if lo_value.abs() > lo_error
                && hi_value.abs() > hi_error
                && lo_value.is_sign_negative() != hi_value.is_sign_negative()
                && count < 4
            {
                real[count] = self.real_root(lo, hi);
                count += 1;
            }
        }
        match count {
            4 => real.map(Complex::real),
            2 => self.deflate(real[0], real[1]),
            _ => self.factor(),
        }
    }

    fn deflate(&self, first: f64, second: f64) -> [Complex; 4] {
        let [a, b, _, _] = self.monic;
        let sum = first + second;
        let u = a + sum;
        // The WGSL twin rounds the product and the difference separately.
        let product = first * second;
        let v = u.mul_add(sum, b - product);
        let (lo, hi) = quadratic(u, v);
        [Complex::real(first), Complex::real(second), lo, hi]
    }

    fn factor(&self) -> [Complex; 4] {
        // Ferrari factorization also handles incidence into a medium with no real roots.
        let [c3, c2, c1, c0] = self.monic;
        let c3_sq = c3 * c3;
        // Fused where the WGSL twin (`crystal_factor`) uses `fma(-0.375, a2, ..)`.
        let depressed_p = (-0.375_f64).mul_add(c3_sq, c2);
        let depressed_q = c3.mul_add(c3_sq / 8.0 - c2 / 2.0, c1);
        // The WGSL twin (`crystal_factor`) rounds every product and sum of `r` separately.
        let r_inner = c2 / 16.0 - 3.0 * c3_sq / 256.0;
        let r_inner_product = c3 * r_inner;
        let r_middle = -c1 / 4.0 + r_inner_product;
        let r_middle_product = c3 * r_middle;
        let depressed_r = c0 + r_middle_product;
        let shift = Complex::real(-c3 / 4.0);
        if depressed_q * depressed_q == 0.0 {
            let (first, second) = quadratic(depressed_p, depressed_r);
            let root_first = complex_sqrt(first);
            let root_second = complex_sqrt(second);
            return [
                shift - root_first,
                shift + root_first,
                shift - root_second,
                shift + root_second,
            ];
        }
        let p_squared = depressed_p * depressed_p;
        let four_r = 4.0 * depressed_r;
        let resolvent = positive_resolvent(
            2.0 * depressed_p,
            p_squared - four_r,
            depressed_q * depressed_q,
        )
        .sqrt();
        // Separate roundings, as in the WGSL twin.
        let resolvent_sq = resolvent * resolvent;
        let q_over_resolvent = depressed_q / resolvent;
        let (x0, x1) = quadratic(
            resolvent,
            0.5 * (depressed_p + resolvent_sq - q_over_resolvent),
        );
        let (x2, x3) = quadratic(
            -resolvent,
            0.5 * (depressed_p + resolvent_sq + q_over_resolvent),
        );
        [shift + x0, shift + x1, shift + x2, shift + x3]
    }
}

fn positive_resolvent(a: f64, b: f64, q_sq: f64) -> f64 {
    let residual = |x: f64| (x + a).mul_add(x, b).mul_add(x, -q_sq);
    let turning = ((-a + a.mul_add(a, -3.0 * b).max(0.0).sqrt()) / 3.0).max(0.0);
    let lo = if residual(turning) <= 0.0 {
        turning
    } else {
        0.0
    };
    let hi = 1.0 + a.abs().max(b.abs()).max(q_sq);
    // Positive finite IEEE encodings preserve order. Bisecting the encodings resolves
    // a small positive resolvent relative to its own scale, even near q² / b.
    let mut lower = lo.to_bits();
    let mut upper = hi.to_bits();
    while upper - lower > 1 {
        let mid = lower + (upper - lower) / 2;
        if residual(f64::from_bits(mid)) < 0.0 {
            lower = mid;
        } else {
            upper = mid;
        }
    }
    f64::from_bits(upper)
}

fn quadratic(a: f64, b: f64) -> (Complex, Complex) {
    let center = -0.5 * a;
    let disc = center.mul_add(center, -b);
    if disc < 0.0 {
        let root = Complex(DVec2::new(center, (-disc).sqrt()));
        return (root.conj(), root);
    }
    let outer = center + disc.sqrt().copysign(center);
    let inner = if outer == 0.0 { 0.0 } else { b / outer };
    (
        Complex::real(inner.min(outer)),
        Complex::real(inner.max(outer)),
    )
}

fn complex_sqrt(x: Complex) -> Complex {
    let magnitude = x.0.length();
    Complex(DVec2::new(
        f64::midpoint(magnitude, x.0.x).sqrt(),
        (0.5 * (magnitude - x.0.x)).sqrt().copysign(x.0.y),
    ))
}

/// Ascending distinct real roots of the monic cubic x³ + a x² + b x + c.
fn real_cubic_roots(sq_coef: f64, lin_coef: f64, const_coef: f64) -> ([f64; 3], usize) {
    let offset = sq_coef / 3.0;
    let shape_p = (-offset).mul_add(offset, lin_coef / 3.0);
    // The WGSL twin (`crystal_cubic`) rounds the inner product and difference separately.
    let offset_cubed = 2.0 * offset * offset;
    let shape_q = 0.5 * (offset.mul_add(offset_cubed - lin_coef, const_coef));
    if shape_p < 0.0 {
        let radius = (-shape_p).sqrt();
        let cosine = -shape_q / (radius * radius * radius);
        if cosine.abs() < 1.0 {
            let angle = cosine.acos() / 3.0;
            let step = std::f64::consts::TAU / 3.0;
            let roots = [step + angle, step - angle, angle].map(|phase| {
                // The WGSL twin rounds the product and the difference separately (no `fma`).
                let swing = 2.0 * radius * phase.cos();
                swing - offset
            });
            return (roots, 3);
        }
    }
    let disc = shape_q
        .mul_add(shape_q, shape_p * shape_p * shape_p)
        .max(0.0)
        .sqrt();
    let cube_root = (-shape_q - disc.copysign(shape_q)).cbrt();
    let other = if cube_root == 0.0 {
        0.0
    } else {
        -shape_p / cube_root
    };
    ([cube_root + other - offset, 0.0, 0.0], 1)
}

#[cfg(test)]
#[test]
fn ferrari_resolvent_keeps_the_relative_scale_of_a_small_positive_root() {
    let q: f64 = 1e-14;
    let q_sq = q * q;
    // p=5, r=4 leaves p²−4r=9. Higher powers of the positive root
    // are negligible at this scale, so y=q²/9 to binary64 precision.
    let root = positive_resolvent(10.0, 9.0, q_sq);
    assert!((root / (q_sq / 9.0) - 1.0).abs() <= 4.0 * f64::EPSILON);
    assert!((q / root.sqrt() - 3.0).abs() <= 4.0 * f64::EPSILON);
}
