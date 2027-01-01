//! Maxwell eigenfields and the radiation condition for a dielectric half-space.

use glam::{DMat3, DVec2, DVec3};

use super::{
    boundary_math::{Complex, Field},
    boundary_roots::Dielectric,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Mode {
    pub(super) wave: DVec3,
    pub(super) e: Field,
    pub(super) h: Field,
    pub(super) power: f64,
    pub(super) propagates: bool,
}

impl Mode {
    pub(super) fn new(q: Field, e: Field) -> Self {
        let h = q.cross(e);
        let real_wave = q.im == DVec3::ZERO;
        Self {
            wave: q.re,
            e,
            h,
            power: if real_wave {
                Field::normal_power(e, h)
            } else {
                0.0
            },
            propagates: real_wave,
        }
    }

    pub(super) fn components(self) -> [Complex; 4] {
        [
            self.e.component(0),
            self.e.component(1),
            self.h.component(0),
            self.h.component(1),
        ]
    }

    pub(super) fn energy_direction(self) -> DVec3 {
        (self.e.re.cross(self.h.re) + self.e.im.cross(self.h.im)).normalize_or_zero()
    }
}

pub(super) fn iso_pair(q: Field, index: f64) -> [Mode; 2] {
    // In the transport frame the S axis is local Y. The exact local wave can have both
    // tangential components, so project S rather than inferring its azimuth from a
    // roundoff-sized tangential wavevector at the pole.
    let wave_len_sq = q.re.length_squared();
    let s = (DVec3::Y - (q.re.y / wave_len_sq) * q.re).normalize();
    let p = q.cross(Field::real(s));
    [
        Mode::new(q, Field::real(s)),
        Mode::new(
            q,
            Field {
                re: p.re / index,
                im: p.im / index,
            },
        ),
    ]
}

fn wave_matrix(q: Field, epsilon: DMat3) -> [Field; 3] {
    let re_sq = q.re.length_squared() - q.im.length_squared();
    let im_sq = 2.0 * q.re.dot(q.im);
    std::array::from_fn(|i| {
        let axis = [DVec3::X, DVec3::Y, DVec3::Z][i];
        Field {
            re: epsilon.col(i) - re_sq * axis + q.re[i] * q.re - q.im[i] * q.im,
            im: -im_sq * axis + q.re[i] * q.im + q.im[i] * q.re,
        }
    })
}

/// The largest exterior product of rows gives a null vector for a rank-two matrix.
/// At an actual repeated polarization root the matrix has rank one.
fn eigenfields(q: Field, epsilon: DMat3) -> [Option<Mode>; 2] {
    let [a, b, c] = wave_matrix(q, epsilon);
    let mut cross = a.cross(b);
    for other in [b.cross(c), c.cross(a)] {
        if other.norm_sq() > cross.norm_sq() {
            cross = other;
        }
    }
    let scale = a.norm_sq().max(b.norm_sq()).max(c.norm_sq());
    if cross.norm_sq() > (96.0 * f64::EPSILON * scale).powi(2) {
        return [cross.unit().map(|e| Mode::new(q, e)), None];
    }
    degenerate_fields(q, strongest_row([a, b, c]))
}

/// The longest row of the wave matrix: the normal of the field plane when its rank is one.
fn strongest_row([a, b, c]: [Field; 3]) -> Field {
    let mut row = if a.norm_sq() > b.norm_sq() { a } else { b };
    if c.norm_sq() > row.norm_sq() {
        row = c;
    }
    row
}

/// Two fields of one root in the plane normal to `row`.
fn degenerate_fields(q: Field, row: Field) -> [Option<Mode>; 2] {
    let seed = if row.re.x.abs() < 0.8 * row.re.length() {
        DVec3::X
    } else {
        DVec3::Y
    };
    let Some(e0) = row.cross(Field::real(seed)).unit() else {
        return [None; 2];
    };
    let Some(e1) = row.cross(e0).unit() else {
        return [None; 2];
    };
    let m0 = Mode::new(q, e0);
    let m1 = Mode::new(q, e1);
    // Diagonalize the Hermitian normal-power form on the degenerate real subspace.
    // The rank-one Maxwell matrix has a real basis at a propagating repeated root.
    if q.im != DVec3::ZERO {
        return [Some(m0), Some(m1)];
    }
    let mixed = f64::midpoint(Field::normal_power(e0, m1.h), Field::normal_power(e1, m0.h));
    let phi = 0.5 * (2.0 * mixed).atan2(m0.power - m1.power);
    let (sin, cos) = phi.sin_cos();
    [
        Some(Mode::new(q, Field::real(cos * e0.re + sin * e1.re))),
        Some(Mode::new(q, Field::real(cos * e1.re - sin * e0.re))),
    ]
}

/// The two waves that leave the boundary on the side `into`: exactly two exist in a lossless
/// half-space. The first pass selects them by their flux; where it finds fewer than two (two
/// roots that coincide), the second pass builds the pair.
pub(super) fn outgoing(crystal: Dielectric, tangent: DVec2, into: f64) -> Option<[Mode; 2]> {
    outgoing_first_pass(crystal, tangent, into)
        .or_else(|| outgoing_by_construction(crystal, tangent, into))
}

/// Forward/backward are determined by normal energy flow or exponential decay. The sign of
/// the normal wavevector alone is insufficient in a crystal.
pub(super) fn outgoing_first_pass(
    crystal: Dielectric,
    tangent: DVec2,
    into: f64,
) -> Option<[Mode; 2]> {
    let roots = crystal.roots(tangent);
    if crystal.isotropic {
        return Some(iso_pair(
            Field::from_wave(tangent, roots[if into > 0.0 { 2 } else { 0 }]),
            crystal.indices.y,
        ));
    }
    let mut out = [None; 2];
    let mut tangent_modes = [None; 2];
    let mut n = 0;
    let mut n_tangent = 0;
    let epsilon = crystal.tensor();
    for (i, root) in roots.into_iter().enumerate() {
        let equal = |other: &Complex| {
            (other.0 - root.0).length() <= 32.0 * f64::EPSILON * crystal.indices.max_element()
        };
        if roots[..i].iter().any(equal) || root.0.y * into < 0.0 {
            continue;
        }
        let repeated = roots[i + 1..].iter().any(equal);
        let q = Field::from_wave(tangent, root);
        for mut mode in eigenfields(q, epsilon).into_iter().flatten() {
            // At a tangency two opposite-flux roots coalesce into one zero-flux field.
            // Retain that field as the limiting radiation-condition column on either side.
            if repeated
                && root.0.y == 0.0
                && mode.power.abs() < 128.0 * f64::EPSILON * crystal.indices.max_element()
            {
                if n_tangent < 2 {
                    mode.power = 0.0;
                    tangent_modes[n_tangent] = Some(mode);
                    n_tangent += 1;
                }
            } else if (root.0.y != 0.0 || into * mode.power > 0.0) && n < 2 {
                out[n] = Some(mode);
                n += 1;
            }
        }
    }
    for mode in tangent_modes.into_iter().flatten() {
        if n < 2 {
            out[n] = Some(mode);
            n += 1;
        }
    }
    Some([out[0]?, out[1]?])
}

/// Two coincident real roots with a flux above this fraction of the largest index are two fields
/// of one wave; below it they are one tangent field. Twin of the WGSL `crystal_coincident`.
const TANGENT_PAIR_FLUX: f64 = 0.05;

/// The second pass: the decaying waves of the side, then the real waves in order of outward flux.
fn outgoing_by_construction(crystal: Dielectric, tangent: DVec2, into: f64) -> Option<[Mode; 2]> {
    let roots = crystal.roots(tangent);
    let epsilon = crystal.tensor();
    let index_max = crystal.indices.max_element();
    let mut chosen = [None; 2];
    let mut real = [None; 2];
    let mut used = [false; 4];
    for (i, root) in roots.into_iter().enumerate() {
        if used[i] {
            continue;
        }
        let twin = (i + 1..4).find(|&j| {
            !used[j] && (roots[j].0 - root.0).length() <= 32.0 * f64::EPSILON * index_max
        });
        if let Some(j) = twin {
            used[j] = true;
        }
        let q = Field::from_wave(tangent, root);
        if root.0.y != 0.0 {
            if root.0.y * into > 0.0 {
                let wanted = if twin.is_some() { 2 } else { 1 };
                for mode in eigenfields(q, epsilon).into_iter().flatten().take(wanted) {
                    push_mode(&mut chosen, mode);
                }
            }
            continue;
        }
        let fields = if twin.is_some() {
            coincident_fields(q, epsilon, index_max)
        } else {
            eigenfields(q, epsilon)
        };
        for mode in fields.into_iter().flatten() {
            keep_strongest(&mut real, mode, into);
        }
    }
    for mut mode in real.into_iter().flatten() {
        // A tangent field whose rounded flux points back is the limit of an outgoing one.
        if mode.power * into < 0.0 {
            mode.power = 0.0;
        }
        push_mode(&mut chosen, mode);
    }
    Some([chosen[0]?, chosen[1]?])
}

/// The fields of a real root that two roots share: two of one wave, or one tangent field.
fn coincident_fields(q: Field, epsilon: DMat3, index_max: f64) -> [Option<Mode>; 2] {
    match eigenfields(q, epsilon) {
        [Some(mut one), None] if one.power.abs() <= TANGENT_PAIR_FLUX * index_max => {
            one.power = 0.0;
            [Some(one), None]
        }
        [Some(_), None] => degenerate_fields(q, strongest_row(wave_matrix(q, epsilon))),
        pair => pair,
    }
}

fn push_mode(pair: &mut [Option<Mode>; 2], mode: Mode) {
    if let Some(slot) = pair.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(mode);
    }
}

/// Keeps the two modes with the largest flux towards `into`, the first found before an equal one.
fn keep_strongest(best: &mut [Option<Mode>; 2], mode: Mode, into: f64) {
    let outward = mode.power * into;
    let beats = |held: Option<Mode>| held.is_none_or(|held| outward > held.power * into);
    if beats(best[0]) {
        best[1] = best[0];
        best[0] = Some(mode);
    } else if beats(best[1]) {
        best[1] = Some(mode);
    }
}

/// Accurate natural eigenbasis for a specified real wave normal. Diagonalizing the
/// transverse impermeability uses the same shifted problem as the indicatrix. In the
/// repeated case electric fields are resolved by the incident polarization at the interface.
pub(super) fn incident_eigenfields(
    crystal: Dielectric,
    direction: DVec3,
    ordinary_extraordinary: bool,
) -> ([(f64, DVec3); 2], bool) {
    let indices = crystal.indices;
    let beta = indices.y;
    let wave = crystal.axes.transpose() * direction;
    let seed = if wave.x.abs() < 0.8 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let perp_s = wave.cross(seed).normalize();
    let perp_p = perp_s.cross(wave);
    let inverse_sq = indices.recip() * indices.recip();
    let middle = inverse_sq.y;
    let shift = (beta - indices) * (beta + indices) * inverse_sq * middle;
    let ss = (perp_s * perp_s).dot(shift);
    let pp = (perp_p * perp_p).dot(shift);
    let sp = (perp_s * perp_p).dot(shift);
    let radius = (ss - pp).hypot(2.0 * sp);
    let repeated = radius <= 128.0 * f64::EPSILON * shift.abs().max_element();
    let phi = 0.5 * (2.0 * sp).atan2(ss - pp);
    let (sin, cos) = phi.sin_cos();
    let fast = perp_s * cos + perp_p * sin;
    let slow = perp_p * cos - perp_s * sin;
    let mid = middle + f64::midpoint(ss, pp);
    let make = |eigenvalue: f64, field: DVec3| {
        (
            eigenvalue.sqrt().recip(),
            (crystal.axes * (inverse_sq * field)).normalize(),
        )
    };
    // The WGSL twin adds `0.5 * radius` without an explicit `fma`; the product is exact.
    let half_radius = 0.5 * radius;
    let modes = [make(mid + half_radius, fast), make(mid - half_radius, slow)];
    if let Some(axis) = crystal.optic_axis {
        let ordinary_is_slow = (indices.y > indices.x) || (indices.y > indices.z);
        // The on-axis tolerance is the WGSL twin's `9.536743e-7` (`crystal_natural`,
        // 8 f32 epsilons), not 8 f64 epsilons: a direction stored as f32 is on the axis to that
        // scale only, and the two modes of a uniaxial crystal are degenerate there.
        let axis_tolerance = 8.0 * f64::from(f32::EPSILON);
        let at_axis = direction.cross(axis).length_squared() <= axis_tolerance * axis_tolerance;
        let [first, second] = modes;
        return (
            if ordinary_extraordinary && ordinary_is_slow {
                [second, first]
            } else {
                [first, second]
            },
            at_axis,
        );
    }
    (modes, repeated)
}
