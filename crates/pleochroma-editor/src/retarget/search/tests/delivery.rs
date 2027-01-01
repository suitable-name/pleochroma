//! Independent optical measurements of the designs the search actually delivers.

use super::{
    super::{
        candidates::{Columns, Ranking, Refusal, finish_candidate, ranked_candidates},
        selection::{IMPROVEMENT_FLOOR, Scores, select},
        start::{Start, largest_part},
    },
    *,
};
use crate::retarget::{
    PlanTarget,
    anchors::mast_differences,
    metrics::{
        RetargetMetrics,
        reference::{canonical_column, count_columns},
    },
    validity::StoneAnalysis,
};
use pleochroma_cut_core::{
    AngleChange, CANONICAL_LIGHTING_PRESET, MastChange, ObjectiveComponents, OptimizeCandidate,
    ShapeTarget,
    meet_preservation::{PreservationPolicy, PreservationViolation},
    optimize::{
        ObjectiveFidelity, OptimizationProvenance, ScoringSetup, authoring_identity,
        score_finished_design,
    },
};

fn absorbing_plan() -> (Design, StoneMaterial, RetargetPlan) {
    let mut design = brilliant_at(1.72);
    design.girdle_diameter_mm = Some(6.0);
    design.material = selection_at(1.72).with_body_color_bands(
        None,
        Some(vec![[490.0, 180.0, 0.13]]),
        Some(18.0),
    );
    let current = resolved(&design.material);
    let target = resolved(&selection_at(1.7681).with_body_color_bands(
        None,
        Some(vec![[560.0, 200.0, 0.09]]),
        Some(24.5),
    ));
    let plan = plan_for(&design, &target, SAPPHIRE_CROWN, &[]);
    (design, current, plan)
}

fn full(
    design: &Design,
    gem: &GemMaterial,
    original: &StoneAnalysis,
    settings: &SearchSettings,
) -> CandidateNumbers {
    let solved = design.solve().expect("the reference stone solves");
    let scored = score_finished_design(
        design,
        &solved,
        &design.planes_from_solved(&solved),
        gem,
        ScoringSetup {
            weights: &settings.preset.weights(),
            fidelity: ObjectiveFidelity::Full,
            lighting: CANONICAL_LIGHTING_PRESET,
        },
        settings.keep_look.then_some(ShapeTarget {
            table_percent: original.table_percent,
            crown_to_pavilion: original.crown_to_pavilion,
            weight: KEEP_LOOK_WEIGHT,
        }),
    );
    CandidateNumbers {
        score: scored.score,
        windowing_pct: scored.after.windowing_pct,
        brilliance_pct: scored.after.tilt_brilliance_pct,
        extinction_pct: scored.after.extinction_pct,
        yield_loss_pct: scored.yield_loss_pct,
    }
}

/// The same cut as another model: the same planes at a wider physical size. A Retarget keeps the
/// girdle and the width in millimeters is part of the design's authoring identity, so a candidate
/// can never have another width than the stone it came from. The wider model is
/// therefore only the source of the WRONG absorption scale: what a delivery would use if it
/// measured with the scale of another model instead of the delivered stone's own.
fn wider_model(original: &Design) -> Design {
    let mut wider = original.clone();
    let mm = original
        .girdle_diameter_mm
        .expect("the fixture has a physical width");
    wider.girdle_diameter_mm = Some(mm * 4.0 / 3.0);
    wider
}

/// The lightness of the face-up tone of `design` in `gem`, as bits. The optical figures are
/// traced without the body color, so only the tone tells a stale absorption scale from the
/// right one.
fn tone_bits(design: &Design, gem: &GemMaterial) -> u32 {
    let solved = design.solve().expect("the reference stone solves");
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(design, &solved);
    let (_, tone) =
        pleochroma::color::metrics::evaluate_gem_optical_metrics_with_tone_finished_core(
            pleochroma::color::metrics::FinishedStone::polished(
                pleochroma::geometry::StoneGeometry::planes_only(&planes),
            ),
            gem,
            0.0,
            std::f32::consts::FRAC_PI_2,
            pleochroma::color::metrics::canonical_environment(),
        );
    tone.value.expect("the tone is measured").l_star.to_bits()
}

/// Certify the changes from an actual Shift seed against the original meet network.
/// Deliberately report implausibly good optical numbers so trusting them is observable.
fn certified(original: &StoneAnalysis, seed: &Design, accepted: &Design) -> OptimizeCandidate {
    let baseline = original.preservation.clone().expect("operation baseline");
    let facts = baseline
        .validate(accepted, PreservationPolicy::RETARGET)
        .expect("same cut");
    let changes = angle_differences(seed, accepted)
        .into_iter()
        .map(|(index, to_deg)| AngleChange {
            index,
            from_deg: seed.tiers[index].angle_deg,
            to_deg,
        })
        .collect();
    let mast_changes: Vec<_> = mast_differences(seed, accepted)
        .into_iter()
        .map(|anchor| MastChange {
            index: anchor.tier_index,
            from_mast: anchor.old_mast,
            to_mast: anchor.new_mast,
        })
        .collect();
    OptimizeCandidate {
        provenance: Some(OptimizationProvenance {
            source: authoring_identity(seed).expect("shifted seed").into(),
            candidate: authoring_identity(accepted).expect("delivered stone"),
            scoring: "fixture".into(),
            policy: PreservationPolicy::RETARGET,
            masts: mast_changes
                .iter()
                .map(|m| (m.index, m.from_mast, m.to_mast))
                .collect(),
            diagnostics: baseline.diagnostics(),
            preservation: facts,
        }),
        preservation_baseline: Some(baseline),
        changes,
        mast_changes,
        after: ObjectiveComponents {
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            tilt_brilliance_pct: 100.0,
        },
        score: -100.0,
        yield_loss_pct: 0.0,
        tone: None,
        look: None,
    }
}

fn shifted(inputs: &SearchInputs<'_>, original: &StoneAnalysis) -> Start {
    let (start, _) = choose_start(inputs, original, &|| false).expect("the start is valid");
    assert_eq!(start.point, StartPoint::Shift);
    assert_ne!(inputs.design, &start.attempt.design);
    start
}

#[test]
fn certified_result_uses_its_own_scale_for_fast_and_full_before_ranking() {
    let (design, current, plan) = absorbing_plan();
    let target = plan.target.material().expect("optical target");
    let settings = SearchSettings {
        preset: ObjectivePreset::Balanced,
        keep_look: true,
        ..quick()
    };
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let start = shifted(&inputs, &original);
    let seed = &start.attempt.design;
    // The delivered stone is the design itself: certified against the original network, optically
    // equal to it, so it offers no improvement. Its width is the stone's own.
    let accepted = design.clone();
    let found = certified(&original, seed, &accepted);
    let ranking = Ranking {
        columns: Columns::measure(&inputs, &live),
        design_score: delivered_numbers(&inputs, &live, &live).score,
    };
    let candidate = finish_candidate(
        &inputs,
        &live,
        seed,
        &found,
        &ranking.columns,
        None,
        &AtomicBool::new(false),
    )
    .expect("certified Shift result");
    assert_eq!(candidate.design, accepted);
    assert_eq!(candidate.kind, CandidateKind::Optimized);
    let original_gem = reference_gem(&design, target);
    let seed_gem = reference_gem(seed, target);
    let delivered = reference_gem(&accepted, target);
    let wrong = reference_gem(&wider_model(&accepted), target);
    assert_ne!(delivered.absorption_path_scale, wrong.absorption_path_scale);
    let expected_column = canonical_column(&accepted, &delivered);
    assert_ne!(
        tone_bits(&accepted, &delivered),
        tone_bits(&accepted, &wrong)
    );
    assert_eq!(
        candidate.metrics,
        RetargetMetrics {
            current_in_current: Some(canonical_column(&design, &reference_gem(&design, &current))),
            current_in_target: Some(canonical_column(&design, &original_gem)),
            retargeted_in_target: Some(expected_column),
        }
    );
    let numbers = full(&accepted, &delivered, &original, &settings);
    assert_eq!(candidate.numbers, numbers);
    let baseline = full(&design, &original_gem, &original, &settings);
    assert_eq!(delivered_numbers(&inputs, &live, &live), baseline);
    // The smaller model has no optical improvement worth offering. Its supplied
    // loss would win, so an early ranking with that loss would wrongly offer it.
    assert!(numbers.score + IMPROVEMENT_FLOOR >= baseline.score);
    assert!(found.score + IMPROVEMENT_FLOOR < baseline.score);
    let seed_analysis = start.attempt.analysis.as_ref().expect("Shift solves");
    let rated = RatedStone::new(seed, seed_analysis, &inputs).expect("measurable seed");
    let ranked = ranked_candidates(
        &inputs,
        &live,
        &start,
        &rated,
        None,
        &[found],
        RunContext {
            ranking: &ranking,
            cancel: &AtomicBool::new(false),
        },
    )
    .expect("not cancelled");
    let start_numbers = delivered_numbers(&inputs, &live, &rated);
    assert_eq!(start_numbers, full(seed, &seed_gem, &original, &settings));
    assert_eq!(
        ranked.dropped,
        [] as [Vec<crate::retarget::validity::InvalidReason>; 0]
    );
    assert_eq!(ranked.candidates.len(), 1);
    assert_eq!(ranked.candidates[0].kind, CandidateKind::Shift);
    assert_eq!(ranked.candidates[0].numbers, start_numbers);
}

/// Fails when an option is ranked by the loss the search supplied (a screening figure)
/// instead of its own full rating. The supplied losses say the reverse of the full ones.
#[test]
fn the_options_are_ranked_by_their_full_rating_not_by_the_supplied_loss() {
    let (design, current, plan) = absorbing_plan();
    let target = plan.target.material().expect("optical target");
    let settings = SearchSettings {
        keep_look: false,
        ..quick()
    };
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let columns = Columns::measure(&inputs, &live);
    let whole = shifted(&inputs, &original).attempt.design;
    let half = largest_part(&inputs, &original, 0.5, &|_| true, &|| false)
        .expect("not stopped")
        .expect("half the change is valid")
        .1
        .design;
    assert_ne!(whole, half);
    let full_of = |accepted: &Design| {
        full(
            accepted,
            &reference_gem(accepted, target),
            &original,
            &settings,
        )
        .score
    };
    let (better, worse) = if full_of(&whole) < full_of(&half) {
        (whole, half)
    } else {
        (half, whole)
    };
    assert!(
        full_of(&better) < full_of(&worse),
        "premise: they rate apart"
    );

    let deliver = |accepted: &Design, supplied: f32| {
        let mut found = certified(&original, &design, accepted);
        found.score = supplied;
        finish_candidate(
            &inputs,
            &live,
            &design,
            &found,
            &columns,
            None,
            &AtomicBool::new(false),
        )
        .expect("a certified option")
    };
    // The screening order is the wrong way round.
    let candidates = vec![deliver(&worse, -100.0), deliver(&better, 100.0)];
    let selection = select(
        candidates,
        original.preservation.as_ref().expect("baseline"),
        Scores {
            design: 1.0e9,
            start: 1.0e9,
        },
        3,
        false,
        &AtomicBool::new(false),
    )
    .expect("not cancelled");
    let first = selection.offered.first().expect("an option is offered");
    assert_eq!(first.design, better);
    assert_eq!(first.numbers.score.to_bits(), full_of(&better).to_bits());
}

#[test]
fn stale_and_incomplete_parameters_are_refused_before_measuring() {
    let (design, current, plan) = absorbing_plan();
    let settings = quick();
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let start = shifted(&inputs, &original);
    let seed = &start.attempt.design;
    let accepted = design.clone();
    let found = certified(&original, seed, &accepted);
    let columns = Columns::measure(&inputs, &live);
    let rejected = |source: &Design, result: &OptimizeCandidate| {
        let (failure, count) = count_columns(|| {
            finish_candidate(
                &inputs,
                &live,
                source,
                result,
                &columns,
                None,
                &AtomicBool::new(false),
            )
        });
        let Err(Refusal::Invalid(reasons)) = failure else {
            panic!("expected an invalid result, got {failure:?}");
        };
        assert_eq!(count, 0);
        let [reason] = reasons.as_slice() else {
            panic!("expected one refusal, got {reasons:?}");
        };
        reason.clone()
    };
    let stale_angle = |reason, index| {
        assert!(matches!(
            reason,
            InvalidReason::DeliveryFailed { tier: Some(i), tier_id: Some(id), .. }
                if i == index && id == seed.tier_ids[index]
        ));
    };
    stale_angle(rejected(&design, &found), found.changes[0].index);
    let mut stale = found.clone();
    stale.changes[0].from_deg += 1.0;
    stale_angle(rejected(seed, &stale), stale.changes[0].index);
    let mut missing = found.clone();
    missing.mast_changes.pop().expect("a mast change");
    assert!(matches!(
        rejected(seed, &missing),
        InvalidReason::Preservation(v) if v != PreservationViolation::Cancelled
    ));
    for angle in [true, false] {
        let mut absent = found.clone();
        if angle {
            absent.changes[0].index = seed.tiers.len();
        } else {
            absent.mast_changes[0].index = seed.tiers.len();
        }
        let reason = rejected(seed, &absent);
        assert!(matches!(
            reason,
            InvalidReason::DeliveryFailed {
                tier: Some(8),
                tier_id: None,
                ..
            }
        ));
        assert_eq!(
            reason.message(),
            "Tier #9 no longer exists. Run Optimize again."
        );
    }
    let mut altered = found;
    altered.provenance.as_mut().expect("proof").policy = PreservationPolicy::OPTIMIZE;
    assert_eq!(rejected(seed, &altered), InvalidReason::MissingValidation);
}

#[test]
fn delivery_preserves_the_tier_and_distinguishes_stale_proof_from_missing_validation() {
    let (design, _, plan) = absorbing_plan();
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let columns = Columns::measure(&inputs, &live);
    let found = certified(&original, &design, &design);
    let deliver = |candidate: &OptimizeCandidate, cancelled| {
        finish_candidate(
            &inputs,
            &live,
            &design,
            candidate,
            &columns,
            None,
            &AtomicBool::new(cancelled),
        )
    };
    let refused = |candidate: &OptimizeCandidate| {
        let Err(Refusal::Invalid(mut reasons)) = deliver(candidate, false) else {
            panic!("expected a refused delivery");
        };
        assert_eq!(reasons.len(), 1);
        reasons.pop().unwrap()
    };

    for (index, message) in [
        (
            1,
            "The angle of tier #2 (Star) has changed. Run Optimize again.",
        ),
        (
            5,
            "The angle of tier #6 (Pavilion Main) has changed. Run Optimize again.",
        ),
    ] {
        let mut stale = found.clone();
        stale.changes.push(AngleChange {
            index,
            from_deg: 30.0,
            to_deg: 31.0,
        });
        let reason = refused(&stale);
        assert!(matches!(
            reason,
            InvalidReason::DeliveryFailed { tier: Some(i), tier_id: Some(id), .. }
                if i == index && id == design.tier_ids[index]
        ));
        assert_eq!(reason.message(), message);
    }
    let mut stale = found.clone();
    stale.provenance.as_mut().unwrap().candidate.clear();
    let reason = refused(&stale);
    assert_eq!(
        reason,
        InvalidReason::Preservation(PreservationViolation::StaleCandidate)
    );
    assert_eq!(
        reason.message(),
        "The design changed since the original meets were captured."
    );

    stale.provenance = None;
    let reason = refused(&stale);
    assert_eq!(reason, InvalidReason::MissingValidation);
    assert_eq!(
        reason.message(),
        "The result lacks validation for this retarget."
    );

    assert!(matches!(deliver(&found, true), Err(Refusal::Cancelled)));
    let delivered = deliver(&found, false).expect("unmodified proof");
    assert_eq!(delivered.design, design);
    assert!(delivered.validity.allows_apply());
}

#[test]
fn the_previous_start_uses_its_own_width_and_cancel_skips_delivery() {
    let (design, _, plan) = absorbing_plan();
    let target = plan.target.material().expect("optical target");
    let settings = SearchSettings {
        keep_look: false,
        ..quick()
    };
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let start = Start {
        attempt: Attempt::unchanged(&design, &original),
        point: StartPoint::Unchanged,
        fraction: 0.0,
    };
    let mut previous = shifted(&inputs, &original);
    // The previous start's own stone: same authoring as the live design, so its candidate is
    // certified; its width is its own, the scale a delivery must use for it.
    let scaled = previous.attempt.design.clone();
    previous.attempt.analysis = analyze(&scaled, false);
    previous.attempt.design = scaled.clone();
    let ranking = Ranking {
        columns: Columns::measure(&inputs, &live),
        design_score: delivered_numbers(&inputs, &live, &live).score,
    };
    let rank = |source: &RatedStone<'_>, cancelled| {
        ranked_candidates(
            &inputs,
            source,
            &start,
            &live,
            Some(&previous),
            &[],
            RunContext {
                ranking: &ranking,
                cancel: &AtomicBool::new(cancelled),
            },
        )
    };
    let (cancelled, columns) = count_columns(|| rank(&live, true));
    assert!(matches!(cancelled, Err(SearchError::Cancelled)));
    assert_eq!(columns, 0);

    // All optical inputs are still usable. Only the original's meet network is missing.
    let mut incomplete = original.clone();
    incomplete.preservation = None;
    let unverified = RatedStone::new(&design, &incomplete, &inputs).expect("still measurable");
    assert!(matches!(
        rank(&unverified, false),
        Err(SearchError::Unusable(InvalidReason::MissingBaseline))
    ));
    assert!(matches!(
        rank(&unverified, true),
        Err(SearchError::Cancelled)
    ));

    let ranked = rank(&live, false).expect("ranked");
    assert_eq!(ranked.candidates.len(), 1);
    let other = &ranked.candidates[0];
    assert_eq!(other.kind, CandidateKind::Shift);
    let gem = reference_gem(&scaled, target);
    let wrong = reference_gem(&wider_model(&scaled), target);
    assert_ne!(gem.absorption_path_scale, wrong.absorption_path_scale);
    let own = reference_gem(&design, target);
    assert_eq!(
        delivered_numbers(&inputs, &live, &live),
        full(&design, &own, &original, &settings)
    );
    assert_eq!(other.numbers, full(&scaled, &gem, &original, &settings));
    assert_ne!(tone_bits(&scaled, &gem), tone_bits(&scaled, &wrong));
    assert_eq!(
        other.metrics.retargeted_in_target,
        Some(canonical_column(&scaled, &gem))
    );
}

#[test]
fn a_template_without_a_material_cannot_start_an_optical_search() {
    let (design, _, mut plan) = absorbing_plan();
    plan.target = PlanTarget::template_index(plan.n_to).expect("valid schedule");
    let (result, columns) = count_columns(|| run(&design, &plan, &quick()));
    assert!(matches!(
        result,
        Err(SearchError::Unusable(InvalidReason::Optics(_)))
    ));
    assert_eq!(columns, 0);
}

#[test]
fn the_report_scores_the_actual_start_and_every_listed_stone() {
    let (design, current, plan) = absorbing_plan();
    let target = plan.target.material().expect("optical target");
    let settings = quick();
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let original = analyze(&design, true).expect("live");
    let start = shifted(&inputs, &original);
    let seed = &start.attempt.design;
    let report = run_search(&inputs, &AtomicBool::new(false), &|_, _| {}).expect("search");
    assert_eq!(report.start, StartPoint::Shift);
    // The start stone's own numbers, scored from its own design and analysis.
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let start_analysis = start.attempt.analysis.as_ref().expect("the Shift solves");
    let start_stone = RatedStone::new(seed, start_analysis, &inputs).expect("measurable start");
    assert_eq!(
        delivered_numbers(&inputs, &live, &start_stone),
        full(seed, &reference_gem(seed, target), &original, &settings)
    );
    let current_in_current = Some(canonical_column(&design, &reference_gem(&design, &current)));
    let current_in_target = Some(canonical_column(&design, &reference_gem(&design, target)));
    assert_ne!(current_in_current, current_in_target);
    assert_ne!(
        report.candidates,
        [] as [crate::retarget::search::SearchCandidate; 0]
    );
    assert!(listed_in_order(&report));
    for option in report.candidates {
        let gem = reference_gem(&option.design, target);
        assert_eq!(
            option.numbers,
            full(&option.design, &gem, &original, &settings)
        );
        assert_eq!(
            option.metrics,
            RetargetMetrics {
                current_in_current,
                current_in_target,
                retargeted_in_target: Some(canonical_column(&option.design, &gem)),
            }
        );
    }
}

#[test]
fn a_cancelled_solve_of_a_result_ends_the_search_as_cancelled() {
    let (design, current, plan) = absorbing_plan();
    let settings = quick();
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let original = analyze(&design, true).expect("live");
    let live = RatedStone::new(&design, &original, &inputs).expect("measurable");
    let start = shifted(&inputs, &original);
    let seed = &start.attempt.design;
    let accepted = design.clone();
    let found = certified(&original, seed, &accepted);
    let columns = Columns::measure(&inputs, &live);
    let outcome = finish_candidate(
        &inputs,
        &live,
        seed,
        &found,
        &columns,
        None,
        &AtomicBool::new(true),
    );
    assert!(
        matches!(outcome, Err(Refusal::Cancelled)),
        "a cancelled solve ends the search, it is no dropped result"
    );
}
