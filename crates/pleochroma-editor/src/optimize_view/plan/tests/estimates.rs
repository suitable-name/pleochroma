//! Optimize duration estimates.

use super::*;

// With 12 free tiers, 800 coordinate evaluations fund all eight starts.
// Seven extra starts cost four screening draws each. The three retained starts
// each add 3 * 12 + 20 polish evaluations, giving 800 + 28 + 168 = 996.
const EIGHT_START_EVALUATIONS: f64 = 996.0;

/// A plan configuration with the default polish stage, the given coordinate budget and
/// start count.
fn knobs(max_evaluations: usize, starts: usize) -> OptimizeConfig {
    OptimizeConfig {
        max_evaluations,
        starts,
        ..OptimizeConfig::default()
    }
}

/// An estimate request for a 12-tier design with three candidates and no pattern term on
/// eight offered threads.
fn request(config: &OptimizeConfig, tier_count: usize, free_tiers: usize) -> EstimateRequest<'_> {
    EstimateRequest {
        tier_count,
        free_tiers,
        config,
        candidates: 3,
        available_threads: 8,
        measured: None,
        pattern_term: false,
    }
}

/// The costs the hand calculations of this file use: 7 ms, 10 ms more for the stack, 1.3 s.
const HAND_COSTS: EvaluationCosts = EvaluationCosts {
    base_ms: 7.0,
    stack_ms: 10.0,
    full_seconds: 1.3,
};

fn seconds(request: &EstimateRequest<'_>) -> f64 {
    estimate_with(request, HAND_COSTS)
}

fn measured(ms_per_evaluation: f64, lanes: usize) -> MeasuredRate {
    MeasuredRate {
        ms_per_evaluation,
        lanes,
    }
}

#[test]
fn a_small_design_costs_seven_milliseconds_an_evaluation_plus_the_full_scorings() {
    // 200 coordinate evaluations plus the 12-tier polish budget (56) = 256 evaluations at
    // 7 ms = 1.792 s; the start and three candidates = 4 x 1.3 s.
    let config = knobs(200, 1);
    let searched = inclusive_max_evaluations_for(&config, 3, 12);
    assert_eq!(searched, 256);
    let seconds = seconds(&request(&config, 12, 12));
    assert!(
        (seconds - (searched as f64).mul_add(0.007, 5.2)).abs() < 1e-9,
        "{seconds}"
    );
}

#[test]
fn the_estimate_grows_with_the_budget_the_candidates_and_the_tier_count() {
    let base_config = knobs(200, 1);
    let base = seconds(&request(&base_config, 12, 12));
    assert!(seconds(&request(&knobs(400, 1), 12, 12)) > base);
    assert!(
        seconds(&EstimateRequest {
            candidates: 5,
            ..request(&base_config, 12, 12)
        }) > base
    );
    assert!(seconds(&request(&base_config, 36, 36)) > base);
    assert!(
        (seconds(&request(&base_config, 6, 12)) - base).abs() < 1e-9,
        "never below the small design"
    );
}

#[test]
fn a_measured_rate_replaces_the_guess() {
    // 100 coordinate evaluations plus the 12-tier polish budget (56): 156 evaluations at
    // 50 ms = 7.8 s; the start and one candidate = 2 x 1.3 s.
    let config = knobs(100, 1);
    let searched = inclusive_max_evaluations_for(&config, 1, 12);
    assert_eq!(searched, 156);
    let seconds = seconds(&EstimateRequest {
        candidates: 1,
        measured: Some(measured(50.0, 1)),
        ..request(&config, 12, 12)
    });
    assert!(
        (seconds - (searched as f64).mul_add(0.050, 2.6)).abs() < 1e-9,
        "{seconds}"
    );
}

#[test]
fn several_starts_add_screening_and_polish_work_to_a_measured_estimate() {
    // On one offered thread both plans use one lane, so the measured rate keeps its value
    // and the extra evaluations (screening draws, a polish per kept start) show in full.
    let one = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&knobs(800, 1), 12, 12)
    });
    let eight = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&knobs(800, 8), 12, 12)
    });
    assert!((one - 856.0_f64.mul_add(0.010, 5.2)).abs() < 1e-9, "{one}");
    let expected = EIGHT_START_EVALUATIONS.mul_add(0.010, 5.2);
    assert!((eight - expected).abs() < 1e-9, "{eight} vs {expected}");
    assert!(eight > one, "{eight} vs {one}");
}

#[test]
fn a_budget_too_small_for_the_starts_is_estimated_as_one_start() {
    // Under eight sweeps per tier the search runs one start, and so does the estimate.
    let one = seconds(&request(&knobs(50, 1), 12, 12));
    let eight = seconds(&request(&knobs(50, 8), 12, 12));
    assert!((one - eight).abs() < 1e-9, "{one} vs {eight}");
    assert!(
        (eight - 106.0_f64.mul_add(0.007, 5.2)).abs() < 1e-9,
        "50 evaluations plus the 56-evaluation polish budget: {eight}"
    );
}

#[test]
fn the_starts_rule_uses_the_free_tier_count_not_the_tier_count() {
    // Budget 100, eight starts asked: 12 free tiers leave one start (100 / 96), 2 free
    // tiers leave several (100 / 16), whatever the design's tier count is. On one lane the
    // measured rate keeps its value, so the extra screening and polish work shows.
    let many_free = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&knobs(100, 8), 12, 12)
    });
    let few_free = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&knobs(100, 8), 12, 2)
    });
    assert!(few_free > many_free, "{few_free} vs {many_free}");
}

#[test]
fn more_threads_never_lengthen_the_guessed_estimate_of_many_starts() {
    // Each phase of the guess lasts as long as its busiest lane (at least one lane), so
    // more offered threads never lengthen it and one thread gives the serial estimate.
    let config = knobs(800, 8);
    let one = seconds(&EstimateRequest {
        available_threads: 1,
        ..request(&config, 12, 12)
    });
    let many = seconds(&EstimateRequest {
        available_threads: 16,
        ..request(&config, 12, 12)
    });
    assert!(many < one, "{many} vs {one}");
    let serial = EIGHT_START_EVALUATIONS.mul_add(0.007, 4.0 * 1.3);
    assert!((one - serial).abs() < 1e-9, "{one} vs {serial}");
}

#[test]
fn the_lane_rule_is_half_the_threads_between_one_and_the_tasks() {
    assert_eq!(lanes_for(0, 16, 8), 8);
    assert_eq!(lanes_for(0, 4, 8), 2);
    assert_eq!(lanes_for(0, 1, 8), 1);
    assert_eq!(lanes_for(3, 16, 8), 3);
    assert_eq!(lanes_for(0, 16, 0), 1);
}

#[test]
fn the_planned_lanes_are_one_for_a_single_start_and_follow_the_lane_rule_otherwise() {
    assert_eq!(planned_lanes(&knobs(800, 1), 12, 16), 1);
    assert_eq!(planned_lanes(&knobs(800, 8), 12, 16), 8);
    assert_eq!(planned_lanes(&knobs(800, 8), 12, 4), 2);
    let capped = OptimizeConfig {
        max_lanes: 3,
        ..knobs(800, 8)
    };
    assert_eq!(planned_lanes(&capped, 12, 16), 3);
}

#[test]
fn the_guessed_estimate_depends_only_on_its_inputs() {
    // Budget 800, eight starts and 12 free tiers: the search runs all eight starts, with 28
    // screening draws and three polishes of 56.
    // Four offered threads give two lanes: 14 draws, 4 descents of 100 and 2 polishes on the
    // busiest lane, 14 + 400 + 112 = 526.
    // Sixteen give eight lanes, three of them for the polishes: 4 + 100 + 56 = 160.
    let config = knobs(800, 8);
    let four = seconds(&EstimateRequest {
        available_threads: 4,
        ..request(&config, 12, 12)
    });
    let sixteen = seconds(&EstimateRequest {
        available_threads: 16,
        ..request(&config, 12, 12)
    });
    assert!(
        (four - 526.0_f64.mul_add(0.007, 5.2)).abs() < 1e-9,
        "two lanes: {four}"
    );
    assert!(
        (sixteen - 160.0_f64.mul_add(0.007, 5.2)).abs() < 1e-9,
        "eight lanes: {sixteen}"
    );
}

#[test]
fn a_budget_just_under_two_starts_is_estimated_as_one_start() {
    // 11 free tiers, budget 170, 8 starts asked: 170 / (8 * 11) < 2, so the run uses one
    // start. Its 170 coordinate evaluations plus the 11-tier polish budget (53) cost
    // 223 x 10 ms = 2.23 s on one lane, plus 4 full scorings of 1.3 s each.
    let config = knobs(170, 8);
    assert_eq!(effective_starts(&config, 11), 1);
    let seconds = seconds(&EstimateRequest {
        free_tiers: 11,
        measured: Some(measured(10.0, 1)),
        ..request(&config, 12, 11)
    });
    assert!((seconds - 7.43).abs() < 1e-9, "{seconds}");
}

#[test]
fn polish_off_is_not_counted_with_several_starts() {
    let off = OptimizeConfig {
        polish_start_step_deg: None,
        ..knobs(800, 8)
    };
    let on = knobs(800, 8);
    // All eight starts run, adding 7 * 4 screening draws to the 800 evaluations.
    let searched = 828.0_f64;
    let seconds_off = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&off, 12, 2)
    });
    assert!(
        (seconds_off - searched.mul_add(0.010, 5.2)).abs() < 1e-9,
        "{seconds_off}"
    );
    let seconds_on = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 1)),
        ..request(&on, 12, 2)
    });
    assert!(seconds_off < seconds_on, "{seconds_off} vs {seconds_on}");
}

#[test]
fn a_rate_measured_on_four_lanes_is_scaled_to_a_single_start() {
    let config = knobs(100, 1);
    let searched = inclusive_max_evaluations_for(&config, 3, 12);
    assert_eq!(searched, 156);
    let seconds = seconds(&EstimateRequest {
        measured: Some(measured(10.0, 4)),
        ..request(&config, 12, 12)
    });
    assert!(
        (seconds - (searched as f64).mul_add(0.040, 5.2)).abs() < 1e-9,
        "four lanes of measured rate on one planned lane: {seconds}"
    );
}

#[test]
fn a_lively_run_is_guessed_slower_and_says_each_try_rocks_the_stone() {
    let config = knobs(200, 1);
    let plain = seconds(&request(&config, 12, 12));
    let lively = seconds(&EstimateRequest {
        pattern_term: true,
        ..request(&config, 12, 12)
    });
    assert!(lively > plain, "{lively} vs {plain}");
    let measured_config = knobs(100, 1);
    let single = EstimateRequest {
        candidates: 1,
        measured: Some(measured(50.0, 1)),
        ..request(&measured_config, 12, 12)
    };
    let lively_measured = seconds(&EstimateRequest {
        pattern_term: true,
        ..single
    });
    assert!(
        (lively_measured - seconds(&single)).abs() < 1e-9,
        "a measured rate is used as it is"
    );
    assert_eq!(
        estimate_pattern_text(40.0, false),
        "Estimated time: about 40 seconds (each try also rocks the stone)."
    );
    assert!(estimate_pattern_text(40.0, true).contains("your last run"));
}

#[test]
fn the_guessed_estimate_divides_by_half_the_given_threads() {
    // Half the threads are the lanes; each phase then lasts as long as its busiest lane.
    // 12 tiers, 12 free, budget 800, eight starts, three candidates, no cap and no measured
    // rate: the search runs all eight starts.
    let config = knobs(800, 8);
    let searched = EIGHT_START_EVALUATIONS;
    let serial = searched.mul_add(0.007, 5.2);
    // A serial caller (one thread), zero threads and two threads all run on one lane.
    for threads in [0, 1, 2] {
        let seconds = seconds(&EstimateRequest {
            available_threads: threads,
            ..request(&config, 12, 12)
        });
        assert!(
            (seconds - serial).abs() < 1e-9,
            "{threads} threads: {seconds} vs {serial}"
        );
    }
    // Half the requested threads are lanes, at most one per task; an odd count keeps the floor.
    // 28 draws + 800 in eight starts + 3 polishes of 56, busiest lane of each phase:
    // 1 lane 28 + 800 + 168; 2 lanes 14 + 400 + 112; 7 lanes 4 + 200 + 56;
    // 8 lanes 4 + 100 + 56; at 64 threads all 28 draws are screened at once: 1 + 100 + 56.
    for (threads, evaluations) in [
        (3, 996.0),
        (5, 526.0),
        (15, 260.0),
        (16, 160.0),
        (64, 157.0),
    ] {
        let seconds = seconds(&EstimateRequest {
            available_threads: threads,
            ..request(&config, 12, 12)
        });
        let expected = f64::mul_add(evaluations, 0.007, 5.2);
        assert!(
            (seconds - expected).abs() < 1e-9,
            "{threads} threads: {seconds} vs {expected}"
        );
    }
    // A configured lane cap is used as it is, below the thread count and the start count.
    // Cap 2: as two lanes above. Cap 3: 10 + 300 + 56. Cap 4: 7 + 200 + 56.
    for (max_lanes, evaluations) in [(2, 526.0), (3, 366.0), (4, 263.0)] {
        assert_eq!(lanes_for(max_lanes, 16, 8), max_lanes);
        let capped = OptimizeConfig {
            max_lanes,
            ..knobs(800, 8)
        };
        let estimate = seconds(&EstimateRequest {
            available_threads: 16,
            ..request(&capped, 12, 12)
        });
        let expected = f64::mul_add(evaluations, 0.007, 5.2);
        assert!(
            (estimate - expected).abs() < 1e-9,
            "{max_lanes} lanes: {estimate}"
        );
    }
    // One effective start runs on one lane whatever the machine offers; so does a budget
    // too small for eight starts. The polish budget is counted in both cases.
    // A single start adds one 56-evaluation polish and no screening draws.
    let single = 856.0_f64;
    let short = 106.0_f64;
    for (starts, budget, expected) in [
        (1, 800, single.mul_add(0.007, 5.2)),
        (8, 50, short.mul_add(0.007, 5.2)),
    ] {
        for threads in [1, 16] {
            let seconds = seconds(&EstimateRequest {
                available_threads: threads,
                ..request(&knobs(budget, starts), 12, 12)
            });
            assert!(
                (seconds - expected).abs() < 1e-9,
                "{starts} starts on {threads} threads: {seconds} vs {expected}"
            );
        }
    }
    // The pattern term adds its screening cost to every guessed evaluation.
    let pattern = seconds(&EstimateRequest {
        available_threads: 16,
        pattern_term: true,
        ..request(&config, 12, 12)
    });
    let expected = 160.0_f64.mul_add(0.017, 5.2);
    assert!((pattern - expected).abs() < 1e-9, "{pattern} vs {expected}");
    let pattern_serial = seconds(&EstimateRequest {
        available_threads: 2,
        pattern_term: true,
        ..request(&config, 12, 12)
    });
    let expected_serial = searched.mul_add(0.017, 5.2);
    assert!(
        (pattern_serial - expected_serial).abs() < 1e-9,
        "{pattern_serial} vs {expected_serial}"
    );
    // A measured rate carries the lanes it was measured on and is scaled to the planned
    // lanes: the same 10 ms on eight lanes costs 10 ms on eight planned lanes and 80 ms on
    // one.
    let rate = seconds(&EstimateRequest {
        available_threads: 16,
        measured: Some(measured(10.0, 8)),
        ..request(&config, 12, 12)
    });
    let rate_serial = seconds(&EstimateRequest {
        available_threads: 1,
        measured: Some(measured(10.0, 8)),
        ..request(&config, 12, 12)
    });
    let rate_expected = searched.mul_add(0.010, 5.2);
    assert!(
        (rate - rate_expected).abs() < 1e-9,
        "{rate} vs {rate_expected}"
    );
    assert!(
        (rate_serial - searched.mul_add(0.080, 5.2)).abs() < 1e-9,
        "{rate_serial}"
    );
}

/// 7 ms without the stack and 17 ms with it are 10 ms more, used once.
///
/// Fails when the total is taken for the increment (24 ms), when the stack is added twice and
/// when milliseconds pass for seconds.
#[test]
fn a_seven_and_a_seventeen_millisecond_run_cost_ten_more_for_the_stack() {
    let costs = EvaluationCosts {
        base_ms: 7.0,
        stack_ms: 17.0 - 7.0,
        full_seconds: 1.3,
    };
    let config = OptimizeConfig {
        polish_start_step_deg: None,
        ..knobs(1, 1)
    };
    // Zero candidates are read as one; each run also scores the start.
    for (asked, scorings) in [(0, 2.0), (1, 2.0), (3, 4.0)] {
        let estimate = estimate_with(
            &EstimateRequest {
                candidates: asked,
                available_threads: 1,
                pattern_term: true,
                ..request(&config, 12, 12)
            },
            costs,
        );
        assert!(
            (estimate - f64::mul_add(scorings, 1.3, 0.017)).abs() < 1e-9,
            "{asked} candidates: {estimate}"
        );
    }
}

#[test]
fn the_estimate_constants_are_the_measured_ones() {
    assert_eq!(SMALL_DESIGN_EVALUATION_MS.to_bits(), 155.6_f64.to_bits());
    assert_eq!(PATTERN_SCREENING_EVALUATION_MS.to_bits(), 159.5_f64.to_bits());
    assert_eq!(FULL_SCORING_SECONDS.to_bits(), 30.08_f64.to_bits());
}

#[test]
fn the_default_estimate_uses_the_calibrated_seconds_and_milliseconds() {
    let config = OptimizeConfig {
        polish_start_step_deg: None,
        ..knobs(10, 1)
    };
    for (candidates, full_seconds) in [(0, 60.16), (1, 60.16), (3, 120.32)] {
        let plain = EstimateRequest {
            candidates,
            ..request(&config, 12, 12)
        };
        let observed = [
            estimate_run_seconds(&plain),
            estimate_run_seconds(&EstimateRequest { pattern_term: true, ..plain }),
            estimate_run_seconds(&EstimateRequest { tier_count: 24, ..plain }),
            estimate_run_seconds(&EstimateRequest {
                pattern_term: true,
                measured: Some(measured(50.0, 1)),
                ..plain
            }),
        ];
        // Ten evaluations: 155.6 ms each, 315.1 ms with the stack, or four times
        // the base on 24 tiers. The measured 50 ms overrides the whole search cost.
        for (estimate, search_seconds) in observed.into_iter().zip([1.556, 3.151, 6.224, 0.500]) {
            assert!(
                (estimate - (full_seconds + search_seconds)).abs() < 1e-9,
                "{candidates} candidates: {estimate} seconds"
            );
        }
    }
}

#[test]
fn a_finished_run_gives_the_cost_of_one_evaluation() {
    // 100 evaluations, two candidates: 3 scorings = 90.24 s; 100.24 s leaves 10 s.
    let rate = measured_ms_per_evaluation(100.24, 100, 2).expect("long enough");
    assert!((rate - 100.0).abs() < 1e-9, "{rate}");
    // No candidate still pays for the start and the one result.
    let rate = measured_ms_per_evaluation(65.16, 100, 0).expect("long enough");
    assert!((rate - 50.0).abs() < 1e-9, "{rate}");
}

#[test]
fn a_run_too_short_to_tell_gives_no_rate() {
    assert_eq!(measured_ms_per_evaluation(500.0, 19, 3), None);
    assert_eq!(measured_ms_per_evaluation(120.32, 100, 3), None, "all scoring");
    assert_eq!(measured_ms_per_evaluation(f64::NAN, 100, 3), None);
}

#[test]
fn durations_read_in_plain_words() {
    assert_eq!(format_duration(0.3), "a second or two");
    assert_eq!(format_duration(4.4), "about 4 seconds");
    assert_eq!(format_duration(41.0), "about 40 seconds");
    assert_eq!(format_duration(95.0), "about 2 minutes");
    assert_eq!(format_duration(70.0), "about 1 minute");
    assert_eq!(format_duration(3000.0), "about 50 minutes");
    assert_eq!(format_duration(7200.0), "about 2.0 hours");
    assert_eq!(format_duration(f64::NAN), "unknown");
    assert_eq!(format_duration(-1.0), "unknown");
}

#[test]
fn the_estimate_line_says_where_the_figure_comes_from() {
    assert!(estimate_text(40.0, true).contains("your last run"));
    assert!(estimate_text(40.0, false).contains("rough guess"));
    assert!(estimate_text(40.0, false).starts_with("Estimated time: about 40 seconds"));
}
