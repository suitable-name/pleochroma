//! Energy conservation of the boundary over a fixed set of crystals and directions: nothing is
//! absorbed at it, so for each incident polarization the outgoing shares add up to one. The
//! same cases run through the WGSL function in `renderer::gpu::transport_check`.

use glam::{DVec3, Mat3, Quat, Vec3};

use super::INPUTS;
use crate::{
    cast::f64_to_f32,
    optics::{
        polarization::StokesVector,
        raytracer::refraction::boundary::{
            BoundaryChannel, BoundaryChannels, BoundaryCrystal, BoundaryIncident,
            first_pass_channels, solve_crystal_boundary,
        },
    },
};

/// Principal indices: sapphire, quartz, tourmaline, rutile, peridot, tanzanite, topaz, titanite.
const MATERIALS: [(&str, [f32; 3]); 8] = [
    ("sapphire", [1.7695, 1.7695, 1.7614]),
    ("quartz", [1.5443, 1.5443, 1.5534]),
    ("tourmaline", [1.644, 1.644, 1.624]),
    ("rutile", [2.616, 2.616, 2.903]),
    ("peridot", [1.654, 1.669, 1.690]),
    ("tanzanite", [1.6915, 1.6933, 1.7005]),
    ("topaz", [1.619, 1.620_95, 1.627]),
    ("titanite", [1.885, 1.891_194, 1.99]),
];
const SAPPHIRE: usize = 0;
const RUTILE: usize = 3;
const PERIDOT: usize = 4;

/// S and P polarized light of unit intensity: each sums one incident polarization.
pub const POLARIZATIONS: [StokesVector; 2] = [INPUTS[1], INPUTS[2]];

/// How far a sum may be from one: the solver's `1e-3` plus the `f32` rounding of the channels.
pub const SUM_TOLERANCE: f64 = 1.1e-3;

#[derive(Clone, Copy)]
pub struct SweepCase {
    pub label: &'static str,
    pub incident: BoundaryIncident,
    pub crystal: BoundaryCrystal,
    /// On a critical angle or on an optic axis, where a share changes steeply with the input.
    pub near_edge: bool,
}

impl SweepCase {
    pub fn describe(&self) -> String {
        format!(
            "{} direction={:?} inside={} second={} near_edge={} axes={:?}",
            self.label,
            self.incident.direction,
            self.incident.inside,
            self.incident.second_mode,
            self.near_edge,
            self.crystal.axes
        )
    }
}

fn crystal(material: usize, axes: Mat3) -> BoundaryCrystal {
    let [a, b, c] = MATERIALS[material].1;
    BoundaryCrystal {
        indices: Vec3::new(a, b, c),
        axes,
        ordinary_extraordinary: a.to_bits() == b.to_bits(),
    }
}

fn case(
    material: usize,
    axes: Mat3,
    direction: Vec3,
    (inside, second): (bool, bool),
    near_edge: bool,
) -> SweepCase {
    SweepCase {
        label: MATERIALS[material].0,
        incident: BoundaryIncident {
            direction,
            normal: Vec3::NEG_Z,
            s_axis: Vec3::Y,
            inside,
            second_mode: second,
            carried_e: None,
        },
        crystal: crystal(material, axes),
        near_edge,
    }
}

/// A fixed low-discrepancy value in `[0, 1)`.
fn weyl(i: usize, step: f64) -> f64 {
    let along = i as f64 * step;
    (along + 0.5).fract()
}

/// A fixed set of crystal orientations, spread over all rotations (Shoemake).
fn orientation(i: usize) -> Mat3 {
    // Shoemake: a split `u1` of the unit length between two circles, and an angle on each.
    let split = weyl(i, 0.618_033_988_749_894_9);
    let first_angle = std::f64::consts::TAU * weyl(i, 0.414_213_562_373_095);
    let second_angle = std::f64::consts::TAU * weyl(i, 0.732_050_807_568_877_2);
    let (low, high) = (f64_to_f32((1.0 - split).sqrt()), f64_to_f32(split.sqrt()));
    let (first_sin, first_cos) = f64_to_f32(first_angle).sin_cos();
    let (second_sin, second_cos) = f64_to_f32(second_angle).sin_cos();
    let turn = Quat::from_xyzw(
        low * first_sin,
        low * first_cos,
        high * second_sin,
        high * second_cos,
    );
    Mat3::from_quat(turn.normalize())
}

/// The direction with cosine `cos` to the facet normal and azimuth `phi`.
fn direction(cos: f64, phi: f64) -> Vec3 {
    let sin = ((1.0 - cos) * (1.0 + cos)).max(0.0).sqrt();
    let (phi_sin, phi_cos) = phi.sin_cos();
    DVec3::new(sin * phi_cos, sin * phi_sin, cos)
        .normalize()
        .as_vec3()
}

/// Cosine-weighted directions from inside and from the air.
fn general_cases(material: usize) -> Vec<SweepCase> {
    let mut cases = Vec::new();
    for i in 0..240 {
        let cos = (1.0 - weyl(i, 0.754_877_666_246_692_7)).sqrt();
        let phi = std::f64::consts::TAU * weyl(i, 0.569_840_290_998_053_2);
        let axes = orientation(i / 3);
        let d = direction(cos, phi);
        if i < 200 {
            cases.push(case(material, axes, d, (true, false), false));
            cases.push(case(material, axes, d, (true, true), false));
        } else {
            cases.push(case(material, axes, d, (false, false), false));
        }
    }
    cases
}

/// Which channels are open at the cosine `cos`; `None` where the solve fails.
fn open_set(material: usize, axes: Mat3, at: (f64, f64), second: bool) -> Option<[bool; 3]> {
    let probe = case(material, axes, direction(at.0, at.1), (true, second), true);
    solve_crystal_boundary(probe.incident, probe.crystal)
        .map(|solved| solved.channels.map(|channel| channel.is_some()))
}

/// The cosines at which a channel of either mode opens or closes, found by bisection. The solver
/// only locates the inputs; what is expected of them is energy conservation.
fn critical_cosines(material: usize, axes: Mat3, phi: f64, second: bool) -> Vec<f64> {
    let at = |cos: f64| open_set(material, axes, (cos, phi), second);
    let mut found = Vec::new();
    let mut below = (0.002, at(0.002));
    for step in 1..=64 {
        let cos = 0.002 + 0.996 * f64::from(step) / 64.0;
        let here = at(cos);
        if here != below.1 {
            let (mut lo, mut hi) = (below.0, cos);
            for _ in 0..30 {
                let mid = f64::midpoint(lo, hi);
                if at(mid) == below.1 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            found.push(f64::midpoint(lo, hi));
        }
        below = (cos, here);
    }
    found
}

/// Offsets from `1e-9` to `1e-3` on both sides of every critical cosine.
fn critical_cases(material: usize) -> Vec<SweepCase> {
    let mut cases = Vec::new();
    for turn in 0..4 {
        let axes = orientation(turn * 7 + 1);
        let phi = std::f64::consts::TAU * weyl(turn, 0.569_840_290_998_053_2);
        for second in [false, true] {
            for critical in critical_cosines(material, axes, phi, second) {
                for offset in [1e-9, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3] {
                    for cos in [critical - offset, critical + offset] {
                        let d = direction(cos, phi);
                        cases.push(case(material, axes, d, (true, second), true));
                    }
                }
            }
        }
    }
    cases
}

/// The optic axes in the principal frame (`x` alpha, `z` gamma).
fn optic_axes(material: usize) -> Vec<DVec3> {
    let [a, b, c] = MATERIALS[material].1.map(f64::from);
    if a.to_bits() == b.to_bits() {
        return vec![DVec3::Z];
    }
    let tangent = c / a * (((b - a) * (b + a)) / ((c - b) * (c + b))).sqrt();
    let (sin, cos) = tangent.atan().sin_cos();
    vec![DVec3::new(sin, 0.0, cos), DVec3::new(-sin, 0.0, cos)]
}

/// The crystal turned so that the principal-frame direction `axis` lies along `toward`.
fn turned(axis: DVec3, toward: DVec3, spin: f32) -> Mat3 {
    let toward = toward.normalize().as_vec3();
    let arc = Quat::from_rotation_arc(axis.as_vec3(), toward);
    Mat3::from_quat(Quat::from_axis_angle(toward, spin) * arc)
}

const AXIS_OFFSETS: [f64; 9] = [0.0, 1e-7, -1e-7, 1e-6, -1e-6, 1e-4, -1e-4, 1e-2, -1e-2];

/// Waves next to an optic axis, where two roots coincide: refracted onto the axis from the air,
/// and in a uniaxial crystal the ordinary wave reflected onto it.
fn axis_cases(material: usize) -> Vec<SweepCase> {
    let beta = f64::from(MATERIALS[material].1[1]);
    let mut cases = Vec::new();
    for (i, axis) in optic_axes(material).into_iter().enumerate() {
        for turn in 0..4 {
            let phi = std::f64::consts::TAU * weyl(turn + 3 * i, 0.569_840_290_998_053_2);
            let roll = turn as f32;
            let (phi_sin, phi_cos) = phi.sin_cos();
            let sin = 0.5 / beta;
            let cos = ((1.0 - sin) * (1.0 + sin)).sqrt();
            let axes = turned(axis, DVec3::new(sin * phi_cos, sin * phi_sin, cos), roll);
            for offset in AXIS_OFFSETS {
                let air = 0.5 + offset;
                let z = ((1.0 - air) * (1.0 + air)).sqrt();
                let d = DVec3::new(air * phi_cos, air * phi_sin, z);
                let d = d.normalize().as_vec3();
                cases.push(case(material, axes, d, (false, false), true));
            }
            if MATERIALS[material].1[0].to_bits() != MATERIALS[material].1[1].to_bits() {
                continue;
            }
            for tilt_cos in [0.615_91, 0.9, 0.3] {
                let d = direction(tilt_cos, phi);
                let mirrored = d.as_dvec3() * DVec3::new(1.0, 1.0, -1.0);
                let axes = turned(axis, mirrored, roll);
                for offset in AXIS_OFFSETS {
                    let d = direction(tilt_cos + offset, phi);
                    cases.push(case(material, axes, d, (true, false), true));
                }
            }
        }
    }
    cases
}

/// Both modes meeting the facet at the flat cosine `cos`, in many crystal orientations.
fn grazing_cases(material: usize, cos: f64) -> Vec<SweepCase> {
    let mut cases = Vec::new();
    for i in 0..96 {
        let phi = std::f64::consts::TAU * weyl(i, 0.569_840_290_998_053_2);
        let d = direction(cos, phi);
        for second in [false, true] {
            cases.push(case(material, orientation(i), d, (true, second), true));
        }
    }
    cases
}

/// Every case of every material.
pub fn sweep_cases() -> Vec<SweepCase> {
    (0..MATERIALS.len())
        .flat_map(|material| {
            let mut cases = general_cases(material);
            cases.extend(critical_cases(material));
            cases.extend(axis_cases(material));
            cases
        })
        .collect()
}

/// The single cases the boundary probe found wrong: sapphire next to its optic axis (one mode
/// only), peridot at a tangency (sum 0) and rutile at grazing incidence (sum 17.6).
pub fn named_cases() -> Vec<SweepCase> {
    let mut cases = axis_cases(SAPPHIRE);
    cases.extend(critical_cases(PERIDOT));
    cases.extend(grazing_cases(PERIDOT, 0.015_14));
    cases.extend(grazing_cases(RUTILE, 0.025_2));
    cases
}

/// The intensity of the air, first and second channel for `input`.
pub fn shares(solved: &BoundaryChannels, input: StokesVector) -> [f64; 3] {
    solved.channels.map(|channel| {
        channel.map_or(0.0, |channel: BoundaryChannel| {
            f64::from(channel.stokes(input).i)
        })
    })
}

/// Every share between zero and one and every sum one, for both incident polarizations.
fn assert_conserves(case: &SweepCase) {
    let solved = solve_crystal_boundary(case.incident, case.crystal);
    let Some(solved) = solved else {
        panic!("the solve failed: {}", case.describe());
    };
    for input in POLARIZATIONS {
        let got = shares(&solved, input);
        assert!(
            got.iter()
                .all(|share| (-1e-6..=1.0 + SUM_TOLERANCE).contains(share)),
            "shares {got:?}: {}",
            case.describe()
        );
        assert!(
            (got.iter().sum::<f64>() - 1.0).abs() <= SUM_TOLERANCE,
            "shares {got:?}: {}",
            case.describe()
        );
    }
}

/// Rules A and B: no solve fails and no light appears or disappears. Fails
/// where a tangency or a grazing wave leaves a sum away from one.
#[test]
fn the_boundary_conserves_energy_over_the_sweep() {
    for case in sweep_cases() {
        assert_conserves(&case);
    }
}

/// The near-axis, tangent and grazing cases of the probe keep all their light
/// and no more.
#[test]
fn the_probed_boundary_cases_conserve_energy() {
    for case in named_cases() {
        assert_conserves(&case);
    }
}

fn bits(channel: BoundaryChannel) -> Vec<u32> {
    let mut bits: Vec<u32> = channel
        .k
        .to_array()
        .into_iter()
        .chain(channel.s.to_array())
        .map(f32::to_bits)
        .collect();
    for input in INPUTS {
        let out = channel.stokes(input);
        bits.extend([out.i, out.q, out.u, out.v].map(f32::to_bits));
    }
    if let Some((e, second, index)) = channel.field {
        bits.extend(e.to_array().map(f32::to_bits));
        bits.extend([u32::from(second), index.to_bits()]);
    }
    bits
}

/// A solve whose first pass conserves energy is returned unchanged. Fails
/// when the second pass or the correction touches it.
#[test]
fn an_ordinary_solve_is_bit_for_bit_the_first_pass() {
    let mut compared = 0;
    let mut total = 0;
    for material in 0..MATERIALS.len() {
        for case in general_cases(material) {
            total += 1;
            let Some(first) = first_pass_channels(case.incident, case.crystal) else {
                continue;
            };
            let conserves = POLARIZATIONS
                .iter()
                .all(|&input| (shares(&first, input).iter().sum::<f64>() - 1.0).abs() <= 9e-4);
            if !conserves {
                continue;
            }
            compared += 1;
            let solved = solve_crystal_boundary(case.incident, case.crystal)
                .expect("the first pass solved it");
            assert_eq!(
                solved.channels.map(|channel| channel.map(bits)),
                first.channels.map(|channel| channel.map(bits)),
                "{}",
                case.describe()
            );
        }
    }
    assert!(compared * 100 >= total * 95, "{compared} of {total}");
}

/// Rule C: a wave without incident flux (a companion color at a flat angle) is
/// reflected into itself with all of its light.
/// Fails on a solver that drops it.
#[test]
fn a_wave_without_incident_flux_is_reflected_into_itself() {
    let back = Vec3::new(0.6, 0.0, -0.8);
    let entry = case(SAPPHIRE, orientation(5), back, (false, false), false);
    let solved = solve_crystal_boundary(entry.incident, entry.crystal).expect("a flat limit");
    let air = solved.channels[0].expect("the reflected air wave");
    assert!((air.k - back).length() <= 1e-6 && (air.s - back).length() <= 1e-6);
    assert!(solved.channels[1].is_none() && solved.channels[2].is_none());
    for input in INPUTS {
        let out = air.stokes(input);
        let off = [
            out.i - input.i,
            out.q - input.q,
            out.u - input.u,
            out.v - input.v,
        ];
        assert!(
            off.iter().all(|d| d.abs() <= 1e-6),
            "{input:?} gave {out:?}"
        );
    }
    for second in [false, true] {
        let inner = case(SAPPHIRE, orientation(5), back, (true, second), false);
        let solved = solve_crystal_boundary(inner.incident, inner.crystal).expect("a flat limit");
        let (own, other) = if second { (2, 1) } else { (1, 2) };
        let channel = solved.channels[own].expect("the wave itself");
        assert!(solved.channels[0].is_none() && solved.channels[other].is_none());
        assert!((channel.k - back).length() <= 1e-6, "{:?}", channel.k);
        assert!(channel.field.is_some_and(|(_, label, _)| label == second));
        assert!((channel.unpolarized_power() - 1.0).abs() <= 1e-6);
    }
}
