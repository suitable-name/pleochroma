//! The Henyey-Greenstein phase check: the case bank, the two ULP budgets (ordinary and the
//! near-degenerate corner), the merge of their results, and `run_hg_phase`.

use crate::{
    optics::raytracer::henyey_greenstein_phase,
    renderer::gpu::{
        compute,
        self_check_error::{InCheck, SelfCheck},
    },
};

use super::super::{SHADER_SRC, UlpAccumulator, UlpCheckResult};

// ---------------------------------------------------------------------------------
// GPU port: optics::raytracer::henyey_greenstein_phase.
// Compared against the real CPU function.
// ---------------------------------------------------------------------------------

/// One input case for the hg phase check.
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct HgPhaseCase {
    cos_theta: f32,
    g: f32,
    _pad0: f32,
    _pad1: f32,
}

/// ULP budget for every case outside the near-degenerate corner.
///
/// See [`is_hg_phase_near_degenerate`]. `pow(x, 1.5)` diverges across platforms more than the
/// `sqrt`/`exp` calls of the other budgets, so this leaves headroom above them. The NEE path
/// evaluates the phase directly as a MIS density, so the budget stays tight.
const HG_PHASE_ULP_BUDGET: u32 = 64;

/// ULP budget for the near-degenerate corner of [`is_hg_phase_near_degenerate`].
///
/// There `g` and `cos_theta` are near the SAME extreme (both near +1 or both near -1), the
/// denominator `1 + g^2 - 2*g*cos_theta` sits below
/// [`HG_PHASE_NEAR_DEGENERATE_DENOMINATOR`] and near its `1e-6` clamp, and `pow(x, 1.5)`
/// amplifies the rounding difference between CPU `mul_add` and GPU `fma`. The wide budget is
/// confined to this corner: the NEE path evaluates the phase directly for its MIS weight, so a
/// real porting error must not hide behind this headroom. The opposite-sign corners (a strong
/// forward lobe seen from behind) have a denominator of about 3 to 4 and nothing degenerate;
/// they take the ordinary budget.
const HG_PHASE_NEAR_DEGENERATE_ULP_BUDGET: u32 = 16384;

/// The denominator `1 + g^2 - 2*g*cos_theta` below which a phase case is near-degenerate.
///
/// The largest denominator of the same-sign corner (`g` and `cos_theta` both at least 0.9 in
/// absolute value, the same sign) is at `g = cos_theta = 0.9`: `1 + 0.81 - 1.62 = 0.19`. So 0.2
/// keeps the same-sign cases that took the wide budget when the corner was named by `|g|` and
/// `|cos_theta|`, and every opposite-sign case, whose denominator is about 3 to 4, takes the
/// ordinary budget. Nothing is loosened.
const HG_PHASE_NEAR_DEGENERATE_DENOMINATOR: f32 = 0.2;

/// Absolute floor for the phase comparison outside the near-degenerate corner.
///
/// The smallest phase of the bank is 4.06e-4 (`g = -0.98`, `cos_theta = 1`), where one ULP is
/// 2^-35 and the budget of 64 ULP is 1.9e-9. The floor sits below that, so the ULP budget decides
/// every case of the bank: a wrong constant of a relative size above the budget fails at every
/// `g`, the strong backward lobe included.
const HG_PHASE_ABS_FLOOR: f32 = 1e-9;

/// Absolute floor for the phase comparison in the near-degenerate corner.
///
/// Near `cos_theta -> 1, g -> 1` (or `-1, -1`) the phase spikes as the denominator approaches
/// its clamp, and the spike value is numerically sensitive; the floor keeps that regime from
/// dominating the ULP budget. Only the same-sign corner has such a spike.
const HG_PHASE_NEAR_DEGENERATE_ABS_FLOOR: f32 = 1e-3;

/// The denominator `1 + g^2 - 2*g*cos_theta` of the phase function. Plain arithmetic: this
/// classifies a case and is not a twin of the shader.
fn hg_phase_denominator(case: &HgPhaseCase) -> f32 {
    // Named products keep the plain rounding of the classification.
    let g_squared = case.g * case.g;
    let cross = 2.0 * case.g * case.cos_theta;
    1.0 + g_squared - cross
}

/// True when the denominator of the phase is below [`HG_PHASE_NEAR_DEGENERATE_DENOMINATOR`]:
/// `g` and `cos_theta` are near the same extreme.
///
/// This is the corner [`HG_PHASE_NEAR_DEGENERATE_ULP_BUDGET`] covers.
fn is_hg_phase_near_degenerate(case: &HgPhaseCase) -> bool {
    hg_phase_denominator(case) < HG_PHASE_NEAR_DEGENERATE_DENOMINATOR
}

/// Merges the near-degenerate accumulator's [`UlpCheckResult`] into the ordinary one, so
/// [`run_hg_phase`] still reports one result. `primary` supplies the label.
/// Counts are summed and the raw maximum is the maximum over both groups. The winning
/// group is the one that failed its own budget if only one did, else the one with the larger
/// `max_ulp`; its `max_ulp`, `argmax`, `budget` and `abs_floor` are carried together, so
/// `max_ulp == argmax.ulp` and the budget and floor are the ones that judged that comparison.
fn merge_hg_phase_results(
    mut primary: UlpCheckResult<HgPhaseCase>,
    secondary: UlpCheckResult<HgPhaseCase>,
) -> UlpCheckResult<HgPhaseCase> {
    // A failing group's `max_ulp` and `argmax` must win over a passing group's. Otherwise the
    // corner's within-budget maximum (budget 16384) could be reported as the argmax of a failure
    // in the ordinary group (budget 64). Decided before the counts are summed below.
    let secondary_wins = if primary.passed() == secondary.passed() {
        secondary.max_ulp > primary.max_ulp
    } else {
        !secondary.passed()
    };
    primary.total_comparisons += secondary.total_comparisons;
    primary.over_budget_count += secondary.over_budget_count;
    primary.exempted_count += secondary.exempted_count;
    primary.max_raw_ulp = primary.max_raw_ulp.max(secondary.max_raw_ulp);
    if secondary_wins {
        primary.max_ulp = secondary.max_ulp;
        primary.argmax = secondary.argmax;
        primary.budget = secondary.budget;
        primary.abs_floor = secondary.abs_floor;
    }
    primary
        .over_budget_samples
        .extend(secondary.over_budget_samples);
    primary.over_budget_samples.truncate(8);
    primary
}

fn build_hg_phase_cases() -> Vec<HgPhaseCase> {
    let mut cases = Vec::new();
    let cos_thetas: Vec<f32> = (0..=20).map(|i| (i as f32).mul_add(0.1, -1.0)).collect();
    let gs = [-0.95f32, -0.7, -0.4, -0.1, 0.0, 0.1, 0.4, 0.7, 0.95];
    for &ct in &cos_thetas {
        for &g in &gs {
            cases.push(HgPhaseCase {
                cos_theta: ct,
                g,
                _pad0: 0.0,
                _pad1: 0.0,
            });
        }
    }
    // Adversarial: exact forward/backward directions, near-isotropic g, near-extreme g and
    // the exact g == 0 case. Pairs with `cos_theta` and `g` both at an extreme (e.g. 1.0 and
    // 0.999) drive the denominator `1 + g^2 - 2*g*cos_theta` down to its `1e-6` clamp. That is
    // a genuine near-singularity, and CPU and GPU rounding can land on either side of the floor.
    // `pow` then amplifies the difference. `g = 0.98` keeps the case strongly peaked without
    // sitting on the singularity.
    let adversarial = [
        (1.0f32, 0.98),
        (1.0, -0.98),
        (-1.0, 0.98),
        (-1.0, -0.98),
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.5, 1e-4),
        (0.5, -1e-4),
    ];
    for &(ct, g) in &adversarial {
        cases.push(HgPhaseCase {
            cos_theta: ct,
            g,
            _pad0: 0.0,
            _pad1: 0.0,
        });
    }
    cases
}

fn cpu_hg_phase(c: &HgPhaseCase) -> f32 {
    henyey_greenstein_phase(c.cos_theta, c.g)
}

/// Runs the hg phase check against the CPU reference.
///
/// # Errors
///
/// A [`SelfCheckError`](crate::renderer::gpu::self_check_error::SelfCheckError) naming the check
/// when the dispatch or the readback fails or the context recorded a GPU failure.
///
/// # Panics
///
/// If the number of cases does not fit in `u32`, which the fixed case table never reaches.
pub fn run_hg_phase(
    ctx: &crate::renderer::gpu::GpuContext,
) -> SelfCheck<UlpCheckResult<HgPhaseCase>> {
    let cases = build_hg_phase_cases();
    let total = cases.len();
    let in_buf = compute::upload(
        &ctx.device,
        "hg phase in",
        &cases,
        wgpu::BufferUsages::STORAGE,
    );
    let out_buf = compute::zeroed_buffer::<f32>(
        &ctx.device,
        "hg phase out",
        total,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let pipeline =
        compute::create_compute_pipeline(&ctx.device, "hg_phase_main", SHADER_SRC, "hg_phase_main");
    let bind_group = compute::bind_buffers(
        &ctx.device,
        "hg phase bind group",
        &pipeline,
        &[(30, &in_buf), (31, &out_buf)],
    );
    let workgroups = u32::try_from(total)
        .expect("the dispatched case count fits in u32")
        .div_ceil(64);
    compute::dispatch_and_wait(
        &ctx.device,
        &ctx.queue,
        &pipeline,
        &bind_group,
        (workgroups, 1, 1),
    )
    .in_check("scattering::run")?;
    let gpu_out: Vec<f32> = ctx.checked_readback(&out_buf, total, "scattering::run")?;

    // Two accumulators, not one -- the near-degenerate corner
    // (`is_hg_phase_near_degenerate`) is checked against the wide budget, every other
    // case against the tight one, so a real porting error on the path that matters
    // (the NEE path, see `HG_PHASE_NEAR_DEGENERATE_ULP_BUDGET`'s doc comment) cannot
    // hide behind headroom the corner alone needs.
    let mut ordinary = UlpAccumulator::new(
        "henyey_greenstein_phase",
        HG_PHASE_ULP_BUDGET,
        HG_PHASE_ABS_FLOOR,
    );
    let mut near_degenerate = UlpAccumulator::new(
        "henyey_greenstein_phase (near g,cos_theta -> +-1)",
        HG_PHASE_NEAR_DEGENERATE_ULP_BUDGET,
        HG_PHASE_NEAR_DEGENERATE_ABS_FLOOR,
    );
    for (idx, case) in cases.iter().enumerate() {
        let acc = if is_hg_phase_near_degenerate(case) {
            &mut near_degenerate
        } else {
            &mut ordinary
        };
        acc.record(case, "phase", cpu_hg_phase(case), gpu_out[idx]);
    }
    Ok(merge_hg_phase_results(
        ordinary.finish(),
        near_degenerate.finish(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Outside the near-degenerate corner, a phase function whose constant is off
    /// by a relative 2.5e-4 fails the bank's own tolerance wherever the phase is of the size of
    /// the isotropic value (about 0.08): the absolute floor (1e-6) is far below such a value and
    /// the budget (64 ULP) is far below 2.5e-4 (about 2000 ULP).
    #[test]
    fn a_relative_error_of_2_5e_minus_4_in_the_phase_constant_fails_the_bank() {
        let mut checked = 0usize;
        for case in build_hg_phase_cases() {
            let phase = cpu_hg_phase(&case);
            if is_hg_phase_near_degenerate(&case) || phase < 0.05 {
                continue;
            }
            let mut acc = UlpAccumulator::new("phase", HG_PHASE_ULP_BUDGET, HG_PHASE_ABS_FLOOR);
            acc.record(&case, "phase", phase, phase * (1.0 + 2.5e-4));
            assert!(
                !acc.finish().passed(),
                "g {} cos {}",
                case.g,
                case.cos_theta
            );
            checked += 1;
        }
        assert!(
            checked >= 20,
            "only {checked} cases of the bank were checked"
        );
    }

    fn phase_case(cos_theta: f32, g: f32) -> HgPhaseCase {
        HgPhaseCase {
            cos_theta,
            g,
            _pad0: 0.0,
            _pad1: 0.0,
        }
    }

    /// The opposite-sign corners (a strong forward lobe seen from behind) have a
    /// denominator of about 3 to 4, nothing degenerate, so they are held to the tight budget and
    /// floor: a phase off by a relative 1e-3, or a zero, fails there.
    #[test]
    fn the_opposite_sign_corners_of_the_phase_bank_are_held_to_the_tight_tolerance() {
        for (ct, g) in [(-1.0, 0.95), (1.0, -0.98), (-0.9, 0.9), (0.9, -0.9)] {
            assert!(!is_hg_phase_near_degenerate(&phase_case(ct, g)), "{ct} {g}");
        }
        for (ct, g) in [(1.0, 0.95), (-1.0, -0.98), (0.9, 0.9)] {
            assert!(is_hg_phase_near_degenerate(&phase_case(ct, g)), "{ct} {g}");
        }
        let corners: Vec<HgPhaseCase> = build_hg_phase_cases()
            .into_iter()
            .filter(|c| c.g * c.cos_theta < 0.0)
            .inspect(|c| assert!(!is_hg_phase_near_degenerate(c)))
            .filter(|c| c.g.abs() >= 0.9 && c.cos_theta.abs() >= 0.9)
            .collect();
        // The grid's g = +-0.95 against cos = +-1 and +-0.9 gives four opposite-sign corners,
        // the adversarial (1, -0.98) and (-1, 0.98) two more.
        assert_eq!(corners.len(), 6, "the opposite-sign corners of the bank");
        for case in &corners {
            let phase = cpu_hg_phase(case);
            assert!(
                phase > HG_PHASE_ABS_FLOOR,
                "the floor exempts g {} cos {}: phase {phase}",
                case.g,
                case.cos_theta
            );
            for gpu in [phase * (1.0 + 1.0e-3), 0.0] {
                let mut acc = UlpAccumulator::new("phase", HG_PHASE_ULP_BUDGET, HG_PHASE_ABS_FLOOR);
                acc.record(case, "phase", phase, gpu);
                assert!(
                    !acc.finish().passed(),
                    "g {} cos {} accepts {gpu}",
                    case.g,
                    case.cos_theta
                );
            }
        }
    }

    /// Merging the two accumulators keeps the maximum genuine ULP over
    /// both groups and sums the exempted counts, also when the group that fails wins the argmax
    /// with the smaller maximum; the merged tuple obeys the record invariant.
    #[test]
    fn merged_hg_phase_results_keep_both_maxima_and_the_exempted_sum() {
        let case = phase_case(0.0, 0.0);
        let mut ordinary = UlpAccumulator::new("o", HG_PHASE_ULP_BUDGET, HG_PHASE_ABS_FLOOR);
        // 29 ULP apart, no exemption: both maxima are 29.
        let base = 0.5_f32;
        ordinary.record(&case, "phase", base, f32::from_bits(base.to_bits() + 29));
        // Over the budget and failing, with a smaller maximum than the corner's.
        ordinary.record(&case, "phase", base, f32::from_bits(base.to_bits() + 100));
        let ordinary = ordinary.finish();
        assert_eq!((ordinary.max_ulp, ordinary.max_raw_ulp), (100, 100));
        let mut corner = UlpAccumulator::new(
            "c",
            HG_PHASE_NEAR_DEGENERATE_ULP_BUDGET,
            HG_PHASE_NEAR_DEGENERATE_ABS_FLOOR,
        );
        corner.record(&case, "phase", base, f32::from_bits(base.to_bits() + 5000));
        // Exempted by the floor: tiny values far apart in ULPs.
        corner.record(&case, "phase", 1e-9, 2e-9);
        let corner = corner.finish();
        assert_eq!(corner.exempted_count, 1);
        let merged = merge_hg_phase_results(ordinary, corner);
        assert_eq!(merged.exempted_count, 1);
        assert!(
            merged.max_raw_ulp >= 5000,
            "the raw maximum is over both groups"
        );
        assert!(!merged.passed());
        // The failing group wins: its maximum, argmax, budget and floor travel together.
        assert_eq!(merged.max_ulp, 100);
        assert_eq!(merged.argmax.as_ref().map(|a| a.ulp), Some(merged.max_ulp));
        assert_eq!(merged.budget, HG_PHASE_ULP_BUDGET);
        assert_eq!(merged.abs_floor.to_bits(), HG_PHASE_ABS_FLOOR.to_bits());
    }

    /// The wide corner of the bank is exactly the small denominator
    /// (`1 + g^2 - 2 g cos_theta < 0.2`, in f64 from the case's f32 fields); the cases that a
    /// `|g|, |cos_theta| >= 0.9` rule would widen and the denominator rule does not are printed.
    #[test]
    fn the_wide_phase_corner_is_the_small_denominator() {
        let mut borderline = 0usize;
        for case in build_hg_phase_cases() {
            let (g, ct) = (f64::from(case.g), f64::from(case.cos_theta));
            let denominator = (2.0 * g).mul_add(-ct, g.mul_add(g, 1.0));
            if (denominator - 0.2).abs() < 1e-6 {
                borderline += 1;
                println!("borderline: g {g} cos {ct} denominator {denominator}");
                continue;
            }
            assert_eq!(
                is_hg_phase_near_degenerate(&case),
                denominator < 0.2,
                "g {g} cos {ct}"
            );
            if case.g.abs() >= 0.9
                && case.cos_theta.abs() >= 0.9
                && !is_hg_phase_near_degenerate(&case)
                && g * ct > 0.0
            {
                println!("now ordinary: g {g} cos {ct} denominator {denominator}");
            }
        }
        assert!(borderline <= 4, "{borderline} borderline cases");
    }

    /// The wide budget and floor of the near-degenerate corner apply to a small
    /// minority of the phase bank (`g` and `cos_theta` both within 0.1 of the SAME extreme), and
    /// the floor of the ordinary cases stays at 1e-6 (under 1e-4 of the isotropic phase).
    #[test]
    fn the_wide_phase_tolerances_are_confined_to_the_degenerate_corner() {
        let cases = build_hg_phase_cases();
        let wide = cases
            .iter()
            .filter(|c| is_hg_phase_near_degenerate(c))
            .count();
        assert!(
            wide > 0 && wide * 8 < cases.len(),
            "{wide} of {}",
            cases.len()
        );
        // An ordinary case at the isotropic value (about 0.0796) is held to better than 1e-4.
        let iso = cases
            .iter()
            .find(|c| c.g == 0.0 && !is_hg_phase_near_degenerate(c))
            .expect("the bank holds an isotropic ordinary case");
        let phase = cpu_hg_phase(iso);
        let mut acc = UlpAccumulator::new("iso", HG_PHASE_ULP_BUDGET, HG_PHASE_ABS_FLOOR);
        acc.record(iso, "phase", phase, phase * (1.0 + 1e-4));
        assert!(!acc.finish().passed());
    }
}
