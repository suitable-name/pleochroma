//! The preset table, the retention, separation and activation rules of a request, and the
//! angle intervals and safety bounds tiers are selected and proposed under.

use super::{
    super::{
        ObjectivePreset, ObjectiveWeights, OptimizeConfig, OptimizeOptions, OptimizeResult,
        SearchHooks, ShapeTarget, ToneGoal, candidate, free_tier_indices_with,
        optimize_design_with,
        options::{PatternGoal, PatternTerm},
        pool::CandidatePool,
        space::SearchSpace,
    },
    anchored::anchored_options,
    fixtures::{brilliant, yield_only_weights},
};
use crate::design::Design;
use glam::DVec3;
use pleochroma::{color::metrics::PatternRequest, optics::materials::GemMaterial};
use std::collections::{BTreeMap, BTreeSet};

/// The crown main (34.5 degrees) and the pavilion main (-41 degrees) of the brilliant.
const CROWN_MAIN: usize = 2;
const PAVILION_MAIN: usize = 5;
/// A tier position the brilliant (8 tiers) does not have.
const MISSING: usize = 42;

/// Index, preset, label, then windowing, extinction, tilt brilliance, yield, tone and goal.
const PRESETS: [(usize, ObjectivePreset, &str, [f32; 5], ToneGoal); 7] = [
    (
        0,
        ObjectivePreset::Balanced,
        "Balanced",
        [1.0, 1.0, 1.0, 0.0, 0.0],
        ToneGoal::Lighter,
    ),
    (
        1,
        ObjectivePreset::Brilliance,
        "Brilliance",
        [1.0, 1.0, 4.0, 0.0, 0.0],
        ToneGoal::Lighter,
    ),
    (
        2,
        ObjectivePreset::LowWindowing,
        "Low Windowing",
        [4.0, 1.0, 1.0, 0.0, 0.0],
        ToneGoal::Lighter,
    ),
    (
        3,
        ObjectivePreset::LowExtinction,
        "Low Extinction",
        [1.0, 4.0, 1.0, 0.0, 0.0],
        ToneGoal::Lighter,
    ),
    (
        4,
        ObjectivePreset::KeepWeight,
        "Keep Weight",
        [1.0, 1.0, 1.0, 3.0, 0.0],
        ToneGoal::Lighter,
    ),
    (
        5,
        ObjectivePreset::LightenDark,
        "Lighten Dark Rough",
        [1.0, 1.0, 1.0, 0.0, 3.0],
        ToneGoal::Lighter,
    ),
    (
        6,
        ObjectivePreset::IntensifyPale,
        "Intensify Pale Rough",
        [1.0, 1.0, 1.0, 0.0, 3.0],
        ToneGoal::Deeper,
    ),
];

/// Requested retention, the candidates kept, and the pool with its six reserve slots.
const RETENTION: [(usize, usize, usize); 6] = [
    (0, 1, 7),
    (1, 1, 7),
    (2, 2, 8),
    (64, 64, 70),
    (65, 64, 70),
    (usize::MAX, 64, 70),
];

/// How many of 100 distinct states the pool of `options` keeps, and their scores.
fn pooled_scores(options: &OptimizeOptions) -> Vec<f32> {
    let mut pool = CandidatePool::new(options.pool_capacity(), options.separation_deg(0.5));
    for state in 0..100_u16 {
        pool.offer(vec![f64::from(state)], f32::from(state));
    }
    pool.entries().iter().map(|entry| entry.score).collect()
}

/// Fails when two preset rows are swapped, an index or label moves, or the gate
/// reserve is dropped from the pool a run is given.
#[test]
fn every_preset_row_crosses_every_retention_request() {
    let mut cases = 0;
    for (index, preset, label, [w, e, t, y, tone], goal) in PRESETS {
        let expected = ObjectiveWeights {
            windowing: w,
            extinction: e,
            tilt_brilliance: t,
            yield_weight: y,
            tone_weight: tone,
            tone_goal: goal,
        };
        assert_eq!(ObjectivePreset::ALL[index], preset);
        assert_eq!(ObjectivePreset::from_index(index), preset);
        assert_eq!(preset.index(), index);
        assert_eq!(preset.label(), label);
        assert_eq!(preset.weights(), expected, "{label}");
        assert_eq!(ObjectivePreset::matching(&expected), Some(preset));
        // Custom weights belong to no preset.
        let custom = ObjectiveWeights {
            windowing: w + 0.5,
            ..expected
        };
        assert_eq!(ObjectivePreset::matching(&custom), None, "{label}");

        for (requested, kept, pooled) in RETENTION {
            let options = OptimizeOptions {
                keep_candidates: requested,
                ..OptimizeOptions::default()
            };
            assert_eq!(options.candidate_capacity(), kept, "{requested}");
            assert_eq!(options.pool_capacity(), pooled, "{requested}");
            let scores = pooled_scores(&options);
            assert_eq!(scores.len(), pooled, "{label} keeping {requested}");
            assert_eq!(scores.first(), Some(&0.0));
            cases += 1;
        }
    }
    assert_eq!(cases, 42);
    for invalid in [7, usize::MAX] {
        assert_eq!(
            ObjectivePreset::from_index(invalid),
            ObjectivePreset::Balanced
        );
    }
}

/// Fails when an absent separation does not take the smallest step, or an invalid one
/// is not raised to the pool's floor.
#[test]
fn an_absent_or_invalid_separation_has_one_effective_value() {
    let rows: [(Option<f64>, f64, f64); 8] = [
        (None, 0.5, 0.5),
        (None, f64::NAN, 1e-6),
        (None, 0.0, 1e-6),
        (Some(0.7), 0.5, 0.7),
        (Some(0.0), 0.5, 1e-6),
        (Some(-1.0), 0.5, 1e-6),
        (Some(f64::NAN), 0.5, 1e-6),
        (Some(f64::INFINITY), 0.5, 1e-6),
    ];
    for (requested, min_step, expected) in rows {
        let options = OptimizeOptions {
            candidate_separation_deg: requested,
            ..OptimizeOptions::default()
        };
        assert_eq!(
            options.separation_deg(min_step).to_bits(),
            expected.to_bits(),
            "{requested:?} with a step of {min_step}"
        );
    }
}

const fn shape(weight: f32) -> ShapeTarget {
    ShapeTarget {
        table_percent: Some(10.0),
        crown_to_pavilion: None,
        weight,
    }
}

const fn pattern(weight: f32) -> PatternTerm {
    PatternTerm {
        goal: PatternGoal::CenterObserver,
        weight,
        request: PatternRequest::screening(),
    }
}

/// Fails when a shape target or pattern term of an unusable weight stays effective, or
/// one of the two switches the other off. An infinite shape weight used to stay active and
/// made the penalty of a stone on its target `inf * 100 * 0 = NaN`.
#[test]
fn shape_and_pattern_settings_activate_each_by_its_own_weight() {
    let weights = [
        (1.0, true),
        (f32::MIN_POSITIVE, true),
        (0.0, false),
        (-0.0, false),
        (-1.0, false),
        (f32::NAN, false),
        (f32::INFINITY, false),
        (f32::NEG_INFINITY, false),
    ];
    for (weight, active) in weights {
        let shape_only = OptimizeOptions {
            shape_target: Some(shape(weight)),
            pattern_term: Some(pattern(2.0)),
            ..OptimizeOptions::default()
        };
        assert_eq!(
            shape_only.active_shape_target().is_some(),
            active,
            "{weight}"
        );
        assert_eq!(shape_only.active_pattern_term(), Some(pattern(2.0)));
        let pattern_only = OptimizeOptions {
            shape_target: Some(shape(2.0)),
            pattern_term: Some(pattern(weight)),
            ..OptimizeOptions::default()
        };
        assert_eq!(
            pattern_only.active_pattern_term().is_some(),
            active,
            "{weight}"
        );
        assert_eq!(pattern_only.active_shape_target(), Some(shape(2.0)));
        if !active {
            let on_target = shape(weight).penalty(Some(10.0), None);
            assert_eq!(on_target.to_bits(), 0.0_f32.to_bits(), "{weight}");
        }
    }
}

fn short_run(design: &Design, options: &OptimizeOptions) -> OptimizeResult {
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        starts: 1,
        max_evaluations: 4,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &config,
        options,
        &SearchHooks::default(),
    )
    .expect("the brilliant solves")
}

/// Fails when an inactive shape target, pattern term or retention of zero changes a
/// run. The active target at the end shows the runs can see a target at all.
#[test]
fn inactive_settings_leave_an_equivalent_run_unchanged() {
    let design = brilliant();
    let plain_options = OptimizeOptions {
        only_tiers: Some(BTreeSet::from([PAVILION_MAIN])),
        ..anchored_options(&design)
    };
    let plain = short_run(&design, &plain_options);
    assert!(plain.outcome.evaluations > 0, "the search must have run");
    assert!(plain.outcome.before_score.is_finite());

    let inactive = [
        OptimizeOptions {
            shape_target: Some(shape(f32::INFINITY)),
            ..plain_options.clone()
        },
        OptimizeOptions {
            shape_target: Some(shape(f32::NAN)),
            pattern_term: Some(pattern(f32::INFINITY)),
            ..plain_options.clone()
        },
        OptimizeOptions {
            pattern_term: Some(pattern(-1.0)),
            keep_candidates: 0,
            ..plain_options.clone()
        },
    ];
    for (which, options) in inactive.iter().enumerate() {
        let run = short_run(&design, options);
        assert_eq!(run.outcome, plain.outcome, "variant {which}");
        assert_eq!(run.mast_changes, plain.mast_changes, "variant {which}");
        assert_eq!(run.candidates.len(), plain.candidates.len());
    }

    let active = OptimizeOptions {
        shape_target: Some(shape(1.0)),
        ..plain_options
    };
    let held = short_run(&design, &active);
    assert!(
        held.outcome.before_score > plain.outcome.before_score + 1.0,
        "a table target of 10 % must cost the start: {} against {}",
        held.outcome.before_score,
        plain.outcome.before_score
    );
}

/// Every pinned flank tier of the brilliant with a finite hinge, restricted to `tier`.
fn pinned_options(tier: usize, bounds: Option<(f64, f64)>) -> OptimizeOptions {
    OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: [1, 2, 3, 5, 6]
            .into_iter()
            .map(|index| (index, DVec3::X))
            .collect(),
        only_tiers: Some(BTreeSet::from([tier])),
        angle_bounds: bounds.map(|pair| (tier, pair)).into_iter().collect(),
        ..OptimizeOptions::default()
    }
}

const fn pair_bits((low, high): (f64, f64)) -> (u64, u64) {
    (low.to_bits(), high.to_bits())
}

/// A tier, its requested interval, what sanitising must make of it, and whether it locks.
type Interval = (usize, (f64, f64), (f64, f64), bool);

/// Fails when a reversed, outlying or signed interval is not made usable before the
/// start is checked, when an equal pair does not lock, or a non-finite pair is used.
#[test]
fn every_interval_has_its_effective_box_and_selection() {
    let (nan, inf) = (f64::NAN, f64::INFINITY);
    let rows: [Interval; 15] = [
        (CROWN_MAIN, (36.0, 33.0), (36.0, 33.0), false),
        (CROWN_MAIN, (33.0, 36.0), (33.0, 36.0), false),
        (CROWN_MAIN, (34.5, 34.5), (34.5, 34.5), true),
        (CROWN_MAIN, (30.0, 30.0), (30.0, 30.0), true),
        (CROWN_MAIN, (36.0, 38.0), (34.5, 38.0), false),
        (CROWN_MAIN, (30.0, 32.0), (30.0, 34.5), false),
        (CROWN_MAIN, (38.0, 36.0), (34.5, 38.0), false),
        (CROWN_MAIN, (nan, 36.0), (nan, 36.0), false),
        (CROWN_MAIN, (33.0, inf), (33.0, inf), false),
        (CROWN_MAIN, (-inf, inf), (-inf, inf), false),
        (PAVILION_MAIN, (-39.0, -37.0), (-41.0, -37.0), false),
        (PAVILION_MAIN, (-45.0, -43.0), (-45.0, -41.0), false),
        (PAVILION_MAIN, (-43.0, -39.0), (-43.0, -39.0), false),
        (PAVILION_MAIN, (-37.0, -39.0), (-41.0, -37.0), false),
        (PAVILION_MAIN, (-39.0, -43.0), (-39.0, -43.0), false),
    ];
    let design = brilliant();
    for (tier, raw, usable, locked) in rows {
        let options = pinned_options(tier, Some(raw));
        let fixed = options.sanitised_for(&design);
        assert_eq!(
            pair_bits(fixed.angle_bounds[&tier]),
            pair_bits(usable),
            "{tier} {raw:?}"
        );
        let expected: Vec<usize> = if locked { Vec::new() } else { vec![tier] };
        assert_eq!(free_tier_indices_with(&design, &fixed), expected, "{raw:?}");

        let current = design.tiers[tier].angle_deg;
        let space = SearchSpace::new(&fixed, BTreeMap::new());
        if raw.0.is_finite() && raw.1.is_finite() {
            let boxed = (usable.0.min(usable.1), usable.0.max(usable.1));
            assert_eq!(space.start_box(tier, current), boxed, "{raw:?}");
            assert_eq!(space.contains(tier, current), !locked || boxed.0 == current);
        } else {
            // A non-finite pair is no interval: the default box, signed like the tier.
            assert_eq!(space.start_box(tier, current), (29.5, 39.5), "{raw:?}");
            assert!(space.contains(tier, 100.0));
        }
    }

    let absent = pinned_options(PAVILION_MAIN, None).sanitised_for(&design);
    assert_eq!(absent.angle_bounds, BTreeMap::new());
    let space = SearchSpace::new(&absent, BTreeMap::new());
    assert_eq!(space.start_box(PAVILION_MAIN, -41.0), (-46.0, -36.0));

    let missing = pinned_options(MISSING, Some((1.0, 2.0))).sanitised_for(&design);
    assert_eq!(missing.angle_bounds[&MISSING], (1.0, 2.0));
    assert!(!missing.may_vary(&design, MISSING));
    assert_eq!(free_tier_indices_with(&design, &missing), [] as [usize; 0]);
}

/// Fails when an endpoint is exclusive or its outer neighbour is admitted, for a
/// proposal built from a whole angle vector and for the clamped step directions.
#[test]
fn both_endpoints_admit_and_their_outer_neighbours_do_not() {
    let design = brilliant();
    let before = design.clone();
    for (tier, low, high) in [
        (CROWN_MAIN, 33.0_f64, 36.0_f64),
        (PAVILION_MAIN, -43.0, -39.0),
    ] {
        let space = SearchSpace::new(&pinned_options(tier, Some((low, high))), BTreeMap::new());
        let current = design.tiers[tier].angle_deg;
        let build = |angle: f64| {
            candidate::build_free_angle_candidate(&design, &[tier], &[current], &[angle], &space)
        };
        for inside in [low, low.next_up(), high.next_down(), high] {
            let made = build(inside).expect("an angle inside the interval builds");
            assert_eq!(made.tiers[tier].angle_deg.to_bits(), inside.to_bits());
        }
        for outside in [low.next_down(), high.next_up(), f64::NAN] {
            assert_eq!(build(outside), None, "tier {tier} at {outside}");
        }
        let survivors =
            candidate::select_candidate_directions(&design, tier, current, 10.0, &space);
        let angles: Vec<f64> = survivors.iter().map(|(angle, _)| *angle).collect();
        assert_eq!(angles, [high, low], "tier {tier}");
        for (angle, proposed) in &survivors {
            let mut expected = design.clone();
            expected.tiers[tier].angle_deg = *angle;
            assert_eq!(proposed, &expected);
        }
    }
    assert_eq!(design, before);
}

/// The angles both step directions of `tier`, set to `current`, propose.
fn proposed(tier: usize, current: f64, step: f64) -> Vec<f64> {
    let mut design = brilliant();
    design.tiers[tier].angle_deg = current;
    candidate::select_candidate_directions(&design, tier, current, step, &SearchSpace::default())
        .into_iter()
        .map(|(angle, _)| angle)
        .collect()
}

/// Fails when the 89.5 degree cutoff becomes inclusive, on selection or on proposals.
#[test]
fn the_vertical_cutoff_is_exclusive_on_both_sides() {
    let cut = 89.5_f64;
    let inside = cut.next_down();
    for (tier, sign) in [(CROWN_MAIN, 1.0_f64), (PAVILION_MAIN, -1.0)] {
        for (magnitude, admitted) in [(inside, true), (cut, false), (cut.next_up(), false)] {
            let angle = sign * magnitude;
            let mut design = brilliant();
            design.tiers[tier].angle_deg = angle;
            assert_eq!(candidate::angle_is_variable(angle), admitted, "{angle}");
            let expected: Vec<usize> = if admitted { vec![tier] } else { Vec::new() };
            let options = pinned_options(tier, None);
            assert_eq!(free_tier_indices_with(&design, &options), expected);
            assert_eq!(
                candidate::candidate_angle_is_safe(sign * 80.0, angle),
                admitted,
                "{angle}"
            );
        }
        // One step lands exactly on the cutoff and is dropped, the other stays.
        assert_eq!(proposed(tier, sign * 89.0, 0.5), [sign * 88.5]);
    }
}

/// Fails when a horizontal or zero angle is movable, a step lands on or crosses the
/// girdle plane, or a non-finite angle is proposed.
#[test]
fn zero_side_changes_and_non_finite_angles_are_never_proposed() {
    let threshold = 1e-9_f64;
    for sign in [1.0_f64, -1.0] {
        assert!(!candidate::angle_is_variable(sign * 0.0));
        assert!(!candidate::angle_is_variable(sign * threshold.next_down()));
        assert!(candidate::angle_is_variable(sign * threshold));
    }
    assert_eq!(proposed(CROWN_MAIN, 1.0, 1.0), [2.0]);
    assert_eq!(proposed(PAVILION_MAIN, -1.0, 1.0), [-2.0]);
    assert_eq!(proposed(CROWN_MAIN, 0.5, 1.0), [1.5]);
    assert_eq!(proposed(PAVILION_MAIN, -0.5, 1.0), [-1.5]);
    for step in [f64::NAN, f64::INFINITY] {
        assert_eq!(proposed(CROWN_MAIN, 34.5, step), [] as [f64; 0]);
    }
    let design = brilliant();
    for angle in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -0.0, -34.5] {
        assert_eq!(
            candidate::build_free_angle_candidate(
                &design,
                &[CROWN_MAIN],
                &[34.5],
                &[angle],
                &SearchSpace::default(),
            ),
            None,
            "{angle}"
        );
    }
}
