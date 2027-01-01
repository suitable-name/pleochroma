use super::*;
use crate::geometry::{
    meet_solver::{
        SolveStrategy, SolvedTier, SolvedTierFacts, solve_meet_points_verified_with_facts,
        solve_meet_points_with_facts,
        work_probe::{ArenaBytes, Work, constructive_scratch, measure},
    },
    stone_metrics::ExternalProportions,
};
use std::{
    io::{Write as _, stdout},
    time::{Duration, Instant},
};

fn row(angle_deg: f64, indices: Vec<f64>, constraint: MeetConstraint) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices,
        constraint,
        names: Vec::new(),
        pick: None,
    }
}

fn capped_box(last: MeetConstraint) -> Vec<MeetTierInput> {
    use MeetConstraint::ScaleReference;
    vec![
        row(90.0, vec![0.0, 1.0, 2.0, 3.0], ScaleReference(1.0)),
        row(0.0, vec![], ScaleReference(0.6)),
        row(-0.0, vec![], ScaleReference(0.6)),
        row(45.0, vec![0.5], last),
    ]
}

#[test]
fn fully_anchored_solves_visit_no_triples_even_at_high_valence() {
    use MeetConstraint::ScaleReference;
    let tiers = [
        row(
            45.0,
            (0..390).map(f64::from).collect(),
            ScaleReference(0.75),
        ),
        row(-0.0, vec![], ScaleReference(0.5)),
    ];
    let control = SolveControl::default();
    let ((solved, facts), work) = measure(|| {
        solve_meet_points_with_facts(390, &tiers, &control).expect("390 sides plus base")
    });
    assert_eq!(
        solved.iter().map(|tier| tier.mast).collect::<Vec<_>>(),
        [0.75, 0.5]
    );
    assert!(
        solved
            .iter()
            .all(|tier| tier.strategy == SolveStrategy::ScaleReference)
    );
    assert!(
        facts
            .iter()
            .all(|tier| tier.constructive.cause == ConstructiveCause::Anchor)
    );
    assert_eq!(work.constructive_triples, 0);
    assert_eq!(work.rebuilt_triples, 0);
    assert_eq!(work.peak, ArenaBytes::default());

    let context = SolveContext::new(390, &tiers);
    let (run, work) = measure(|| {
        context
            .run_pipeline(&BTreeMap::new(), &BTreeMap::from([(0, 0.8)]), &control)
            .expect("anchor override")
    });
    assert_eq!(context.to_solved(&run)[0].mast.to_bits(), 0.8_f64.to_bits());
    assert_eq!(work.constructive_triples + work.rebuilt_triples, 0);
}

#[test]
fn verification_and_repair_agree_with_the_independent_capped_box() {
    let control = SolveControl::default();
    let targets = ExternalProportions {
        vol_w3: Some(0.6),
        hw: Some(0.6),
        lw: Some(1.0),
        ..ExternalProportions::default()
    };
    // Hand-derived unit normal and analytic uncut-box geometry.
    let first_touch = 0.6_f64.mul_add(std::f64::consts::FRAC_1_SQRT_2, 1.0);
    let rank_one = 0.6_f64.mul_add(-std::f64::consts::FRAC_1_SQRT_2, 1.0);
    let fixed = capped_box(MeetConstraint::ScaleReference(first_touch));
    let ((verified_fixed, _, fixed_report), fixed_work) = measure(|| {
        solve_meet_points_verified_with_facts(4, &fixed, &targets, &[], &control)
            .expect("verified fixed box")
    });
    assert!(fixed_report.accepted);
    assert!(fixed_report.final_score < 1e-12);
    assert_eq!(fixed_report.pipeline_runs, 1);
    assert_eq!(verified_fixed[3].mast.to_bits(), first_touch.to_bits());
    assert_eq!(
        fixed_work.constructive_triples + fixed_work.rebuilt_triples,
        0
    );

    let mixed = capped_box(MeetConstraint::MeetExisting);
    let (ordinary, _) = solve_meet_points_with_facts(4, &mixed, &control).expect("ordinary box");
    assert!((ordinary[3].mast - rank_one).abs() < 1e-12);
    let (repaired, facts, report) =
        solve_meet_points_verified_with_facts(4, &mixed, &targets, &[], &control)
            .expect("repair options evaluated");
    assert!(report.initial_score > 0.01);
    assert!(report.accepted);
    assert!(report.overrides_applied > 0);
    assert!((repaired[3].mast - first_touch).abs() < 1e-12);
    assert_eq!(
        facts[3].constructive.cause,
        ConstructiveCause::RepairOverride
    );
}

// Fault-injection reference: a cache kept for the whole solve and unconditional
// enumerations. All other solve choices and work instrumentation are shared.
fn retained_cache_reference(ctx: &SolveContext<'_>) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    let control = SolveControl::default();
    let overrides = BTreeMap::new();
    let mut run = ctx.start_run(&BTreeMap::new());
    ctx.constructive_phase(&mut run, &overrides, &control)
        .expect("phase one");
    // The phase keeps its cache to itself; a run with a tier left to settle has used one
    // already, and one that started fully settled seeds a fresh one here.
    if ctx.is_anchor.iter().all(|&anchor| anchor) {
        let mut cache = Phase1Cache::new();
        for (i, normals) in ctx.normals.iter().enumerate() {
            cache
                .add_tier(i, normals, run.res.mast[i], &control)
                .expect("fixed fixture");
        }
    }
    constructive_scratch(ArenaBytes::vec(&run.feasible_idx) + ArenaBytes::vec(&run.refs_settled));
    ctx.estimate_phase(&mut run, &control).expect("estimate");
    for _ in 0..crate::geometry::meet_solver::MAX_REFINE_SWEEPS {
        run.res.refine_sweeps += 1;
        if ctx
            .refine_arrangement(&mut run, &overrides, &control)
            .expect("refinement")
        {
            run.res.converged = true;
            break;
        }
    }
    ctx.finish(&run.res, &control).expect("report")
}

fn optimized(ctx: &SolveContext<'_>) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    let control = SolveControl::default();
    let run = ctx
        .run_pipeline(&BTreeMap::new(), &BTreeMap::new(), &control)
        .expect("pipeline");
    ctx.finish(&run, &control).expect("report")
}

fn assert_same(
    a: &(Vec<SolvedTier>, Vec<SolvedTierFacts>),
    b: &(Vec<SolvedTier>, Vec<SolvedTierFacts>),
) {
    assert_eq!(a.1, b.1);
    assert_eq!(a.0.len(), b.0.len());
    for (a, b) in a.0.iter().zip(&b.0) {
        assert_eq!(a.mast.to_bits(), b.mast.to_bits());
        assert_eq!(a.strategy, b.strategy);
        assert_eq!(a.detail, b.detail);
    }
}

fn timed<T>(operation: impl FnOnce() -> T) -> (T, Work, Duration) {
    let start = Instant::now();
    let (result, work) = measure(operation);
    (result, work, start.elapsed())
}

fn statistics(samples: [Duration; 7]) -> (u128, u128, u128, u128) {
    let mut times = samples.map(|time| time.as_nanos());
    times.sort_unstable();
    let median = times[3];
    let mut deviations = times.map(|sample| sample.abs_diff(median));
    deviations.sort_unstable();
    (median, times[0], times[6], deviations[3])
}

fn check_work(reference: &Work, optimized: &Work, fixed: bool) {
    assert!(reference.constructive_triples > 0 && reference.rebuilt_triples > 0);
    assert!(reference.constructive_during_rebuild.occupied > 0);
    assert!(reference.constructive_during_rebuild.reserved > 0);
    assert_eq!(optimized.constructive_during_rebuild, ArenaBytes::default());
    assert!(optimized.peak.reserved <= reference.peak.reserved);
    assert!(optimized.peak.occupied <= reference.peak.occupied);
    if fixed {
        assert_eq!(
            optimized.constructive_triples + optimized.rebuilt_triples,
            0
        );
    } else {
        assert_eq!(
            optimized.constructive_triples,
            reference.constructive_triples
        );
        assert_eq!(optimized.rebuilt_triples, reference.rebuilt_triples);
    }
}

#[test]
fn paired_candidate_arena_work_preserves_fixed_and_mixed_outputs() {
    let stdout = stdout();
    let mut output = stdout.lock();
    for fixed in [true, false] {
        let last = if fixed {
            MeetConstraint::ScaleReference(1.4)
        } else {
            MeetConstraint::MeetExisting
        };
        let mut tiers = capped_box(last);
        if !fixed {
            tiers[0].names.push("girdle".to_owned());
            tiers[3].constraint = MeetConstraint::MeetNamed(vec!["girdle".to_owned()]);
        }
        let ctx = SolveContext::new(4, &tiers);
        let (cold_reference, _, tr) = timed(|| retained_cache_reference(&ctx));
        let (cold_optimized, _, to) = timed(|| optimized(&ctx));
        assert_same(&cold_reference, &cold_optimized);
        // A separate warmup for each configuration precedes the measured pairs.
        std::hint::black_box(retained_cache_reference(&ctx));
        std::hint::black_box(optimized(&ctx));

        let mut reference_times = [Duration::ZERO; 7];
        let mut optimized_times = [Duration::ZERO; 7];
        for pair in 0..7 {
            let reference = || timed(|| retained_cache_reference(&ctx));
            let fast = || timed(|| optimized(&ctx));
            let ((a, wa, ta), (b, wb, tb)) = if pair % 2 == 0 {
                (reference(), fast())
            } else {
                let b = fast();
                (reference(), b)
            };
            assert_same(&a, &b);
            check_work(&wa, &wb, fixed);
            reference_times[pair] = ta;
            optimized_times[pair] = tb;
            if pair == 0 {
                writeln!(
                    output,
                    "fixed={fixed} reference_work={wa:?} optimized_work={wb:?}"
                )
                .expect("write measured counters");
            }
        }
        writeln!(
            output,
            "fixed={fixed} cold ns {}/{}; seven warm pairs, reference/optimized ns (median,min,max,MAD): {:?}/{:?}; samples {:?}/{:?}",
            tr.as_nanos(), to.as_nanos(), statistics(reference_times), statistics(optimized_times),
            reference_times, optimized_times,
        ).expect("write timing sample");
    }
}
