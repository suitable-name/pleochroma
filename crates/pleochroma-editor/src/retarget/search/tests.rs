//! Tests for the Optimize search: the settings, the bounds, the start, the candidates, tiers
//! that follow a relation, and the notes.
//!
//! The shared retarget fixtures live in [`crate::retarget::test_fixtures`]; the helpers of
//! these tests live here. The tests are in the child modules by topic:
//! `settings_and_errors` (settings, bounds, errors, the probe and the check handed over),
//! `pinned_design` (the search on a fully pinned design), `candidates` (the options and
//! their ranking inputs), `relations` (tiers that follow a relation), `notes` (what the
//! report says), `look` (keeping the design's look), `whole_start` (the second start at the
//! whole change of the critical angle), `selection` (how the options are picked), `delivery`
//! (the designs the search delivers), `meets` (the meets warning on start verdicts and
//! options) and `start_boundary` (the stone the first run takes on the lessons' sapphire).

mod candidates;
mod delivery;
mod girdle_delivery;
mod look;
mod meets;
mod notes;
mod pinned_design;
mod relations;
mod selection;
mod settings_and_errors;
mod start_boundary;
mod whole_start;

use super::*;
use crate::{
    material_lookup::StoneMaterial,
    retarget::{
        CrownShift, RetargetPlan,
        anchors::angle_differences,
        apply_with_anchors, build_shift_plan,
        check::{Attempt, GirdleAllowance},
        look::look_baseline,
        retarget_scope,
        test_fixtures::{
            brilliant_at, brilliant_with_a_follower, follow, selection_at, target_at, tier_named,
        },
        tests::{plan_for, resolved},
        validity::{
            InvalidReason, KNIFE_EDGE_PERCENT, MIN_GIRDLE_FRACTION, RetargetValidity,
            ValidityStatus, analyze,
        },
    },
};
use pleochroma::{
    geometry::meet_solver::{Block, MeetConstraint},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, History, MaterialSelection, ObjectivePreset, PreformSpec,
    design::hinge::tier_hinges,
    meet_preservation::{MeetPreservationBaseline, PreservationFacts, PreservationPolicy},
    optics_hints::critical_angle_deg,
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

/// The `SearchInputs` of a search without a current material and without a check handed
/// over: the live `design`, the `plan` and the `settings`.
fn inputs<'a>(
    design: &'a Design,
    plan: &'a RetargetPlan,
    settings: &'a SearchSettings,
) -> SearchInputs<'a> {
    SearchInputs {
        design,
        plan,
        current_gem: None,
        settings,
        checked: None,
    }
}

fn reference_gem(design: &Design, material: &StoneMaterial) -> GemMaterial {
    let solved = design.solve().expect("the reference stone solves");
    let planes = crate::solve_policy::gpu_planes(&design.planes_from_solved(&solved))
        .expect("the reference planes are usable");
    material.rated(design, &planes)
}

const SAPPHIRE_CROWN: CrownShift = CrownShift {
    fraction: 0.33,
    scale_by_ratio: false,
    follow_pavilion: false,
};

const EMERALD_CROWN: CrownShift = CrownShift {
    fraction: 0.0,
    scale_by_ratio: true,
    follow_pavilion: false,
};

/// A small budget so the tests stay quick.
fn quick() -> SearchSettings {
    SearchSettings {
        evaluations: 24,
        keep: 2,
        // The allowance has its own tests; the rest pin the allowance-free behaviour.
        girdle: None,
        ..SearchSettings::default()
    }
}

fn run(
    design: &Design,
    plan: &RetargetPlan,
    settings: &SearchSettings,
) -> Result<SearchReport, SearchError> {
    let inputs = inputs(design, plan, settings);
    run_search(&inputs, &AtomicBool::new(false), &|_, _| {})
}

/// The numbers of a start stone in the reports and runs built by hand (loss 10).
fn numbers() -> CandidateNumbers {
    CandidateNumbers {
        score: 10.0,
        windowing_pct: 5.0,
        brilliance_pct: 80.0,
        extinction_pct: 3.0,
        yield_loss_pct: 40.0,
    }
}

/// A run with options of the given losses (lower is better) and whether each changes the look.
fn ran_with(options: &[(f32, bool)]) -> Ran {
    Ran {
        candidates: options
            .iter()
            .map(|&(loss, changes_look)| {
                listed_option(CandidateKind::Optimized, loss, changes_look)
            })
            .collect(),
        dropped: Vec::new(),
        removed: Removed::default(),
        evaluations: 10,
        free_tiers: 3,
    }
}

/// The preservation facts of one real validation of the standard brilliant against its own
/// meet network, with the shape distance `distance`.
fn facts_at(distance: f64) -> PreservationFacts {
    let design = brilliant_at(1.72);
    let baseline = MeetPreservationBaseline::capture(&design).expect("the meet network captures");
    let mut facts = baseline
        .validate(&design, PreservationPolicy::RETARGET)
        .expect("the design keeps its meets");
    facts.shape_distance = distance;
    facts
}

/// A listed option of the search with its facts at `distance`, moving tier 0 to `tier_angle`.
fn option_at(loss: f32, distance: f64, tier_angle: f64) -> SearchCandidate {
    let mut candidate = listed_option(CandidateKind::Optimized, loss, false);
    candidate.preservation = Some(facts_at(distance));
    candidate.angles = vec![(0, tier_angle)];
    candidate
}

/// The numbers of the stone the search starts from (`choose_start`), scored as the search
/// scores its delivered stones.
fn start_numbers(
    design: &Design,
    plan: &RetargetPlan,
    settings: &SearchSettings,
) -> CandidateNumbers {
    let inputs = inputs(design, plan, settings);
    let original = analyze(design, true).expect("the design solves and closes");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let live = RatedStone::new(design, &original, &inputs).expect("a measurable stone");
    let start_analysis = start
        .attempt
        .analysis
        .as_ref()
        .expect("the start stone solves");
    let start_stone = RatedStone::new(&start.attempt.design, start_analysis, &inputs)
        .expect("a measurable start");
    delivered_numbers(&inputs, &live, &start_stone)
}

/// The meet network of the standard brilliant, captured once for the tests that build a
/// report by hand.
fn brilliant_baseline() -> std::sync::Arc<MeetPreservationBaseline> {
    static BASELINE: std::sync::OnceLock<std::sync::Arc<MeetPreservationBaseline>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(BASELINE.get_or_init(|| {
        std::sync::Arc::new(
            MeetPreservationBaseline::capture(&brilliant_at(1.72))
                .expect("the brilliant's meet network captures"),
        )
    }))
}

fn bare_report(start: StartPoint, free_tiers: usize) -> SearchReport {
    SearchReport {
        start,
        shift_validity: RetargetValidity::unchecked(&InvalidReason::GirdleGone),
        candidates: Vec::new(),
        dropped: Vec::new(),
        removed: Removed::default(),
        evaluations: 0,
        free_tiers,
        keep_look: false,
        look_fallback: false,
        look_start: false,
        baseline: brilliant_baseline(),
    }
}

/// What a search computes once from its inputs: the columns and the design score of `live`.
fn ranking_for(inputs: &SearchInputs<'_>, live: &RatedStone<'_>) -> Ranking {
    Ranking {
        columns: Columns::measure(inputs, live),
        design_score: delivered_numbers(inputs, live, live).score,
    }
}

/// Whether the options are listed the way a search with "Keep the design's look" promises:
/// those that keep the look before the others, and each of the two groups best score first.
fn listed_in_order(report: &SearchReport) -> bool {
    let changes = |candidate: &SearchCandidate| candidate.validity.keeps_look() != Some(true);
    report.candidates.windows(2).all(|pair| {
        let (first, second) = (changes(&pair[0]), changes(&pair[1]));
        (!first && second) || (first == second && pair[0].numbers.score <= pair[1].numbers.score)
    })
}

/// A listed option with the given loss (the displayed score is `100 - loss`) that keeps the
/// design's look or changes it.
fn listed_option(kind: CandidateKind, loss: f32, changes_look: bool) -> SearchCandidate {
    let swaps = if changes_look {
        vec![pleochroma_cut_core::OrderSwap {
            steeper: 0,
            shallower: 1,
            inversion_deg: 0.4,
        }]
    } else {
        Vec::new()
    };
    let look = pleochroma_cut_core::LookReport {
        kept: !changes_look,
        largest_share_change: None,
        order_swaps: swaps,
        shape_limit: None,
    };
    SearchCandidate {
        preservation: None,
        kind,
        role: None,
        angles: Vec::new(),
        anchors: Vec::new(),
        validity: RetargetValidity {
            status: ValidityStatus::Valid,
            reasons: Vec::new(),
            look: Some(look),
            ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
        },
        metrics: crate::retarget::metrics::RetargetMetrics::default(),
        numbers: CandidateNumbers {
            score: loss,
            ..numbers()
        },
        design: brilliant_at(1.72),
    }
}

/// A report whose search started again for the look and lists `candidates`.
fn look_start_report(candidates: Vec<SearchCandidate>) -> SearchReport {
    let mut report = bare_report(StartPoint::Partial { percent: 10 }, 3);
    report.keep_look = true;
    report.look_start = true;
    report.shift_validity = RetargetValidity {
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        ..RetargetValidity::unchecked(&InvalidReason::GirdleGone)
    };
    report.candidates = candidates;
    report
}
