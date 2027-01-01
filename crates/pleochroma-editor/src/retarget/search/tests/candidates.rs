//! The options a search lists: the ranking inputs, one undo step per applied option, and a
//! Shift that is not valid.

use super::*;

#[test]
fn keep_look_off_leaves_the_shape_target_out_of_the_ranking() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let original = analyze(&design, false).expect("the brilliant solves");
    let on = quick();
    let off = SearchSettings {
        keep_look: false,
        ..quick()
    };
    assert!(on.keep_look, "the default keeps the look");
    let target = shape_target(&on, &original).expect("keep the look builds a target");
    assert_eq!(target.table_percent, original.table_percent);
    assert_eq!(target.crown_to_pavilion, original.crown_to_pavilion);
    assert!((target.weight - KEEP_LOOK_WEIGHT).abs() < f32::EPSILON);
    assert_eq!(shape_target(&off, &original), None);

    let (scope, blocks) = retarget_scope(&design);
    let options_for = |settings: &SearchSettings| {
        let inputs = inputs(&design, &plan, settings);
        search_options(
            &inputs,
            &original,
            &design,
            &BTreeMap::new(),
            GuardFractions {
                overall: 0.5,
                thinnest: 0.5,
            },
            &scope,
            &blocks,
        )
    };
    assert_eq!(options_for(&off).shape_target, None);
    assert_eq!(options_for(&on).shape_target, Some(target));
}

#[test]
fn the_notes_mention_the_penalty_only_when_the_look_was_kept() {
    let mut report = bare_report(StartPoint::Shift, 4);
    assert!(
        !report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
    report.keep_look = true;
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
    // Nothing was searched, so there was nothing to penalise.
    report.free_tiers = 0;
    assert!(
        !report
            .notes()
            .iter()
            .any(|note| note.contains("keep the look"))
    );
}

#[test]
fn applying_a_candidate_is_one_undo_step_and_undoes_exactly() {
    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let report = run(&design, &plan, &quick()).expect("the search runs");
    assert_ne!(report.candidates, Vec::new());
    for candidate in &report.candidates {
        assert_eq!(candidate.metrics.current_in_current, None);
        let proposal = plan.with_angles(&design, &candidate.angles).proposal();
        let edit =
            apply_with_anchors(&design, &proposal, &candidate.anchors).expect("preserved retarget");
        let mut applied = design.clone();
        let mut history = History::new();
        history
            .apply(&mut applied, edit)
            .expect("the batch applies");
        assert_eq!(applied.tiers, candidate.design.tiers);

        assert!(history.undo(&mut applied).expect("undo works"));
        assert_eq!(applied, design, "one undo restores angles and masts");
        assert!(!history.can_undo(), "the retarget was one undo step");
    }
}

#[test]
fn a_shift_that_is_not_valid_never_leaves_an_invalid_option() {
    // The Star follows the Crown Main by a relation, and a crown fraction this large turns
    // the Crown Main so far that the relation asks the Star for an angle past the 90 degree
    // limit: the Shift cannot be followed and is not valid.
    let mut design = brilliant_at(1.72);
    let star = tier_named(&design, "Star");
    follow(&mut design, star, "[Crown Main] * 3 - 88.5");
    let crown = CrownShift {
        fraction: 6.0,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target_at(1.544), crown, &[]);
    let settings = SearchSettings {
        evaluations: 12,
        keep: 1,
        ..SearchSettings::default()
    };
    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_eq!(
        report.shift_validity.status,
        ValidityStatus::Invalid,
        "{:?}",
        report.shift_validity.reasons
    );
    assert_ne!(report.start, StartPoint::Shift);
    assert!(
        report
            .notes()
            .iter()
            .any(|note| note.contains("Shift alone is not valid here")),
        "{:?}",
        report.notes()
    );
    for candidate in &report.candidates {
        assert_eq!(candidate.validity.status, ValidityStatus::Valid);
    }
}

#[test]
fn the_full_score_uses_the_grading_tray_for_the_finished_stone() {
    use crate::retarget::metrics::reference::{canonical_column, column_under};
    use pleochroma::optics::LightingPreset;
    use pleochroma_cut_core::{
        CANONICAL_LIGHTING_PRESET, Edit, TierFrosting,
        optimize::{ObjectiveFidelity, ScoringSetup, score_finished_design},
    };

    let mut frosted = brilliant_at(1.72);
    frosted
        .apply_edit(Edit::SetTierFrosting {
            index: tier_named(&frosted, "Pavilion Main"),
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let settings = SearchSettings {
        keep_look: false,
        preset: ObjectivePreset::LowWindowing,
        ..quick()
    };
    let mut distinguishes_rings = false;
    for design in [Design::concave_fixture(), frosted] {
        let original = analyze(&design, false).expect("the stone closes");
        let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
        let inputs = inputs(&design, &plan, &settings);
        let solved = design.solve().expect("the stone solves");
        let planes = design.planes_from_solved(&solved);
        let reference = |lighting| {
            let scored = score_finished_design(
                &design,
                &solved,
                &planes,
                &reference_gem(&design, plan.target.material().expect("optical target")),
                ScoringSetup {
                    weights: &ObjectivePreset::LowWindowing.weights(),
                    fidelity: ObjectiveFidelity::Full,
                    lighting,
                },
                None,
            );
            CandidateNumbers {
                score: scored.score,
                windowing_pct: scored.after.windowing_pct,
                brilliance_pct: scored.after.tilt_brilliance_pct,
                extinction_pct: scored.after.extinction_pct,
                yield_loss_pct: scored.yield_loss_pct,
            }
        };
        let canonical = reference(CANONICAL_LIGHTING_PRESET);
        let finished = RatedStone::new(&design, &original, &inputs).expect("a finished stone");
        assert_eq!(delivered_numbers(&inputs, &finished, &finished), canonical);
        // A configured lighting moves no number, although the ring rig rates this stone
        // otherwise (the table-up column traced under it, apart from any scorer).
        assert_eq!(reference(LightingPreset::RingLights), canonical);
        let gem = reference_gem(&design, plan.target.material().expect("optical target"));
        distinguishes_rings |= column_under(&design, &gem, LightingPreset::RingLights)
            != canonical_column(&design, &gem);
    }
    assert!(distinguishes_rings);
}

#[test]
fn every_option_is_rated_under_the_rating_conditions() {
    use crate::retarget::metrics::measure_analysis_column;
    use pleochroma_cut_core::optimize::{ObjectiveFidelity, ScoringSetup, score_finished_design};

    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let report = run(&design, &plan, &settings).expect("the search runs");
    assert_eq!(settings.config().lighting, crate::rating::RATING_LIGHTING);
    assert!(
        !report.candidates.is_empty(),
        "the sapphire case lists options"
    );

    let material = plan
        .target
        .material()
        .expect("the target material resolves");
    let weights = settings.preset.weights();
    let original = analyze(&design, true).expect("the design solves and closes");
    let current_gem = reference_gem(&design, material);
    for candidate in &report.candidates {
        let solved = candidate.design.solve().expect("the option solves");
        let planes = candidate.design.planes_from_solved(&solved);
        let gem = reference_gem(&candidate.design, material);
        let scored = score_finished_design(
            &candidate.design,
            &solved,
            &planes,
            &gem,
            ScoringSetup {
                weights: &weights,
                fidelity: ObjectiveFidelity::Full,
                lighting: crate::rating::RATING_LIGHTING,
            },
            shape_target(&settings, &original),
        );
        assert_eq!(
            candidate.numbers,
            CandidateNumbers::new(scored.after, scored.score, scored.yield_loss_pct)
        );
        assert_eq!(
            candidate.metrics.current_in_target,
            measure_analysis_column(&original, &current_gem)
        );
    }
}

#[test]
fn an_unplaceable_tool_never_gets_a_shell_column_or_search_score() {
    use crate::retarget::{
        check::{CheckInputs, MetricsRequest, check_retarget},
        metrics::{
            RetargetMetrics, measure_analysis_column, measure_column, reference::count_columns,
        },
    };

    let (design, solved) = crate::rating::tests::unplaceable_design();
    let current = resolved(&MaterialSelection {
        name: Some("Sapphire".into()),
        ..MaterialSelection::none()
    });
    let gem = reference_gem(&design, &current);
    let planes = design.planes_from_solved(&solved);
    let stone = analyze(&design, true).expect("the flat shell closes and its network is captured");
    assert!(stone.preservation.is_some());
    assert_eq!(stone.planes, planes);
    assert!(measure_column(&planes, &gem).is_some());
    assert!(design.concave_tools_from_planes(&planes).is_err());

    let plan = build_shift_plan(&design, &target_at(1.7681), CrownShift::default(), &[])
        .expect("valid Shift plan");
    let settings = quick();
    let inputs = SearchInputs {
        current_gem: Some(&current),
        ..inputs(&design, &plan, &settings)
    };
    let ((), count) = count_columns(|| {
        assert!(stone.tools().is_err());
        assert_eq!(measure_analysis_column(&stone, &gem), None);
        let check = check_retarget(&CheckInputs {
            design: &design,
            plan: &plan,
            current_gem: Some(&current),
            girdle: None,
            metrics: MetricsRequest::Measure,
        });
        assert_eq!(check.metrics, RetargetMetrics::default());
        let probe = probe_evaluation(&design, &gem, &plan, &settings);
        assert!(probe.solved);
        assert!(!probe.projected);
        assert!(probe.column.is_none());
        assert_eq!(probe.free_tiers, None);
        let result = run_search(&inputs, &AtomicBool::new(false), &|_, _| {
            panic!("a failed placement must stop the search before optimization")
        });
        assert!(matches!(result, Err(SearchError::Unusable(_))));
        let delivery = RatedStone::new(&design, &stone, &inputs)
            .map(|rated| delivered_numbers(&inputs, &rated, &rated));
        assert!(matches!(delivery, Err(InvalidReason::Optics(_))));
    });
    assert_eq!(count, 0);
}

#[test]
fn the_columns_are_measured_once_per_search() {
    use crate::retarget::metrics::MetricColumn;

    let design = brilliant_at(1.72);
    let plan = plan_for(&design, &target_at(1.7681), SAPPHIRE_CROWN, &[]);
    let settings = quick();
    let inputs = inputs(&design, &plan, &settings);
    let original = analyze(&design, true).expect("the design solves and closes");
    let live = RatedStone::new(&design, &original, &inputs).expect("a measurable stone");
    let (start, _) = choose_start(&inputs, &original, &|| false).expect("not stopped");
    let sentinel = MetricColumn {
        windowing_pct: -1.0,
        brilliance_pct: -1.0,
        extinction_pct: -1.0,
        extinct_by_head_pct: None,
    };
    let ranking = Ranking {
        columns: Columns {
            current_in_current: Some(sentinel),
            current_in_target: Some(sentinel),
        },
        design_score: delivered_numbers(&inputs, &live, &live).score,
    };
    let ran = search_from(
        &inputs,
        &live,
        &start,
        None,
        None,
        RunContext {
            ranking: &ranking,
            cancel: &AtomicBool::new(false),
        },
        &|_, _| {},
    )
    .expect("the run works");
    assert!(
        !ran.candidates.is_empty(),
        "the sapphire case lists options"
    );
    for candidate in &ran.candidates {
        assert_eq!(
            candidate.metrics.current_in_current,
            Some(sentinel),
            "{:?}",
            candidate.kind
        );
        assert_eq!(
            candidate.metrics.current_in_target,
            Some(sentinel),
            "{:?}",
            candidate.kind
        );
    }
}
