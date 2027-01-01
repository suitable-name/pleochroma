//! Comparison banks of the uniaxial Fresnel closed form: the 2x2 boundary solves against the
//! pivoted 4x4 reference solves.

use super::{
    super::{
        complex::Cplx,
        entry_solve_pair,
        frame::{UniaxialFrame, extraordinary_frame_mode, ordinary_frame_mode, uniaxial_q_roots},
        internal::internal_solve,
        reference::{
            reference_entry_solve_pair, reference_extraordinary_mode_fields,
            reference_internal_solve, reference_ordinary_mode_fields, reference_poynting_z_unit,
            reference_tangential_components,
        },
    },
    lcg,
};
use glam::Vec3;

/// Index pairs `(n_o, n_e)` of the comparison banks: quartz, sapphire, calcite, zircon and a
/// zero birefringence.
const INDEX_PAIRS: [(f32, f32); 5] = [
    (1.544, 1.553),
    (1.768, 1.760),
    (1.658, 1.486),
    (1.925, 1.984),
    (1.7, 1.7),
];

/// One hashed case of the comparison banks: indices, optic axis and the interface frame.
struct BankCase {
    n_o: f32,
    n_e: f32,
    c_axis: Vec3,
    frame: UniaxialFrame,
    /// Sine of the angle between the optic axis and the wave normal.
    axis_sin: f32,
}

impl BankCase {
    /// The optic axis lies within 1e-3 of the wave normal, where the two crystal modes
    /// coincide and both solvers are ill-conditioned.
    fn near_axis(&self) -> bool {
        self.axis_sin < 1e-3
    }
}

/// The case for `index`: the index pair and the axis kind cycle with the index, the incidence
/// cosine runs from 1 down to 0.02, so internal cases run past the critical angle. The axis is
/// uniform on the sphere in five of eight cases, and along the wave normal, along the interface
/// normal or in the interface in one each.
fn bank_case(index: u64) -> BankCase {
    let mut state = (index + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let (n_o, n_e) = INDEX_PAIRS[usize::try_from(index % 5).unwrap_or(0)];
    let cos_i = if index.is_multiple_of(13) {
        1.0
    } else {
        0.98f32.mul_add(-lcg(&mut state).abs(), 1.0)
    };
    let sin_i = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
    let k_hat = Vec3::new(sin_i, 0.0, cos_i);
    let angle = std::f32::consts::PI * lcg(&mut state);
    let height = lcg(&mut state);
    let ring = height.mul_add(-height, 1.0).max(0.0).sqrt();
    let c_axis = match (index / 5) % 8 {
        5 => k_hat,
        6 => Vec3::Z,
        7 => Vec3::new(angle.cos(), angle.sin(), 0.0),
        _ => Vec3::new(ring * angle.cos(), ring * angle.sin(), height),
    };
    let frame = UniaxialFrame::build(k_hat, Vec3::new(0.0, 0.0, -1.0), c_axis, cos_i);
    BankCase {
        n_o,
        n_e,
        c_axis,
        frame,
        axis_sin: k_hat.cross(c_axis).length(),
    }
}

/// The incident mode's own index of the internal event: `n_o`, or the direction-dependent
/// extraordinary index.
fn incident_index(case: &BankCase, incident_is_ordinary: bool) -> f32 {
    if incident_is_ordinary {
        return case.n_o;
    }
    let frame = &case.frame;
    let cos_kc = frame.gamma.mul_add(frame.cos_i, frame.alpha * frame.sin_i);
    let sin2 = cos_kc.mul_add(-cos_kc, 1.0).max(0.0);
    1.0 / (cos_kc * cos_kc / (case.n_o * case.n_o) + sin2 / (case.n_e * case.n_e)).sqrt()
}

/// `|got - expected| / (1 + |expected|)` of two complex numbers; a NaN gives infinity.
fn scaled_gap(got: Cplx, expected: Cplx) -> f32 {
    let gap = got.sub(expected).norm_sqr().sqrt() / (1.0 + expected.norm_sqr().sqrt());
    if gap.is_nan() { f32::INFINITY } else { gap }
}

/// `|got - expected| / (1 + |expected|)` of two reals; a NaN gives infinity.
fn scaled_gap_real(got: f32, expected: f32) -> f32 {
    let gap = (got - expected).abs() / (1.0 + expected.abs());
    if gap.is_nan() { f32::INFINITY } else { gap }
}

/// The largest of `gaps`.
fn largest_gap(gaps: &[f32]) -> f32 {
    gaps.iter().fold(0.0f32, |acc, &gap| acc.max(gap))
}

/// The largest scaled difference of every amplitude and flux of the 2x2 solves against the 4x4
/// reference, over both incident modes of the internal event and both polarizations of the
/// entry event.
fn amplitude_gap(case: &BankCase) -> f32 {
    let BankCase {
        n_o,
        n_e,
        c_axis,
        frame,
        ..
    } = case;
    let mut worst = 0.0f32;
    for incident_is_ordinary in [true, false] {
        let n_inc = incident_index(case, incident_is_ordinary);
        let solved = internal_solve(n_inc, *n_o, *n_e, *c_axis, frame, incident_is_ordinary);
        let expected =
            reference_internal_solve(n_inc, *n_o, *n_e, *c_axis, frame, incident_is_ordinary);
        worst = worst.max(largest_gap(&[
            scaled_gap(solved.r_o, expected.r_o),
            scaled_gap(solved.r_e, expected.r_e),
            scaled_gap(solved.t_s, expected.t_s),
            scaled_gap(solved.t_p, expected.t_p),
            scaled_gap_real(solved.flux_ro, expected.flux_ro),
            scaled_gap_real(solved.flux_re, expected.flux_re),
            scaled_gap_real(solved.flux_ts, expected.flux_ts),
            scaled_gap_real(solved.flux_tp, expected.flux_tp),
            scaled_gap_real(solved.flux_inc, expected.flux_inc),
        ]));
    }
    let (solved_s, solved_p) = entry_solve_pair(1.0, *n_o, *n_e, *c_axis, frame);
    let (expected_s, expected_p) = reference_entry_solve_pair(1.0, *n_o, *n_e, *c_axis, frame);
    for (solved, expected) in [(solved_s, expected_s), (solved_p, expected_p)] {
        worst = worst.max(largest_gap(&[
            scaled_gap(solved.r_s, expected.r_s),
            scaled_gap(solved.r_p, expected.r_p),
            scaled_gap(solved.t_o, expected.t_o),
            scaled_gap(solved.t_e, expected.t_e),
            scaled_gap_real(solved.flux_o, expected.flux_o),
            scaled_gap_real(solved.flux_e, expected.flux_e),
        ]));
    }
    worst
}

/// The largest distance between the transmitted field directions of the entry event and the
/// reference's, for cases whose optic axis is clearly off the wave normal (the direction of a
/// vanishing field is not defined); zero for the other cases.
fn direction_gap(case: &BankCase) -> f32 {
    if case.axis_sin < 0.05 {
        return 0.0;
    }
    let (solved_s, _) = entry_solve_pair(1.0, case.n_o, case.n_e, case.c_axis, &case.frame);
    let (expected_s, _) =
        reference_entry_solve_pair(1.0, case.n_o, case.n_e, case.c_axis, &case.frame);
    (solved_s.o_hat - expected_s.o_hat)
        .length()
        .max((solved_s.e_hat - expected_s.e_hat).length())
}

/// The frame-coordinate mode components and flux equal the world-space fields projected on the
/// frame, for real and evanescent normal components of the ordinary and extraordinary modes.
#[test]
fn the_frame_modes_match_the_world_space_fields() {
    let mut worst = (0.0f32, 0u64);
    for index in 0..2000u64 {
        let case = bank_case(index);
        // Along the optic axis the world-space fields vanish and the frame modes use another
        // basis (`ordinary_displacement`): nothing to compare.
        if case.near_axis() {
            continue;
        }
        let frame = &case.frame;
        for tangential in [frame.sin_i, 2.0 * frame.sin_i] {
            let roots = uniaxial_q_roots(case.n_o, case.n_e, frame, tangential);
            for (q, extraordinary) in [
                (roots.qo_plus, false),
                (roots.qo_minus, false),
                (roots.qe_plus, true),
                (roots.qe_minus, true),
            ] {
                let (mode, world) = if extraordinary {
                    (
                        extraordinary_frame_mode(case.n_o, case.n_e, frame, tangential, q),
                        reference_extraordinary_mode_fields(
                            case.n_o,
                            case.n_e,
                            case.c_axis,
                            frame.that,
                            frame.zhat,
                            tangential,
                            q,
                        ),
                    )
                } else {
                    (
                        ordinary_frame_mode(case.n_o, frame, tangential, q),
                        reference_ordinary_mode_fields(
                            case.n_o,
                            case.c_axis,
                            frame.that,
                            frame.zhat,
                            tangential,
                            q,
                        ),
                    )
                };
                let projected = reference_tangential_components(&world, frame.that, frame.s_axis);
                let mut gaps = [0.0f32; 5];
                for (slot, (got, expected)) in
                    gaps.iter_mut().zip(mode.comps.iter().zip(&projected))
                {
                    *slot = scaled_gap(*got, *expected);
                }
                gaps[4] =
                    scaled_gap_real(mode.flux(), reference_poynting_z_unit(&world, frame.zhat));
                let gap = largest_gap(&gaps);
                if gap > worst.0 {
                    worst = (gap, index);
                }
            }
        }
    }
    assert!(
        worst.0 <= 2e-5,
        "frame mode differs from the world-space field by {} (case {})",
        worst.0,
        worst.1
    );
}

/// The internal event's `|R + T - 1|` of the 2x2 solve, the worse of the two incident modes.
fn internal_energy_error(case: &BankCase) -> f32 {
    let mut worst = 0.0f32;
    for incident_is_ordinary in [true, false] {
        let n_inc = incident_index(case, incident_is_ordinary);
        let sol = internal_solve(
            n_inc,
            case.n_o,
            case.n_e,
            case.c_axis,
            &case.frame,
            incident_is_ordinary,
        );
        let reflected = sol
            .r_e
            .norm_sqr()
            .mul_add(sol.flux_re, sol.r_o.norm_sqr() * sol.flux_ro);
        let transmitted = sol
            .t_p
            .norm_sqr()
            .mul_add(sol.flux_tp, sol.t_s.norm_sqr() * sol.flux_ts);
        let error = ((reflected + transmitted) / sol.flux_inc - 1.0).abs();
        worst = worst.max(if error.is_nan() { f32::INFINITY } else { error });
    }
    worst
}

/// The 2x2 boundary solves reproduce every amplitude and flux of the pivoted 4x4 solves.
///
/// For a wave normal within 1e-3 of the optic axis the 4x4 solver is no reference: its mode
/// fields vanish there and its amplitudes are arbitrary. Those cases must conserve energy
/// instead (the frame mode fields fall back to a basis that does not vanish).
#[test]
fn the_two_by_two_solves_match_the_four_by_four_solves() {
    let mut worst_far = (0.0f32, 0u64);
    let mut worst_near = (0.0f32, 0u64);
    let mut worst_direction = (0.0f32, 0u64);
    let mut near_cases = 0u32;
    for index in 0..20_000u64 {
        let case = bank_case(index);
        let (gap, slot) = if case.near_axis() {
            near_cases += 1;
            (internal_energy_error(&case), &mut worst_near)
        } else {
            (amplitude_gap(&case), &mut worst_far)
        };
        if gap > slot.0 {
            *slot = (gap, index);
        }
        let direction = direction_gap(&case);
        if direction > worst_direction.0 {
            worst_direction = (direction, index);
        }
    }
    println!(
        "2x2 against 4x4: worst gap {:e} (case {}); optic axis within 1e-3 of the wave normal: \
         {near_cases} cases, worst energy error {:e} (case {}); worst field direction gap {:e} \
         (case {})",
        worst_far.0, worst_far.1, worst_near.0, worst_near.1, worst_direction.0, worst_direction.1
    );
    assert!(
        worst_far.0 <= 2e-5,
        "2x2 solve differs from the 4x4 solve by {} (case {})",
        worst_far.0,
        worst_far.1
    );
    assert!(
        worst_near.0 <= 1e-3,
        "near the optic axis the internal event loses or gains energy: |R + T - 1| = {} (case {})",
        worst_near.0,
        worst_near.1
    );
    assert!(
        worst_direction.0 <= 1e-3,
        "transmitted field direction differs by {} (case {})",
        worst_direction.0,
        worst_direction.1
    );
}
