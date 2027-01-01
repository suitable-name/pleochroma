//! Independent Maxwell boundary fixtures. The oblique oracle matches S and P
//! impedances in a symmetry plane. The normal oracle diagonalizes the transverse
//! Schur complement of epsilon.

use glam::{DMat3, Mat3, Quat, Vec3};

use super::{
    boundary::{
        BoundaryChannel, BoundaryChannels, BoundaryCrystal, BoundaryIncident,
        solve_crystal_boundary,
    },
    boundary_dispatch::{choose, probabilities},
};
use crate::optics::polarization::StokesVector;

pub mod sweep;

#[derive(Clone, Copy)]
pub struct Fixture {
    pub(crate) incident: BoundaryIncident,
    pub(crate) crystal: BoundaryCrystal,
    pub(crate) stokes: StokesVector,
    pub(crate) expected: [f64; 4],
}

fn crystal(indices: Vec3, axes: Mat3, uniaxial: bool) -> BoundaryCrystal {
    BoundaryCrystal {
        indices,
        axes,
        ordinary_extraordinary: uniaxial,
    }
}

fn incident(wave: Vec3, inside: bool, second: bool) -> BoundaryIncident {
    BoundaryIncident {
        direction: wave.normalize(),
        normal: Vec3::NEG_Z,
        s_axis: Vec3::Y,
        inside,
        second_mode: second,
        carried_e: None,
    }
}

fn epsilon(c: BoundaryCrystal) -> DMat3 {
    let z = c.axes.z_axis.as_dvec3().normalize();
    let y = z.cross(c.axes.x_axis.as_dvec3()).normalize();
    let axes = DMat3::from_cols(y.cross(z), y, z);
    let indices = c.indices.as_dvec3();
    axes * DMat3::from_diagonal(indices * indices) * axes.transpose()
}

fn normal_oracle(cry: BoundaryCrystal, stokes: StokesVector) -> [f64; 4] {
    let eps = epsilon(cry);
    // Schur elimination of the longitudinal electric field gives a symmetric
    // tangential dielectric. Diagonalize it in the (s=Y,p=X) basis.
    let diag_s = eps.y_axis.y - eps.z_axis.y.powi(2) / eps.z_axis.z;
    let diag_p = eps.x_axis.x - eps.z_axis.x.powi(2) / eps.z_axis.z;
    let off = -(eps.x_axis.y - eps.z_axis.x * eps.z_axis.y / eps.z_axis.z);
    let angle = 0.5 * (2.0 * off).atan2(diag_s - diag_p);
    let (sn, cs) = angle.sin_cos();
    let radius = (diag_s - diag_p).hypot(2.0 * off);
    let n_lo = (0.5 * (diag_s + diag_p - radius)).sqrt();
    let n_hi = (0.5 * (diag_s + diag_p + radius)).sqrt();
    let refl = |index: f64| (1.0 - index) / (1.0 + index);
    let st_u = f64::from(stokes.u);
    let st_s = 0.5 * f64::from(stokes.i + stokes.q);
    let st_p = 0.5 * f64::from(stokes.i - stokes.q);
    let in_hi = (cs * sn).mul_add(st_u, (sn * sn).mul_add(st_p, cs * cs * st_s));
    let in_lo = f64::from(stokes.i) - in_hi;
    let r_lo = refl(n_lo);
    let r_hi = refl(n_hi);
    let ss_ref = (r_hi * cs).mul_add(cs, r_lo * sn * sn);
    let mixed_ref = (r_hi - r_lo) * sn * cs;
    let pp_ref = (r_hi * sn).mul_add(sn, r_lo * cs * cs);
    // Reflected p is reversed in world space because p=k×s at both sides.
    let mixed_sq = mixed_ref.mul_add(mixed_ref, ss_ref * pp_ref);
    let reflected_u = -2.0
        * (ss_ref * mixed_ref).mul_add(
            st_s,
            (mixed_ref * pp_ref).mul_add(st_p, 0.5 * mixed_sq * st_u),
        );
    [
        (r_hi * r_hi).mul_add(in_hi, r_lo * r_lo * in_lo),
        (-r_lo).mul_add(r_lo, 1.0) * in_lo,
        (-r_hi).mul_add(r_hi, 1.0) * in_hi,
        reflected_u,
    ]
}

fn normal_case(rotated: bool, stokes: StokesVector) -> Fixture {
    let rot =
        Quat::from_rotation_x(0.31) * Quat::from_rotation_y(0.53) * Quat::from_rotation_z(0.72);
    let axes = if rotated {
        Mat3::from_quat(rot)
    } else {
        Mat3::IDENTITY
    };
    let c = crystal(Vec3::new(1.43, 1.77, 2.1), axes, false);
    Fixture {
        incident: incident(Vec3::Z, false, false),
        crystal: c,
        stokes,
        expected: normal_oracle(c, stokes),
    }
}

/// A symmetry plane (xz) decouples S and P. Their ratios are obtained by imposing
/// `E_y`/`H_x` and `H_y`/`E_x` continuity directly. Values are signed normal impedances.
fn impedances(c: BoundaryCrystal, tangent: f64) -> [[f64; 2]; 2] {
    let e = epsilon(c);
    let ezz = e.z_axis.z;
    let coupling = e.x_axis.z;
    let exx = e.x_axis.x;
    let det = (-coupling).mul_add(coupling, exx * ezz);
    let root = |value: f64| {
        if value >= 0.0 {
            [value.sqrt(), 0.0]
        } else {
            [0.0, (-value).sqrt()]
        }
    };
    let s_imp = root((-tangent).mul_add(tangent, e.y_axis.y));
    let p_imp = root(det * (-tangent).mul_add(tangent, ezz));
    [s_imp, [p_imp[0] / det, p_imp[1] / det]]
}

fn air_impedances(t: f64) -> [[f64; 2]; 2] {
    let v = t * t;
    let impedance = if v < 1.0 {
        [(1.0 - v).sqrt(), 0.0]
    } else {
        [0.0, (v - 1.0).sqrt()]
    };
    [impedance; 2]
}

fn pow_reflect(before: [f64; 2], after: [f64; 2]) -> f64 {
    let (d0, d1) = (before[0] - after[0], before[1] - after[1]);
    let (s0, s1) = (before[0] + after[0], before[1] + after[1]);
    d0.mul_add(d0, d1 * d1) / s0.mul_add(s0, s1 * s1)
}

fn oblique_case(index: usize, stokes: StokesVector) -> Fixture {
    let (ns, angle, axis_turn, crystal_input, second_mode, uniaxial) = match index {
        2 => (
            Vec3::new(1.63, 1.63, 2.61),
            0.27_f32,
            0.27_f32,
            true,
            false,
            true,
        ),
        3 => (
            Vec3::new(1.73, 1.73, 1.730_03),
            0.41,
            0.53,
            false,
            false,
            true,
        ),
        4 => (Vec3::new(1.44, 1.44, 2.61), 0.28, 0.51, true, false, true),
        _ => (
            Vec3::new(1.38, 1.87, 2.14),
            0.94,
            std::f32::consts::FRAC_PI_2,
            true,
            true,
            false,
        ),
    };
    let axis = Mat3::from_rotation_y(axis_turn);
    let c = crystal(ns, axis, uniaxial);
    let direction = if index == 2 {
        axis.z_axis
    } else {
        Vec3::new(angle.sin(), 0.0, angle.cos())
    };
    let b = incident(direction, crystal_input, second_mode);
    let base_index = if crystal_input { f64::from(ns.y) } else { 1.0 };
    let tangent = base_index * b.direction.as_dvec3().normalize().x;
    let inside_z = impedances(c, tangent);
    let air_z = air_impedances(tangent);
    let (from, to) = if crystal_input {
        (inside_z, air_z)
    } else {
        (air_z, inside_z)
    };
    let r_s = pow_reflect(from[0], to[0]);
    let r_p = pow_reflect(from[1], to[1]);
    let (w_s, w_p) = if index == 4 || index == 5 {
        (f64::from(stokes.i), 0.0)
    } else {
        (
            0.5 * f64::from(stokes.i + stokes.q),
            0.5 * f64::from(stokes.i - stokes.q),
        )
    };
    let reflected = w_s.mul_add(r_s, w_p * r_p);
    let transmitted = w_s.mul_add(1.0 - r_s, w_p * (1.0 - r_p));
    let expected = if crystal_input {
        if index == 5 {
            [0.0, 0.0, w_s * r_s, 0.0]
        } else {
            [transmitted, w_s * r_s, w_p * r_p, 0.0]
        }
    } else {
        [reflected, w_s * (1.0 - r_s), w_p * (1.0 - r_p), 0.0]
    };
    Fixture {
        incident: b,
        crystal: c,
        stokes,
        expected,
    }
}

pub fn fixture(index: usize, stokes: StokesVector) -> Fixture {
    match index {
        0 => normal_case(false, stokes),
        1 => {
            let crystal = normal_case(true, stokes).crystal;
            let mut incident = incident(Vec3::new(0.31, 0.22, 0.923), false, false);
            incident.s_axis = Vec3::Z.cross(incident.direction).normalize();
            let expected =
                super::boundary_oracle::oblique_flux(crystal, incident, epsilon(crystal), stokes);
            Fixture {
                incident,
                crystal,
                stokes,
                expected,
            }
        }
        _ => oblique_case(index, stokes),
    }
}

/// These limits use textbook isotropic flux at the exact same represented directions.
/// The crystal solver still has to build and match both polarizations.
pub fn limit_fixtures() -> [Fixture; 5] {
    let index: f32 = 1.65;
    let cry = crystal(Vec3::splat(index), Mat3::IDENTITY, false);
    let critical = index.recip();
    let (below, above) = (critical - 2e-5, critical + 2e-5);
    let cases = [
        (Vec3::new(1.0, 0.0, 0.0004), false, false),
        (Vec3::new(index, 0.0, 1.0), false, true),
        (
            Vec3::new(below, 0.0, (-below).mul_add(below, 1.0).sqrt()),
            true,
            false,
        ),
        (
            Vec3::new(above, 0.0, (-above).mul_add(above, 1.0).sqrt()),
            true,
            false,
        ),
        (Vec3::Z, false, false),
    ];
    cases.map(|(wave, inside, p_pol)| {
        let inc = incident(wave, inside, false);
        let direction = inc.direction.as_dvec3().normalize();
        let crystal_n = f64::from(index);
        let (n1, n2) = if inside {
            (crystal_n, 1.0)
        } else {
            (1.0, crystal_n)
        };
        let tang = n1 * direction.x;
        let cos_i = direction.z;
        let refl = if tang >= n2 {
            1.0
        } else {
            let ratio = tang / n2;
            let cos_t = (-ratio).mul_add(ratio, 1.0).sqrt();
            if p_pol {
                (n2.mul_add(cos_i, -(n1 * cos_t)) / n2.mul_add(cos_i, n1 * cos_t)).powi(2)
            } else {
                (n1.mul_add(cos_i, -(n2 * cos_t)) / n1.mul_add(cos_i, n2 * cos_t)).powi(2)
            }
        };
        let expected = if inside {
            [1.0 - refl, refl, 0.0, 0.0]
        } else {
            [refl, 1.0 - refl, 0.0, 0.0]
        };
        let stokes = INPUTS[if p_pol { 2 } else { 1 }];
        Fixture {
            incident: inc,
            crystal: cry,
            stokes,
            expected,
        }
    })
}

#[test]
fn crystal_boundary_matches_grazing_brewster_and_critical_limits() {
    for mut f in limit_fixtures() {
        let rot = Quat::from_rotation_x(0.39) * Quat::from_rotation_z(0.73);
        f.incident.normal = rot * f.incident.normal;
        f.incident.direction = rot * f.incident.direction;
        f.incident.s_axis = rot * f.incident.s_axis;
        f.crystal.axes = Mat3::from_quat(rot);
        let solved =
            solve_crystal_boundary(f.incident, f.crystal).expect("well-defined boundary limit");
        for (slot, (power, oracle)) in observed(&solved, &f)
            .into_iter()
            .zip(f.expected)
            .enumerate()
        {
            if slot < 3 {
                // All directions were quantized by the rotation above. The greatest
                // amplification is the inverse transmitted cosine at critical incidence.
                assert!(
                    (power - oracle).abs() <= 7e-5,
                    "slot={slot}, actual={power}, expected={oracle}"
                );
            }
        }
        if f.incident.inside && f.expected[0] == 0.0 {
            assert!(solved.channels[0].is_none());
        }
    }
}

pub const INPUTS: [StokesVector; 5] = [
    StokesVector::unpolarized(1.0),
    StokesVector::new(1.0, 1.0, 0.0, 0.0),
    StokesVector::new(1.0, -1.0, 0.0, 0.0),
    StokesVector::new(1.0, 0.0, 1.0, 0.0),
    StokesVector::new(1.0, 0.0, 0.0, 1.0),
];

fn observed(response: &BoundaryChannels, f: &Fixture) -> [f64; 4] {
    let stokes = response
        .channels
        .map(|c| c.map_or(StokesVector::unpolarized(0.0), |c| c.stokes(f.stokes)));
    [
        f64::from(stokes[0].i),
        f64::from(stokes[1].i),
        f64::from(stokes[2].i),
        f64::from(stokes[0].u),
    ]
}

#[test]
fn crystal_boundary_matches_independent_field_impedances_and_normal_flux() {
    for case in 0..6 {
        for input in INPUTS {
            let f = fixture(case, input);
            let solved = solve_crystal_boundary(f.incident, f.crystal).expect("physical boundary");
            let got = observed(&solved, &f);
            for (slot, (power, oracle)) in got.into_iter().zip(f.expected).enumerate() {
                if slot != 3 || case < 2 {
                    assert!(
                        (power - oracle).abs() <= 2e-6,
                        "case={case}, slot={slot}, actual={power}, expected={oracle}"
                    );
                }
            }
            assert!(
                (got[..3].iter().sum::<f64>() - 1.0).abs() <= 2e-6,
                "case={case}, actual={got:?}"
            );
            if case == 5 {
                assert!(solved.channels[0].is_none(), "air channel is evanescent");
                assert!(
                    solved.channels[1].is_none(),
                    "fast reflected mode is evanescent"
                );
            }
        }
    }
}

#[test]
fn crystal_boundary_proposal_clamp_sweep_preserves_every_physical_channel() {
    for case in 0..6 {
        let f = fixture(case, INPUTS[3]);
        let solved = solve_crystal_boundary(f.incident, f.crystal).expect("physical boundary");
        let actual = observed(&solved, &f);
        for clamp in [0.0, 1e-4, 0.02, 0.25, 0.9] {
            for collect in [false, true] {
                let p = probabilities(&solved, collect, clamp);
                let mut expected = [0.0; 3];
                if collect {
                    expected[0] = actual[0];
                    assert_eq!(p[0], 0.0);
                }
                for (i, prob) in p.into_iter().enumerate() {
                    if prob > 0.0 {
                        let channel = solved.channels[i].expect("propagating proposals only");
                        expected[i] =
                            f64::from(prob * channel.stokes(f.stokes).scale(prob.recip()).i);
                    } else if !collect || i != 0 {
                        assert!(actual[i].abs() < 1e-12);
                    }
                }
                for (got, oracle) in expected.into_iter().zip(f.expected) {
                    assert!(
                        (got - oracle).abs() <= 2e-6,
                        "case={case}, clamp={clamp}, collect={collect}"
                    );
                }
            }
        }
    }
}

/// A channel of exactly zero power is not mixed into the proposal while another
/// channel has power (a deterministic zero is not a rare draw); the proposal still sums to one.
#[test]
fn crystal_proposal_gives_no_mass_to_a_channel_of_exactly_zero_power() {
    for case in 0..6 {
        let f = fixture(case, INPUTS[3]);
        let solved = solve_crystal_boundary(f.incident, f.crystal).expect("physical boundary");
        for collect in [false, true] {
            let p = probabilities(&solved, collect, 0.02);
            let power =
                |i: usize| solved.channels[i].map_or(0.0, BoundaryChannel::unpolarized_power);
            let total: f32 = (0..3)
                .map(|i| if collect && i == 0 { 0.0 } else { power(i) })
                .sum();
            if total > 0.0 {
                for (i, prob) in p.into_iter().enumerate() {
                    if power(i) <= 0.0 {
                        assert_eq!(prob, 0.0, "case={case}, collect={collect}, channel={i}");
                    }
                }
                assert!(
                    (p.iter().sum::<f32>() - 1.0).abs() < 1e-6,
                    "case={case}, p={p:?}"
                );
            }
        }
    }
}

const BATCHES: usize = 32;
const DRAWS: usize = 65_536;
const WEYL: u64 = 0x9E37_79B9_7F4A_7C15;

fn next_draw(state: &mut u64) -> f32 {
    *state = state.wrapping_add(WEYL);
    let mut bits = *state;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    bits ^= bits >> 31;
    ((bits >> 40) as f32) * (1.0 / 16_777_216.0)
}

fn batch(
    solved: &BoundaryChannels,
    input: StokesVector,
    case_id: usize,
    collect: bool,
    b: usize,
) -> [f64; 4] {
    let estimator_id = u64::from(collect);
    let mut seed = 0xD4EA_2C78_3D0C_BA6F_u64.wrapping_add(WEYL.wrapping_mul(b as u64))
        ^ 0xA076_1D64_78BD_642F_u64.wrapping_mul(case_id as u64 + 1)
        ^ 0xE703_7ED1_A0B4_28DB_u64.wrapping_mul(estimator_id + 1);
    let p = probabilities(solved, collect, 0.02);
    let mut sums = [0.0; 4];
    for _ in 0..DRAWS {
        if let Some(i) = choose(p, next_draw(&mut seed)) {
            let channel = solved.channels[i].expect("proposal has support");
            let sampled = channel.stokes(input).scale(p[i].recip());
            sums[i] += f64::from(sampled.i);
            if i == 0 {
                sums[3] += f64::from(sampled.u);
            }
        }
    }
    let mut means = sums.map(|sum| sum / DRAWS as f64);
    if collect && let Some(air) = solved.channels[0] {
        let leaf = air.stokes(input);
        means[0] = f64::from(leaf.i);
        means[3] = f64::from(leaf.u);
    }
    means
}

#[test]
fn crystal_boundary_both_estimators_match_oracle_with_simultaneous_99_percent_intervals() {
    for case in 0..6 {
        let f = fixture(case, INPUTS[3]);
        let solved = solve_crystal_boundary(f.incident, f.crystal).expect("physical boundary");
        for collect in [false, true] {
            let means: [[f64; 4]; BATCHES] =
                std::array::from_fn(|b| batch(&solved, f.stokes, case, collect, b));
            for (slot, &oracle) in f
                .expected
                .iter()
                .enumerate()
                .take(if case < 2 { 4 } else { 3 })
            {
                let average = means.iter().map(|m| m[slot]).sum::<f64>() / BATCHES as f64;
                let variance = means
                    .iter()
                    .map(|m| (m[slot] - average).powi(2))
                    .sum::<f64>()
                    / (BATCHES - 1) as f64;
                // Two-sided t31 critical value 4.25, tail <0.01/48 (Bonferroni).
                let half_width = 4.25 * (variance / BATCHES as f64).sqrt();
                assert!(
                    (average - oracle).abs() + half_width <= 0.006,
                    "case={case}, collect={collect}, slot={slot}, mean={average}, half-width={half_width}, oracle={oracle}"
                );
            }
        }
    }
}
