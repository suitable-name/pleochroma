//! The Rich Teaching Design in Quartz: the stone the Optimize lesson starts from, and the
//! questions that say where a run that finds nothing goes wrong.
//!
//! Its pavilion mains sit at 40 degrees, below Quartz's critical angle (about 40.4 degrees), so
//! the rays that reach them straight down lose about half their light through the pavilion
//! (Fresnel reflects the other half this close to the angle; a spot counts as Windowing from
//! half its light on, so at 39 degrees the table is a window and at 40 it is not yet one).
//! Turned about the girdle edge to 41 degrees the same rays are totally reflected twice and go
//! back up. So:
//!
//! 1. the quick (table-up) score must reward the steeper pavilion,
//! 2. the full (tilt sweep) score, which gates every candidate, must reward it too,
//! 3. the two disagree about the quick optimum, which is why the gate needs fallbacks, and
//! 4. a short Low Windowing search must therefore end with a candidate.
//!
//! When the last fails, the first three say whether the objective, the gate or the search is
//! at fault. Every figure the first three read is printed (`cargo test -p pleochroma-cut-core
//! rich_quartz -- --nocapture`).

use super::{
    super::{
        FinishedScore, ObjectiveFidelity, ObjectivePreset, OptimizeConfig, OptimizeOptions,
        OptimizeResult, ScoringSetup, SearchHooks, StartProgress,
        objective::CANONICAL_LIGHTING_PRESET, optimize_design_with, score_finished_design,
        search::seen,
    },
    anchored::space_for,
    trace,
};
use crate::{
    design::{Design, tier_hinge_points},
    templates::TEMPLATES,
};
use pleochroma::optics::materials::GemMaterial;
use std::{cell::RefCell, sync::OnceLock};

/// The pavilion main of the Rich Teaching Design, first in its cutting order.
const PAVILION: usize = 0;

/// The crown main of the Rich Teaching Design, the other tier the lesson's run may turn.
const CROWN: usize = 2;

/// The Rich Teaching Design (template 5), in its own material, Quartz.
fn rich_in_quartz() -> Design {
    let spec = &TEMPLATES[4];
    let mut design = Design::fresh_from_spec(spec.fresh_spec(spec.default_material_selection()));
    design.tiers = spec.tiers();
    design.ensure_tier_ids();
    assert_eq!(design.tiers[PAVILION].name, "Pavilion Main");
    assert_eq!(design.tiers[CROWN].name, "Crown Main");
    design
}

fn quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz").expect("Quartz resolves")
}

/// The options of the lesson's run: anchored tiers varied about their girdle edges, every
/// movable tier within five degrees of where it is, two candidates half a degree apart, and the
/// girdle kept to half its thickness when `keep_girdle`.
fn lesson_options(design: &Design, keep_girdle: bool) -> OptimizeOptions {
    let solved = design.solve().expect("the lesson's stone solves");
    let mut options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(design, &solved),
        keep_candidates: 2,
        candidate_separation_deg: Some(0.5),
        min_girdle_fraction: keep_girdle.then_some(0.5),
        ..OptimizeOptions::default()
    };
    for index in super::super::free_tier_indices_with(design, &options) {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - 5.0, angle + 5.0));
    }
    options
}

/// `design` with each listed tier turned to its angle about the girdle edge, exactly as the
/// search writes a proposal (the coupled projection a run adds on top moves the other pinned
/// depths a little, so a run's own state measures slightly differently).
fn turned_to(design: &Design, angles: &[(usize, f64)]) -> Design {
    let options = lesson_options(design, true);
    let (space, free) = space_for(design, &options);
    let mut turned = design.clone();
    for &(tier, angle_deg) in angles {
        assert!(free.contains(&tier), "tier {tier} is free to turn");
        assert!(
            space.write_angle(&mut turned, tier, angle_deg),
            "tier {tier} has a mast through its hinge at {angle_deg}"
        );
    }
    turned
}

/// `design` with its pavilion main turned to `angle_deg` about the girdle edge.
fn pavilion_turned_to(design: &Design, angle_deg: f64) -> Design {
    turned_to(design, &[(PAVILION, angle_deg)])
}

/// The Low Windowing score of `design` at `fidelity`, as the search measures it.
fn measured(design: &Design, fidelity: ObjectiveFidelity) -> FinishedScore {
    let solved = design.solve().expect("the stone solves");
    let planes = design.planes_from_solved(&solved);
    score_finished_design(
        design,
        &solved,
        &planes,
        &quartz(),
        ScoringSetup {
            weights: &ObjectivePreset::LowWindowing.weights(),
            fidelity,
            lighting: CANONICAL_LIGHTING_PRESET,
        },
        None,
    )
}

fn show(label: &str, angle_deg: f64, score: &FinishedScore) {
    eprintln!(
        "{label} pavilion {angle_deg:>6.2}: score {:>7.3}  windowing {:>6.2} %  extinction {:>6.2} %  brilliance {:>6.2} %",
        score.score,
        score.after.windowing_pct,
        score.after.extinction_pct,
        score.after.tilt_brilliance_pct
    );
}

/// 1. The quick score: the figure every trial stone of the search is compared on.
#[test]
fn the_quick_score_rewards_a_pavilion_turned_past_the_critical_angle() {
    let design = rich_in_quartz();
    let start = measured(&design, ObjectiveFidelity::Fast);
    show("fast", -40.0, &start);
    let mut best = start;
    for angle in [-41.0, -42.0, -43.0, -44.0] {
        let turned = measured(&pavilion_turned_to(&design, angle), ObjectiveFidelity::Fast);
        show("fast", angle, &turned);
        if turned.score < best.score {
            best = turned;
        }
    }
    assert!(
        best.score < start.score,
        "no pavilion between 41 and 44 degrees beats 40 on the quick score ({})",
        start.score
    );
    // At 39 degrees a ray straight down meets a facet 1.4 degrees under the critical angle,
    // where Fresnel passes about two thirds of it: the table, about 40 % of the face, is a
    // window. At 41 degrees those rays are totally reflected, so nothing windows.
    let below = measured(&pavilion_turned_to(&design, -39.0), ObjectiveFidelity::Fast);
    let above = measured(&pavilion_turned_to(&design, -41.0), ObjectiveFidelity::Fast);
    show("fast", -39.0, &below);
    assert!(
        below.after.windowing_pct > above.after.windowing_pct + 20.0,
        "windowing does not fall as the pavilion turns past the critical angle ({} to {})",
        below.after.windowing_pct,
        above.after.windowing_pct
    );
    // At 40 degrees the half that still leaves through the back darkens the table.
    assert!(
        above.after.extinction_pct < start.after.extinction_pct
            && above.after.tilt_brilliance_pct > start.after.tilt_brilliance_pct,
        "a 41 degree pavilion returns no more light than the 40 degree start"
    );
}

/// 2. The full score: a candidate is only kept when this does not read worse than the start.
///
/// It is the mean over the whole tilt sweep (four axes, -90 to 90 degrees), which the extreme
/// tilts dominate, so it moves far less than the table-up figure. Just past the critical
/// angle, at 41 degrees, it reads better than the start; at 42 it is worse again, so the claim
/// is for 41 only, not for every steeper pavilion.
#[test]
fn the_full_score_rewards_a_pavilion_turned_just_past_the_critical_angle() {
    let design = rich_in_quartz();
    let start = measured(&design, ObjectiveFidelity::Full);
    show("full", -40.0, &start);
    let turned = measured(&pavilion_turned_to(&design, -41.0), ObjectiveFidelity::Full);
    show("full", -41.0, &turned);
    show(
        "full",
        -42.0,
        &measured(&pavilion_turned_to(&design, -42.0), ObjectiveFidelity::Full),
    );
    assert!(
        turned.score <= start.score,
        "the full score of a 41 degree pavilion ({}) is worse than the 40 degree start ({})",
        turned.score,
        start.score
    );
}

/// 3. The two scores disagree about the quick optimum: the state the lesson's search descends
///    to (pavilion about 42.5 degrees, the crown main lowered nearly to the edge of its range)
///    is far better than the start table-up and worse than the start over the tilt sweep. A
///    pool that held only the states the search likes best would give the full-fidelity gate
///    nothing it can pass, which is what the gate's reserve of fallbacks is for.
#[test]
fn the_quick_and_full_scores_disagree_on_the_quick_optimum() {
    let design = rich_in_quartz();
    let crown = design.tiers[CROWN].angle_deg;
    let optimum = turned_to(&design, &[(PAVILION, -42.5), (CROWN, crown - 4.9)]);
    let fast = (
        measured(&design, ObjectiveFidelity::Fast),
        measured(&optimum, ObjectiveFidelity::Fast),
    );
    let full = (
        measured(&design, ObjectiveFidelity::Full),
        measured(&optimum, ObjectiveFidelity::Full),
    );
    show("fast start   ", -40.0, &fast.0);
    show("fast optimum ", -42.5, &fast.1);
    show("full start   ", -40.0, &full.0);
    show("full optimum ", -42.5, &full.1);
    assert!(
        fast.1.score < fast.0.score - 10.0,
        "the quick score must prefer the lowered crown by a wide margin"
    );
    assert!(
        full.1.score > full.0.score,
        "the full score must read the quick optimum as worse than the start"
    );
}

/// What a run that ended without a candidate says about itself: its own figures, the
/// diagnostics of its geometry gate decoded, and the record of the end of the search.
fn report_empty_run(design: &Design, result: &OptimizeResult) {
    let outcome = &result.outcome;
    eprintln!("the run ended without a candidate; its own figures:");
    eprintln!(
        "  evaluations {}, starts run {}, best start {}, cancelled {}, polish evaluations {}, \
         polish improvement {:.9}",
        outcome.evaluations,
        result.starts_run,
        result.best_start,
        outcome.cancelled,
        outcome.polish_evaluations,
        outcome.polish_improvement
    );
    eprintln!(
        "  start Full score {:.9}, yield loss {:.6} %, components {:?}",
        outcome.before_score, outcome.before_yield_loss_pct, outcome.before
    );
    eprintln!(
        "  tone before {:?}, tone goal {:?}, keep look {}, best after score {:.9}",
        result.tone_before, result.tone_goal, result.keep_look, outcome.after_score
    );
    let direct = measured(design, ObjectiveFidelity::Full);
    eprintln!(
        "  the test's own Full measurement of the start: score {:.9}, components {:?}",
        direct.score, direct.after
    );
    match &outcome.provenance {
        Some(provenance) => {
            let diagnostics = &provenance.diagnostics;
            eprintln!("  diagnostics in full: {diagnostics:#?}");
            eprintln!(
                "  {} projection(s) rejected before optics; {} trial stone(s) reached the quick \
                 optics (phase 4 calls); {} projection call(s) (phase 1), {} iteration(s), {} \
                 Full sweep(s) (phase 5), {} final check(s) (phase 6). The reason of each \
                 refused projection or trial is not kept anywhere in the search.",
                diagnostics.rejected,
                diagnostics.phase_calls[4],
                diagnostics.phase_calls[1],
                diagnostics.iterations,
                diagnostics.phase_calls[5],
                diagnostics.phase_calls[6]
            );
        }
        None => eprintln!("  the outcome carries no provenance, so no diagnostics"),
    }
    eprintln!("{}", trace::render());
}

/// What one run of the lesson left behind: its result, the starts the calling thread began, in
/// order, and the angle bits of every pool entry that each descent and polish ended with.
struct LessonRun {
    result: OptimizeResult,
    starts: Vec<usize>,
    seen: seen::Record,
}

/// 4. The search, on `max_lanes` lanes. With one lane every task runs on this thread, so the
///    starts and the recorded pools pair up one to one; with more lanes nothing is recorded.
fn lesson(keep_girdle: bool, max_lanes: usize) -> LessonRun {
    trace::clear();
    let design = rich_in_quartz();
    let options = lesson_options(&design, keep_girdle);
    let config = OptimizeConfig {
        weights: ObjectivePreset::LowWindowing.weights(),
        seed: 0,
        max_evaluations: 100,
        starts: 8,
        max_lanes,
        lighting: CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let starts = RefCell::new(Vec::new());
    let on_start = |progress: StartProgress| starts.borrow_mut().push(progress.index);
    let hooks = SearchHooks {
        cancel: None,
        on_progress: None,
        on_start: Some(&on_start),
    };
    if max_lanes == 1 {
        seen::arm();
    }
    let result = optimize_design_with(&design, &quartz(), &config, &options, &hooks)
        .expect("the lesson's stone optimizes");
    let seen = seen::take();
    eprintln!(
        "search (girdle kept: {keep_girdle}): {} evaluation(s), {} candidate(s); start score {:.3}",
        result.outcome.evaluations,
        result.candidates.len(),
        result.outcome.before_score
    );
    if let Some(p) = &result.outcome.provenance {
        eprintln!("diagnostics: {:?}", p.diagnostics);
    }
    if result.candidates.is_empty() {
        report_empty_run(&design, &result);
    }
    for candidate in &result.candidates {
        eprintln!(
            "candidate: score {:.3}, changes {:?}",
            candidate.score, candidate.changes
        );
        assert!(
            candidate.score <= result.outcome.before_score,
            "a candidate never reads worse than the start at full fidelity"
        );
    }
    assert!(
        result.candidates.len() <= options.keep_candidates,
        "never more candidates than asked for"
    );
    LessonRun {
        result,
        starts: starts.into_inner(),
        seen,
    }
}

/// The lesson's run on one lane, done once: every test below reads it.
fn one_lane() -> &'static LessonRun {
    static RUN: OnceLock<LessonRun> = OnceLock::new();
    RUN.get_or_init(|| lesson(true, 1))
}

/// The lesson's short search ends with a candidate. It always runs (the template is in
/// the crate), with optical weights and several starts. When it fails, the same search without
/// the girdle guard is run to say whether the guard refuses the pavilion turn.
#[test]
fn the_lessons_short_search_finds_a_candidate() {
    let run = one_lane();
    if run.result.candidates.is_empty() {
        let unguarded = lesson(false, 1);
        panic!(
            "no candidate with the girdle kept; without the girdle guard the same search finds {}",
            unguarded.result.candidates.len()
        );
    }
}

/// The lesson is a real multi-start run: at least two starts ran, so the tests below
/// cannot pass on a search that degraded to the single start.
#[test]
fn the_lesson_is_a_multi_start_run() {
    let run = one_lane();
    assert!(
        run.result.starts_run >= 2,
        "{} start(s) ran",
        run.result.starts_run
    );
    assert!(!run.starts.is_empty(), "the calling thread began starts");
}

/// The result does not depend on the number of lanes: the same search on three lanes
/// returns the same result as on one. Fails when a lane shares state or the merge order follows
/// the order of completion.
#[test]
fn the_lesson_does_not_depend_on_the_lane_count() {
    let parallel = lesson(true, 3);
    assert_eq!(parallel.result, one_lane().result);
}

/// `best_start` names the start that saw the result's first candidate. The angles of the
/// first candidate must be in that start's pools. When the final gate backed off from
/// a rejected entry, check its accepted angles and trace the source to those pools.
#[test]
fn the_lessons_best_start_is_the_start_that_saw_its_first_candidate() {
    let run = one_lane();
    assert_eq!(
        run.starts.len(),
        run.seen.pools.len(),
        "one recorded pool for every start the thread began"
    );
    assert!(run.result.best_start < run.result.starts_run);
    let first = run
        .result
        .candidates
        .first()
        .expect("the lesson's run finds a candidate");
    let design = rich_in_quartz();
    let options = lesson_options(&design, true);
    let bits: Vec<u64> = super::super::free_tier_indices_with(&design, &options)
        .into_iter()
        .map(|tier| {
            first
                .changes
                .iter()
                .find(|change| change.index == tier)
                .map_or(design.tiers[tier].angle_deg, |change| change.to_deg)
                .to_bits()
        })
        .collect();
    let source = run.seen.back_off.as_ref().map_or(&bits, |step| {
        assert_eq!(
            step.accepted, bits,
            "the fallback must be the first candidate"
        );
        assert_ne!(
            step.source, bits,
            "the fallback must move away from its source"
        );
        &step.source
    });
    let seen_on_best_start = run
        .starts
        .iter()
        .zip(&run.seen.pools)
        .filter(|(start, _)| **start == run.result.best_start)
        .flat_map(|(_, pool)| pool)
        .any(|entry| entry == source);
    assert!(
        seen_on_best_start,
        "start {} did not see source {source:?} of first candidate {bits:?} (starts {:?})\n{}",
        run.result.best_start,
        run.starts,
        trace::render()
    );
}
