//! The Trials book's own rules: the automatic label, "Record Every Change", the figures a
//! trial recorded before its score gets when they arrive, which trials a re-score takes and
//! what each is scored under, and the pattern stamps.

use super::{
    HeldTrial, MeasuredPattern, PATTERN_CAPTION, PatternStamp, PreviewMark, RunFigures,
    StripState, TrialBook, TrialDraft, TrialOrigin, TrialPattern, ViewInputs, comparable_baseline,
    hold_now, hold_other, trial_key, trial_label,
};
use crate::sweep::test_support::{PAVILION_MAIN, figures, rbc};
use pleochroma::color::metrics::{PatternFigures, TiltMeans, TiltWindow};
use pleochroma_cut_core::{
    ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta, StoneRenderEffects,
    explore::{PathFigures, ShapeFigures, TableUpFigures},
};

/// `design` held as a trial of `origin` with no label and no default axis.
fn held(design: &Design, origin: TrialOrigin) -> HeldTrial {
    hold_other(design.clone(), None, 1, &plain_key, origin, None)
}

/// The key of a design with no library facts.
fn plain_key(design: &Design) -> String {
    trial_key(&design.material, &design.render_effects, None)
}

/// A standard round brilliant design without a material selection.
fn fresh_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

#[test]
fn a_hook_trial_skips_its_own_edit_and_a_hand_trial_does_not() {
    let design = rbc();
    let mut book = TrialBook::new();
    book.every_change = true;
    // The watch learns the history as it stands.
    assert!(!book.wants_edit_trial(1, &[], true, 0));

    // A hook records its own change; the edit it made is not recorded again.
    book.push(held(&design, TrialOrigin::BeforeOptimize), None);
    book.own_edit_recorded(1, &[(1, false)]);
    assert!(!book.wants_edit_trial(1, &[(1, false)], true, 1_000));
    assert!(
        book.wants_edit_trial(1, &[(1, false), (2, false)], true, 2_000),
        "the next committed edit is recorded"
    );

    // A trial kept by hand makes no edit of its own: the first fresh revision counts.
    let mut hand = TrialBook::new();
    hand.every_change = true;
    assert!(!hand.wants_edit_trial(1, &[], true, 0));
    hand.push(held(&design, TrialOrigin::Manual), None);
    assert!(hand.wants_edit_trial(1, &[(1, false)], true, 500));
}

#[test]
fn a_hook_trial_does_not_record_an_undo_or_a_redo() {
    let design = rbc();
    let mut book = TrialBook::new();
    book.every_change = true;
    assert!(!book.wants_edit_trial(1, &[], true, 0));
    book.push(held(&design, TrialOrigin::BeforeOptimize), None);
    book.own_edit_recorded(1, &[(1, false)]);
    assert!(!book.wants_edit_trial(1, &[(1, false)], true, 0));
    assert!(!book.wants_edit_trial(1, &[(1, true)], true, 1_000));
    assert!(
        !book.wants_edit_trial(1, &[(1, false)], true, 2_000),
        "seeing the revision again is a redo, not an edit"
    );
    assert!(book.wants_edit_trial(1, &[(1, false), (2, false)], true, 3_000));
}

#[test]
fn a_trial_kept_without_an_edit_does_not_hide_the_next_edit() {
    let origins = [
        TrialOrigin::Manual,
        TrialOrigin::Sweep,
        TrialOrigin::TwoTierSweep,
        TrialOrigin::OptimizeCandidate,
        TrialOrigin::BeforeOptimize,
        TrialOrigin::BeforeRetarget,
        TrialOrigin::Tune,
        TrialOrigin::BeforePaths,
        TrialOrigin::PathCandidate,
    ];
    for origin in origins {
        let mut book = TrialBook::new();
        book.every_change = true;
        assert!(!book.wants_edit_trial(1, &[], true, 0));
        book.push(held(&rbc(), origin), None);
        assert!(
            book.wants_edit_trial(1, &[(1, false)], true, 1_000),
            "{origin:?}"
        );
    }
}

#[test]
fn an_edit_is_wanted_only_while_recording_is_on_and_a_design_is_open() {
    let looks = |every_change: bool, has_design: bool| {
        let mut book = TrialBook::new();
        book.every_change = every_change;
        assert!(!book.wants_edit_trial(1, &[], has_design, 0));
        let wanted = book.wants_edit_trial(1, &[(1, false)], has_design, 1_000);
        (wanted, book.owed)
    };
    assert_eq!(looks(false, true), (false, None));
    assert_eq!(looks(true, false), (false, None));
    assert_eq!(looks(true, true), (true, None));

    // A hook's edit told to a book that has not looked yet is known afterwards.
    let mut book = TrialBook::new();
    book.every_change = true;
    book.own_edit_recorded(1, &[(1, false)]);
    assert!(!book.wants_edit_trial(1, &[(1, false)], true, 1_000));
    assert!(book.wants_edit_trial(1, &[(1, false), (2, false)], true, 2_000));
}

#[test]
fn a_trial_recorded_before_its_figures_gets_them_when_they_arrive() {
    let design = rbc();
    let mut book = TrialBook::new();
    let mut before = held(&design, TrialOrigin::Manual);
    before.awaiting = Some(7);
    let number = book.push(before, None);
    let metrics = figures(52.0, 4.0);
    let scored_key = "diamond;caxis=1.00/2.00";
    book.fill_pending(Some(7), &|generation| {
        (generation == 7).then(|| (scored_key.to_owned(), Some(metrics)))
    });
    let trial = book.list.get(number).expect("the trial is kept");
    assert_eq!(trial.metrics, Some(metrics));
    assert_eq!(trial.material_key, scored_key);
    assert!(!book.wants_rescore(trial, scored_key));
    assert!(!book.needs_rescore(scored_key));

    // A generation that moved on without figures leaves the trial to "Re-score Trials".
    let mut stale = held(&design, TrialOrigin::Manual);
    stale.awaiting = Some(8);
    let number = book.push(stale, None);
    book.fill_pending(Some(9), &|_| None);
    let trial = book.list.get(number).expect("the trial is kept");
    assert!(trial.metrics.is_none());
    let key = trial.material_key.clone();
    assert!(book.wants_rescore(trial, &key));
    assert!(book.needs_rescore(&key));
}

#[test]
fn filling_a_waiting_trial_says_whether_the_list_changed() {
    let design = rbc();
    let mut book = TrialBook::new();
    let mut waiting = held(&design, TrialOrigin::Manual);
    waiting.awaiting = Some(7);
    book.push(waiting, None);
    let metrics = figures(52.0, 4.0);
    let delivered = |generation: u64| {
        (generation == 7).then(|| ("diamond".to_owned(), Some(metrics)))
    };
    assert!(!book.fill_pending(None, &delivered), "no design");
    assert!(!book.fill_pending(Some(7), &|_| None), "still waiting");
    assert!(book.fill_pending(Some(7), &delivered), "filled");
    assert!(!book.fill_pending(Some(7), &delivered), "nothing waits");

    let mut given_up = held(&design, TrialOrigin::Manual);
    given_up.awaiting = Some(8);
    let number = book.push(given_up, None);
    assert!(book.fill_pending(Some(9), &|_| None), "given up");
    assert_eq!(book.pending, Vec::<(u32, u64)>::new());
    assert!(book.list.get(number).expect("kept").metrics.is_none());
}

#[test]
fn the_first_trial_is_labelled_against_the_baseline() {
    let baseline = rbc();
    let mut changed = baseline.clone();
    let angle = changed.tiers[PAVILION_MAIN].angle_deg;
    changed.tiers[PAVILION_MAIN].angle_deg = angle - 0.25;

    let mut book = TrialBook::new();
    let first = book.push(held(&changed, TrialOrigin::Manual), Some(&baseline));
    let label = book.list.get(first).expect("kept").label.clone();
    assert_eq!(label, trial_label(&baseline, &changed));
    assert!(label.contains("41.00 \u{2192} 41.25"), "{label}");

    // A later trial compares with the trial before, not with the Baseline.
    let second = book.push(held(&baseline, TrialOrigin::Manual), Some(&changed));
    let label = book.list.get(second).expect("kept").label.clone();
    assert_eq!(label, trial_label(&changed, &baseline));

    // Neither a trial before nor a Baseline: the first trial.
    let mut empty = TrialBook::new();
    let number = empty.push(held(&baseline, TrialOrigin::Manual), None);
    assert_eq!(
        empty.list.get(number).map(|trial| trial.label.as_str()),
        Some("First trial")
    );
}

#[test]
fn a_design_held_before_its_figures_awaits_the_generation() {
    let design = rbc();
    let held = hold_now(
        &design,
        2,
        7,
        StripState::default(),
        &plain_key,
        TrialOrigin::Manual,
        None,
    );
    assert_eq!(held.awaiting, Some(7));
    assert_eq!(held.epoch, 2);
    assert!(held.metrics.is_none());
    assert!(!held.scored_no_stone);
    assert_eq!(
        held.key,
        trial_key(&design.material, &design.render_effects, None)
    );

    let metrics = figures(50.0, 5.0);
    let held = hold_now(
        &design,
        2,
        7,
        StripState {
            figures: Some(("strip-key".to_owned(), Some(metrics))),
            solved: None,
        },
        &plain_key,
        TrialOrigin::OptimizeCandidate,
        Some("candidate".to_owned()),
    );
    assert_eq!(held.awaiting, None);
    assert_eq!(held.metrics, Some(metrics));
    assert_eq!(held.key, "strip-key");
    assert_eq!(held.label.as_deref(), Some("candidate"));
    assert_eq!(held.origin, TrialOrigin::OptimizeCandidate);
    assert!(!held.scored_no_stone);

    // The strip scored the generation and found no stone: nothing is awaited, nothing is scored.
    let held = hold_now(
        &design,
        2,
        7,
        StripState {
            figures: Some(("strip-key".to_owned(), None)),
            solved: None,
        },
        &plain_key,
        TrialOrigin::Manual,
        None,
    );
    assert!(held.scored_no_stone);
    assert_eq!(held.awaiting, None);
}

#[test]
fn a_trial_scored_with_no_stone_never_offers_a_rescore() {
    let design = rbc();
    let mut book = TrialBook::new();
    let mut held = held(&design, TrialOrigin::Manual);
    held.scored_no_stone = true;
    let number = book.push(held, None);
    let trial = book.list.get(number).expect("the trial is kept");
    assert!(trial.metrics.is_none());
    assert!(!book.wants_rescore(trial, &trial.material_key));
    assert!(!book.needs_rescore(&trial.material_key));
}

#[test]
fn a_rescore_is_offered_for_material_optics_and_axis_but_never_for_effects() {
    let design = fresh_design();
    let now = "A;fx=x;optics=1;caxis=1.00/2.00";
    let cases = [
        ("B;fx=x;optics=1;caxis=1.00/2.00", true, "another material"),
        ("A;fx=x;optics=2;caxis=1.00/2.00", true, "other optics"),
        ("A;fx=x;optics=1;caxis=3.00/4.00", true, "another axis"),
        ("A;fx=y;optics=1;caxis=1.00/2.00", false, "other effects"),
        (
            "A;fx=y;optics=1;caxis=3.00/4.00",
            false,
            "other effects and axis",
        ),
        (now, false, "the same conditions"),
    ];
    let mut book = TrialBook::new();
    let numbers: Vec<u32> = cases
        .iter()
        .map(|(key, _, _)| {
            let number = book.list.push(TrialDraft {
                design: design.clone(),
                solved: None,
                metrics: None,
                material_key: (*key).to_owned(),
                design_epoch: 1,
                label: String::new(),
                origin: TrialOrigin::Manual,
            });
            // Scored, and no stone: only the key can make it want a re-score.
            book.no_stone.insert(number);
            number
        })
        .collect();
    for (number, (_, wanted, why)) in numbers.iter().zip(cases) {
        let trial = book.list.get(*number).expect("the trial is kept");
        assert_eq!(book.wants_rescore(trial, now), wanted, "{why}");
    }
    let items = book.items_to_rescore(now, &design);
    assert_eq!(items.len(), 3, "the three that a re-score can change");
}

#[test]
fn rescoring_an_item_takes_the_axis_of_the_design_now_and_keeps_the_effects() {
    let base = rbc();
    let rutile = MaterialSelection {
        name: Some("Rutile".to_owned()),
        ..MaterialSelection::none()
    };
    let axis_at = |tilt: f64| StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: 0.0,
        ..StoneRenderEffects::default()
    };
    let mut trial_design = base.clone();
    trial_design.material = rutile.clone();
    trial_design.render_effects = StoneRenderEffects {
        girdle_frosted: true,
        edge_rounding_radius: 0.01,
        ..axis_at(0.0)
    };
    let mut book = TrialBook::new();
    book.list.push(TrialDraft {
        design: trial_design,
        solved: None,
        metrics: None,
        material_key: trial_key(&rutile, &axis_at(0.0), None),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::Manual,
    });
    let mut now = base;
    now.material = rutile.clone();
    now.render_effects = axis_at(45.0);
    let key = trial_key(&rutile, &now.render_effects, None);

    let items = book.items_to_rescore(&key, &now);
    assert_eq!(items.len(), 1, "the trial sits at another axis");
    let item = &items[0];
    assert_eq!(item.number, 1);
    assert!(item.design.render_effects.c_axis_override_enabled);
    assert_eq!(item.design.render_effects.c_axis_tilt_deg, 45.0);
    assert_eq!(item.design.render_effects.c_axis_azimuth_deg, 0.0);
    assert!(
        item.design.render_effects.girdle_frosted,
        "the trial's own frosted girdle stays"
    );
    assert_eq!(
        item.design.render_effects.edge_rounding_radius, 0.01,
        "the trial's own edge rounding stays"
    );
    assert_eq!(item.design.material, rutile);
    assert!(item.solved.is_none());
}

/// Fails when a stored trial is reused although the contents of its material changed, or
/// scored again although nothing did. The count is of the designs "Re-score Trials" would
/// measure.
#[test]
fn a_trial_is_reused_only_under_its_own_material_contents() {
    let design = rbc();
    let key = |optics: &str| {
        super::trial_key_with_optics(&design.material, &design.render_effects, None, Some(optics))
    };
    let mut book = TrialBook::new();
    book.list.push(TrialDraft {
        design: design.clone(),
        solved: None,
        metrics: Some(figures(70.0, 5.0)),
        material_key: key("aaaa"),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::Manual,
    });
    let measured_again = |now: &str| book.items_to_rescore(now, &design).len();
    assert_eq!(measured_again(&key("aaaa")), 0, "an exact match is reused");
    assert_eq!(
        measured_again(&key("bbbb")),
        1,
        "only the contents of the material differ"
    );
}

#[test]
fn a_measured_pattern_made_against_another_stamp_is_not_shown() {
    let design = rbc();
    let mut book = TrialBook::new();
    let number = book.push(held(&design, TrialOrigin::Manual), None);
    book.select(Some(number));
    let made = ("diamond".to_owned(), 3);
    book.file_pattern(
        number,
        MeasuredPattern {
            trial: PatternFigures::default(),
            baseline: None,
        },
        made.clone(),
        book.list.get(number).expect("kept").material_key.clone(),
    );
    let view = |stamp_now: PatternStamp| {
        book.view(ViewInputs {
            current_key: "diamond",
            design_open: true,
            baseline_label: "",
            baseline_metrics: None,
            stamp_now,
            rescoring: false,
            pattern_measuring: false,
        })
    };

    let fresh = view(made);
    assert_eq!(fresh.selected, 1);
    assert_eq!(fresh.selected_label, "Trial 1: First trial");
    assert!(
        fresh
            .figures
            .iter()
            .any(|group| group.title == PATTERN_CAPTION),
        "a measurement made against the current stamp is shown"
    );
    assert!(!fresh.pattern.pattern_missing);

    let stale = view(("diamond".to_owned(), 4));
    assert!(
        !stale
            .figures
            .iter()
            .any(|group| group.title == PATTERN_CAPTION),
        "a measurement made against another Baseline is not shown"
    );
    assert!(stale.pattern.pattern_missing);
}

/// Run figures of some stone; the numbers mean nothing.
fn run_figures() -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 80.0,
            fire_index: 1.0,
            scintillation_pct: 50.0,
            windowing_pct: 5.0,
            extinction_pct: 5.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: false,
            measured: true,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: 30,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 70.0,
            windowing: 10.0,
            extinction: 10.0,
        },
        tilt_rating_range_deg: 30,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 40,
            tier_count: 8,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

#[test]
fn the_view_carries_the_heading_of_the_picked_trial() {
    let mut book = TrialBook::new();
    let run = book.push(held(&rbc(), TrialOrigin::PathCandidate), None);
    let other = book.push(held(&rbc(), TrialOrigin::Manual), None);
    let figures = RunFigures {
        path: run_figures(),
        base: run_figures(),
    };
    assert!(book.list.set_pattern(run, TrialPattern::Run(Box::new(figures))));
    let made = ("diamond".to_owned(), 3);
    let against = |book: &TrialBook, stamp_now: PatternStamp| {
        book.view(ViewInputs {
            current_key: "diamond",
            design_open: true,
            baseline_label: "",
            baseline_metrics: None,
            stamp_now,
            rescoring: false,
            pattern_measuring: false,
        })
        .against
    };
    for (picked, expected) in [
        (Some(run), "VS START"),
        (Some(other), "VS BASELINE"),
        (None, "VS BASELINE"),
    ] {
        book.select(picked);
        assert_eq!(against(&book, made.clone()), expected, "{picked:?}");
    }

    let key = book.list.get(other).expect("kept").material_key.clone();
    book.file_pattern(
        other,
        MeasuredPattern {
            trial: PatternFigures::default(),
            baseline: None,
        },
        made,
        key,
    );
    book.select(Some(other));
    assert_eq!(against(&book, ("diamond".to_owned(), 4)), "VS BASELINE");
}

#[test]
fn an_edit_undone_before_the_gate_opens_is_never_recorded() {
    let mut book = TrialBook::new();
    book.every_change = true;
    assert!(!book.wants_edit_trial(1, &[], true, 0));
    // The first edit is recorded and shuts the gate until 1_100 ms.
    assert!(book.wants_edit_trial(1, &[(1, false)], true, 100));
    // An edit made while the gate is shut is owed.
    assert!(!book.wants_edit_trial(1, &[(1, false), (2, false)], true, 200));
    assert_eq!(book.owed, Some(2));
    // An Undo before the gate opens cancels the debt: nothing is recorded.
    assert!(!book.wants_edit_trial(1, &[(1, false), (2, true)], true, 5_000));
    assert_eq!(book.owed, None);
    // An edit after the gate opened is recorded once ...
    assert!(book.wants_edit_trial(1, &[(1, false), (3, false)], true, 5_100));
    // ... and another within the next second is owed until the gate opens again.
    assert!(!book.wants_edit_trial(1, &[(1, false), (3, false), (4, false)], true, 5_200));
    assert_eq!(book.owed, Some(4));
    assert!(book.wants_edit_trial(1, &[(1, false), (3, false), (4, false)], true, 6_300));
    assert_eq!(book.owed, None);
    // The step that was recorded is not recorded again.
    assert!(!book.wants_edit_trial(1, &[(1, false), (3, false), (4, false)], true, 9_000));
}

#[test]
fn a_rescored_trial_files_its_figures_under_the_key_it_was_scored_in() {
    let design = rbc();
    let mut book = TrialBook::new();
    let number = book.push(held(&design, TrialOrigin::Manual), None);
    let metrics = figures(50.0, 5.0);
    book.file_rescored(number, Some(metrics), "quartz");
    let trial = book.list.get(number).expect("the trial is kept");
    assert_eq!(trial.metrics, Some(metrics));
    assert_eq!(trial.material_key, "quartz");

    // A trial that gives no stone is marked, so no re-score is offered again.
    book.file_rescored(number, None, "quartz");
    let trial = book.list.get(number).expect("the trial is kept");
    assert!(trial.metrics.is_none());
    assert!(book.no_stone.contains(&number));
    assert!(!book.wants_rescore(trial, "quartz"));
}

#[test]
fn clearing_for_a_new_design_empties_the_book() {
    let design = rbc();
    let mut book = TrialBook::new();
    book.every_change = true;
    assert!(!book.wants_edit_trial(1, &[], true, 0));
    let mut first = held(&design, TrialOrigin::Manual);
    first.awaiting = Some(4);
    let number = book.push(first, None);
    book.select(Some(number));
    book.no_stone.insert(99);
    book.measured
        .insert(number, (("diamond".to_owned(), 1), String::new()));
    book.push(held(&design, TrialOrigin::BeforeOptimize), None);
    book.wants_edit_trial(1, &[(1, false)], true, 10);

    book.clear_for_new_design();
    assert!(book.list.is_empty());
    assert_eq!(book.selected, None);
    assert_eq!(book.pending, [] as [(u32, u64); 0]);
    assert!(book.no_stone.is_empty());
    assert!(book.measured.is_empty());
    assert_eq!(book.owed, None);
    // The watch learns the new design's history again.
    assert!(!book.wants_edit_trial(2, &[(1, false)], true, 20));
}

/// The stone's preview ends when the design changed under it (the edit's own
/// replan puts the real design back) or the view left the screen (the caller puts it back), and
/// stands otherwise. It fails when a moved design keeps the preview or asks for a second replan.
#[test]
fn a_preview_ends_when_the_design_moves_or_the_view_leaves() {
    let mark = PreviewMark {
        epoch: 1,
        generation: 7,
    };
    let end = |now: Option<(u64, Option<u64>)>, showing: bool| {
        let mut book = TrialBook::new();
        book.select(Some(3));
        let mut preview = Some(mark);
        let restore = book.end_stale_preview(&mut preview, now, showing);
        (restore, preview, book.selected)
    };
    assert_eq!(end(Some((1, Some(7))), true), (false, Some(mark), Some(3)));
    assert_eq!(end(None, true), (false, Some(mark), Some(3)));
    assert_eq!(end(Some((1, Some(7))), false), (true, None, None));
    assert_eq!(end(Some((1, Some(8))), true), (false, None, None));
    assert_eq!(end(Some((2, Some(7))), false), (false, None, None));
    assert_eq!(end(Some((1, None)), true), (false, None, None));
}

/// The Baseline's figures count only for its own material, effects and optics;
/// its own orientation does not matter.
#[test]
fn the_baselines_figures_count_only_under_its_own_material() {
    let metrics = figures(50.0, 5.0);
    let scored = |key: &str| Some((key.to_owned(), Some(metrics)));
    assert_eq!(
        comparable_baseline(scored("A;caxis=1.00/2.00"), "A"),
        Some(metrics)
    );
    assert_eq!(comparable_baseline(scored("B"), "A"), None);
    assert_eq!(
        comparable_baseline(scored("A;optics=2"), "A;optics=1"),
        None
    );
    assert_eq!(comparable_baseline(None, "A"), None);
}

/// A failed trial is passed over under the key it failed under, until it is scored, removed or
/// the design changes.
#[test]
fn a_failed_trial_is_not_offered_again_under_the_same_key() {
    let unscored = || TrialDraft {
        design: fresh_design(),
        solved: None,
        metrics: None,
        material_key: "A".to_owned(),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::Manual,
    };
    let mut book = TrialBook::new();
    assert_eq!(book.list.push(unscored()), 1);
    let kept = book.list.get(1).cloned().expect("kept");
    assert!(book.file_failed(1, "A"));
    assert!(!book.needs_rescore("A"));
    assert!(book.needs_rescore("B"));

    assert!(!book.file_failed(9, "A"));
    assert_eq!(book.list.push(unscored()), 2);
    let second = book.list.get(2).expect("kept");
    assert!(book.wants_rescore(second, "A"));
    assert!(book.remove(2));

    book.file_rescored(1, Some(figures(50.0, 5.0)), "A");
    book.list.set_metrics(1, None, "A");
    assert!(book.needs_rescore("A"));

    assert!(book.file_failed(1, "A"));
    assert!(!book.wants_rescore(&kept, "A"));
    assert!(book.remove(1));
    assert!(book.wants_rescore(&kept, "A"));

    let mut fresh = TrialBook::new();
    assert_eq!(fresh.list.push(unscored()), 1);
    assert!(fresh.file_failed(1, "A"));
    fresh.clear_for_new_design();
    assert_eq!(fresh.list.push(unscored()), 1);
    assert!(fresh.needs_rescore("A"));
}

#[test]
fn removing_a_trial_drops_what_waited_for_it() {
    let design = rbc();
    let mut book = TrialBook::new();
    let mut first = held(&design, TrialOrigin::Manual);
    first.awaiting = Some(5);
    let number = book.push(first, None);
    book.select(Some(number));
    book.no_stone.insert(number);
    book.measured
        .insert(number, (("diamond".to_owned(), 1), String::new()));

    assert!(book.remove(number));
    assert!(!book.remove(number));
    assert!(book.list.is_empty());
    assert_eq!(book.selected, None);
    assert_eq!(book.pending, [] as [(u32, u64); 0]);
    assert!(book.no_stone.is_empty());
    assert!(book.measured.is_empty());
}
