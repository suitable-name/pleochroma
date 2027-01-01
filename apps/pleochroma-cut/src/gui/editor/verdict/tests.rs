//! Tests of the verdict glue: the popover rows, the guards in front of a Fix and the worker.
//!
//! The verdict and its fixes are tested in `pleochroma_editor::verdict`.

use super::{
    DEBOUNCE, FIX_RUNNING, HiddenBanner, NoticeChange, OUT_OF_DATE, REQUEST_DEBOUNCE, SLOT, Slot,
    advance_baseline, failure_text, first_problem, hidden_after, key_of, mark_stale,
    notice_change, open_design_key, pending_fix,
    present::{ReasonRow, rows_of},
    solve_is_landing,
    work::{current_inputs, forget_inputs, remember_inputs},
};
use crate::SolverState;
use pleochroma::cast::f64_to_f32;
use slint::TimerMode;

mod questions;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierFrosting};
use pleochroma_editor::{
    ri_range::SMALL_TILT_DEG,
    verdict::{
        FixAction, Level, Reason, ReasonKind, SolveFacts, TiltWindowing, VanishEntry,
        VanishSnapshot, Verdict, VerdictInputs, WINDOWING_CHECK_READS_TILT, evaluate,
    },
};

/// The worker's `compute` for one verdict, with a color-preset memo of its own.
fn compute(
    design: &Design,
    solved: Option<&[pleochroma::geometry::meet_solver::SolvedTier]>,
    n_d: f64,
    custom: Option<&[pleochroma::optics::materials::GemMaterial]>,
) -> VerdictInputs {
    let presets = pleochroma_cut_core::crystal_axis::ColorPresetMemo::default();
    super::work::compute(design, solved, n_d, custom, &presets)
}

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn reason(
    level: Level,
    tier: Option<usize>,
    fix: Option<FixAction>,
    confirm: Option<&str>,
) -> Reason {
    Reason {
        kind: ReasonKind::OffGear,
        level,
        text: "A tier has a problem.".to_string(),
        tier,
        fix,
        confirm: confirm.map(str::to_string),
    }
}

fn verdict_of(reasons: Vec<Reason>) -> Verdict {
    Verdict {
        level: Level::Check,
        headline: "Check things.".to_string(),
        reasons,
    }
}

/// Puts `verdict` into the slot as the one on screen for `design`.
fn show(verdict: Verdict, design: &Design, current: bool) {
    SLOT.with_mut(|slot| {
        *slot = Slot {
            serial: 1,
            verdict: Some(verdict),
            tiers: design.tiers.clone(),
            n_d: 1.76,
            current,
            busy: false,
            ..Slot::default()
        };
    });
}

/// A reason of `kind` at `level`.
fn kind_reason(kind: ReasonKind, level: Level) -> Reason {
    Reason {
        kind,
        ..reason(level, None, None, None)
    }
}

#[test]
fn the_banner_words_the_first_reason_when_it_is_a_problem() {
    let dark = verdict_of(vec![
        kind_reason(ReasonKind::OpticalExtinction, Level::Problem),
        kind_reason(ReasonKind::OffGear, Level::Check),
    ]);
    assert_eq!(first_problem(&dark), Some(ReasonKind::OpticalExtinction));
    let check = verdict_of(vec![kind_reason(ReasonKind::OffGear, Level::Check)]);
    assert_eq!(first_problem(&check), None);
    assert_eq!(first_problem(&verdict_of(Vec::new())), None);
}

#[test]
fn a_hidden_banner_stays_away_for_the_same_problem_and_returns_for_another() {
    let dark = HiddenBanner::Kind(ReasonKind::OpticalExtinction);
    // The same Problem after an edit (67 % of the light lost became 64 %).
    assert_eq!(
        hidden_after(dark, Some(ReasonKind::OpticalExtinction)),
        dark
    );
    // Another Problem in front, or none: the banner may show again.
    assert_eq!(
        hidden_after(dark, Some(ReasonKind::NotClosed)),
        HiddenBanner::Nothing
    );
    assert_eq!(hidden_after(dark, None), HiddenBanner::Nothing);
    // Hidden before the verdict landed: its first Problem is the one that was hidden.
    assert_eq!(
        hidden_after(HiddenBanner::Next, Some(ReasonKind::DoesNotSolve)),
        HiddenBanner::Kind(ReasonKind::DoesNotSolve)
    );
    assert_eq!(
        hidden_after(HiddenBanner::Next, None),
        HiddenBanner::Nothing
    );
    assert_eq!(
        hidden_after(HiddenBanner::Nothing, Some(ReasonKind::NotClosed)),
        HiddenBanner::Nothing
    );
}

#[test]
fn rows_carry_the_level_the_tier_and_the_fix_words() {
    let verdict = verdict_of(vec![
        reason(
            Level::Problem,
            Some(3),
            Some(FixAction::SnapToTeeth { tier: 3 }),
            None,
        ),
        reason(Level::Check, None, None, None),
    ]);
    let rows = rows_of(&verdict);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0],
        ReasonRow {
            level: 2,
            text: "A tier has a problem.".to_string(),
            tier: 3,
            fix_label: FixAction::SnapToTeeth { tier: 3 }.label().to_string(),
            fix_hint: FixAction::SnapToTeeth { tier: 3 }.hint(),
        }
    );
    // A reason about the whole stone selects nothing and has no button.
    assert_eq!(rows[1].level, 1);
    assert_eq!(rows[1].tier, -1);
    assert_eq!(rows[1].fix_label, "");
    assert_eq!(rows[1].fix_hint, "");
}

#[test]
fn the_editor_status_line_explains_a_failed_solve_only() {
    assert_eq!(
        failure_text(SolverState::Failed, "  P2 never meets anything.  ").as_deref(),
        Some("P2 never meets anything.")
    );
    // The "Not solved" marker an edit leaves is not a reason.
    assert_eq!(
        failure_text(SolverState::Stale, "Not solved -- click Solve"),
        None
    );
}

#[test]
fn only_a_failed_solve_gives_its_sentence() {
    assert_eq!(
        failure_text(SolverState::Failed, " Tier P2 misses. ").as_deref(),
        Some("Tier P2 misses.")
    );
    for (state, text) in [
        (SolverState::Failed, ""),
        (SolverState::Failed, "  "),
        (SolverState::Solved, "Tier P2 misses."),
        (SolverState::Solving, "Tier P2 misses."),
        (SolverState::Stale, "Tier P2 misses."),
    ] {
        assert_eq!(failure_text(state, text), None, "{state:?} {text:?}");
    }
}

#[test]
fn a_current_verdict_hands_over_its_fix_and_its_question() {
    let design = brilliant();
    show(
        verdict_of(vec![
            reason(
                Level::Check,
                Some(1),
                Some(FixAction::RemoveVanished { tier: 1 }),
                Some("Remove it?"),
            ),
            reason(
                Level::Check,
                Some(2),
                Some(FixAction::SnapToTeeth { tier: 2 }),
                None,
            ),
        ]),
        &design,
        true,
    );
    assert_eq!(
        pending_fix(0, &design.tiers),
        Ok((
            FixAction::RemoveVanished { tier: 1 },
            Some("Remove it?".to_string())
        ))
    );
    assert_eq!(
        pending_fix(1, &design.tiers),
        Ok((FixAction::SnapToTeeth { tier: 2 }, None))
    );
}

#[test]
fn a_fix_waits_for_a_verdict_that_describes_the_design() {
    let design = brilliant();
    let verdict = verdict_of(vec![reason(
        Level::Check,
        Some(1),
        Some(FixAction::SnapToTeeth { tier: 1 }),
        None,
    )]);

    // An edit since the verdict landed.
    show(verdict.clone(), &design, false);
    assert_eq!(pending_fix(0, &design.tiers), Err(OUT_OF_DATE.to_string()));

    // The verdict says current, but the design in front of it is another one.
    show(verdict.clone(), &design, true);
    let mut edited = design.clone();
    edited.tiers.pop();
    assert_eq!(pending_fix(0, &edited.tiers), Err(OUT_OF_DATE.to_string()));

    // An angle that was applied by the press itself, ahead of looking up the fix.
    show(verdict.clone(), &design, true);
    let mut edited = design.clone();
    edited.tiers[5].angle_deg = -42.0;
    assert_eq!(
        pending_fix(0, &edited.tiers),
        Err("The design changed since this was checked. The verdict updates when the solve \
             finishes."
            .to_string())
    );

    // A second fix while one is running.
    show(verdict, &design, true);
    SLOT.with_mut(|slot| slot.busy = true);
    assert_eq!(pending_fix(0, &design.tiers), Err(FIX_RUNNING.to_string()));
}

#[test]
fn a_reason_without_a_tool_or_out_of_range_has_no_fix() {
    let design = brilliant();
    show(
        verdict_of(vec![reason(Level::Check, Some(1), None, None)]),
        &design,
        true,
    );
    assert!(pending_fix(0, &design.tiers).is_err());
    assert!(pending_fix(7, &design.tiers).is_err());
}

#[test]
fn the_worker_job_checks_geometry_and_measures_only_with_a_material() {
    let mut design = brilliant();
    let solved = design.solve().expect("every tier is pinned");

    // No custom list handed over: geometry only.
    let inputs = compute(&design, Some(&solved), 1.76, None);
    assert_eq!(inputs.solve, SolveFacts::Closed);
    assert!(inputs.optics.is_none());

    // A custom list, but the design names no material: still nothing to measure.
    let inputs = compute(&design, Some(&solved), 1.76, Some(&[]));
    assert!(inputs.optics.is_none());

    // A named preset: the three figures are in range.
    design.material.name = Some("Sapphire".to_string());
    let inputs = compute(&design, Some(&solved), 1.76, Some(&[]));
    let column = inputs.optics.expect("a named material is measured");
    for value in [
        column.windowing_pct,
        column.brilliance_pct,
        column.extinction_pct,
    ] {
        assert!((0.0..=100.0).contains(&value), "{value}");
    }
}

#[test]
fn the_verdict_measures_the_frosted_stone_and_a_polished_one_as_before() {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let polished = compute(&design, Some(&solved), 1.76, Some(&[]))
        .optics
        .expect("a named material is measured");

    // The figures are those of the flat polished stone, as `measure_column` gives them.
    // The material is the design's own, rated on the stone's planes (`StoneMaterial::rated`).
    let planes = design.planes_from_solved(&solved);
    let direct = pleochroma_editor::retarget::metrics::measure_column(
        &planes,
        &pleochroma_editor::material_lookup::design_stone_material(&design, &[])
            .expect("Sapphire is a built-in")
            .rated(
                &design,
                &pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved(
                    &design, &solved,
                ),
            ),
    );
    assert_eq!(
        Some(polished),
        direct,
        "a polished design reads as it always did"
    );

    for index in 0..design.tiers.len() {
        design
            .apply_edit(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier exists");
    }
    let frosted = compute(&design, Some(&solved), 1.76, Some(&[]))
        .optics
        .expect("a named material is measured");
    assert_ne!(frosted, polished, "frosted facets scatter the light");
    let again = compute(&design, Some(&solved), 1.76, Some(&[]))
        .optics
        .expect("a named material is measured");
    assert_eq!(frosted, again, "the frosted figures repeat exactly");
}

/// The verdict measures the finished stone, concave tools included. The
/// concave fixture and the same design with its concave tiers cleared have the same planes, so a
/// measurement that leaves the tools out reads the same figures for both.
///
/// The difference is non-zero by construction: the fixture's planes resolve to concave tools
/// and the cleared design's do not, and the cleared design's column is exactly the planes-only
/// column of the editor, so only the tools can separate the two.
#[test]
fn the_verdict_measures_a_concave_stone_with_its_tools() {
    let mut concave = Design::concave_fixture();
    concave.material.name = Some("Sapphire".to_string());
    let mut flat = concave.clone();
    flat.concave_tiers.clear();
    let optics_of = |design: &Design| {
        let solved = design.solve().expect("the fixture solves");
        compute(design, Some(&solved), 1.76, Some(&[])).optics
    };
    let with_tools = optics_of(&concave).expect("the concave stone is measured");
    let without = optics_of(&flat).expect("the flat stone is measured");

    let planes_of =
        |design: &Design| design.planes_from_solved(&design.solve().expect("the fixture solves"));
    assert_ne!(concave.tools_for_scoring(&planes_of(&concave)).len(), 0);
    assert_eq!(flat.tools_for_scoring(&planes_of(&flat)).len(), 0);
    let flat_planes = planes_of(&flat);
    let flat_solved = flat.solve().expect("the fixture solves");
    let gem = pleochroma_editor::material_lookup::design_stone_material(&flat, &[])
        .expect("Sapphire is a built-in")
        .rated(
            &flat,
            &pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved(&flat, &flat_solved),
        );
    assert_eq!(
        Some(without),
        pleochroma_editor::retarget::metrics::measure_column(&flat_planes, &gem),
        "the flat stone reads as its planes alone"
    );
    assert_ne!(
        with_tools, without,
        "the groove and the dimple change the light"
    );
}

/// A named material the catalog does not hold gets no figures, and no other material is
/// measured in its place.
#[test]
fn a_material_the_catalog_refuses_gets_a_verdict_input_without_optics() {
    let mut design = brilliant();
    design.material.name = Some("No Such Gem".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let inputs = compute(&design, Some(&solved), 1.76, Some(&[]));
    assert_eq!(inputs.solve, SolveFacts::Closed);
    assert!(inputs.optics.is_none());
}

#[test]
fn a_design_that_did_not_solve_gets_a_verdict_input_without_optics() {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_string());
    let inputs = compute(&design, None, 1.76, Some(&[]));
    assert!(matches!(inputs.solve, SolveFacts::DoesNotSolve(_)));
    assert!(inputs.optics.is_none());
}

#[test]
fn a_short_mast_list_gets_a_verdict_input_without_optics() {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let short = &solved[..solved.len() - 1];
    let inputs = compute(&design, Some(short), 1.76, Some(&[]));
    assert!(inputs.optics.is_none());
}

fn vanished_snapshot(vanished: usize) -> VanishSnapshot {
    VanishSnapshot {
        tiers: vec![VanishEntry {
            id: pleochroma_cut_core::TierId(7),
            index: 3,
            label: "P2".to_string(),
            vanished,
            total: 4,
        }],
        present: std::collections::BTreeSet::from([pleochroma_cut_core::TierId(7)]),
    }
}

#[test]
fn the_first_verdict_of_a_document_only_sets_the_baseline() {
    let mut baseline = None;
    let notice = advance_baseline(&mut baseline, vanished_snapshot(4), false);
    assert_eq!(notice, None);
    assert_eq!(baseline, Some(vanished_snapshot(4)));
}

#[test]
fn more_vanished_facets_raise_the_notice_and_move_the_baseline() {
    let mut baseline = Some(vanished_snapshot(0));
    let notice = advance_baseline(&mut baseline, vanished_snapshot(4), false)
        .expect("facets vanished that did not before");
    assert_eq!(notice.text, "This cut away P2: all 4 of its facets.");
    assert_eq!(notice.select_tier, 3);
    assert_eq!(baseline, Some(vanished_snapshot(4)));
    // Undo: fewer vanish, no notice, the baseline follows.
    assert_eq!(
        advance_baseline(&mut baseline, vanished_snapshot(0), false),
        None
    );
    assert_eq!(baseline, Some(vanished_snapshot(0)));
}

#[test]
fn the_baseline_is_frozen_while_a_handle_drag_runs() {
    let mut baseline = Some(vanished_snapshot(0));
    assert_eq!(
        advance_baseline(&mut baseline, vanished_snapshot(4), true),
        None
    );
    assert_eq!(
        baseline,
        Some(vanished_snapshot(0)),
        "frozen during the drag"
    );
    // The verdict after the drag compares against the frozen baseline: one notice.
    assert!(advance_baseline(&mut baseline, vanished_snapshot(4), false).is_some());
    assert_eq!(
        advance_baseline(&mut baseline, vanished_snapshot(4), false),
        None,
        "the same set does not raise it twice"
    );
}

#[test]
fn the_first_verdict_of_a_document_hides_the_notice_and_takes_its_generation() {
    let mut baseline = None;
    let mut counted_at = 0;
    let change = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(4),
        3,
        false,
    );
    assert_eq!(change, NoticeChange::Hide);
    assert_eq!(baseline, Some(vanished_snapshot(4)));
    assert_eq!(counted_at, 3);
}

#[test]
fn a_verdict_that_repeats_the_one_before_leaves_the_notice_alone() {
    let mut baseline = Some(vanished_snapshot(0));
    let mut counted_at = 7;
    // The verdict of the edit: the next generation, more facets gone.
    let raised = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(4),
        8,
        false,
    );
    assert!(
        matches!(&raised, NoticeChange::Raise(notice) if notice.select_tier == 3),
        "{raised:?}"
    );
    assert_eq!(counted_at, 8, "the generation moves with the baseline");
    // The frame of the picture lands after that verdict and asks again: the same design, the
    // same facets gone. The notice stays as it is, shown or closed.
    let repeated = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(4),
        8,
        false,
    );
    assert_eq!(repeated, NoticeChange::Keep);
    assert_eq!(baseline, Some(vanished_snapshot(4)));
}

#[test]
fn the_same_facets_after_another_edit_hide_the_notice() {
    // An edit that leaves the count as it was is still another design: a notice that stayed
    // would speak of an edit that is no longer the last one.
    let mut baseline = Some(vanished_snapshot(4));
    let mut counted_at = 8;
    let change = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(4),
        9,
        false,
    );
    assert_eq!(change, NoticeChange::Hide);
    assert_eq!(counted_at, 9);
}

#[test]
fn a_verdict_during_a_drag_hides_the_notice_and_moves_nothing() {
    let mut baseline = Some(vanished_snapshot(0));
    let mut counted_at = 7;
    let during = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(4),
        8,
        true,
    );
    assert_eq!(during, NoticeChange::Hide);
    // A verdict that repeats the baseline hides it too while the drag runs.
    let repeated = notice_change(
        &mut baseline,
        &mut counted_at,
        vanished_snapshot(0),
        7,
        true,
    );
    assert_eq!(repeated, NoticeChange::Hide);
    assert_eq!(
        baseline,
        Some(vanished_snapshot(0)),
        "frozen during the drag"
    );
    assert_eq!(counted_at, 7, "and its generation with it");
}

/// The inputs of a solved Sapphire brilliant, measured.
fn measured_inputs() -> VerdictInputs {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_string());
    let solved = design.solve().expect("every tier is pinned");
    compute(&design, Some(&solved), 1.76, Some(&[]))
}

#[test]
fn the_tilt_reading_moves_the_check_only_when_it_is_read() {
    let inputs = measured_inputs();
    assert!(inputs.optics.is_some(), "a named material is measured");
    let plain = evaluate(&inputs);
    if WINDOWING_CHECK_READS_TILT {
        let steep = inputs
            
            .with_small_tilt_windowing(Some(TiltWindowing {
                tilt_deg: SMALL_TILT_DEG,
                pct: 45.0,
            }));
        assert_ne!(evaluate(&steep), plain);
    } else {
        for tilt in [0.0, 14.0, 45.0] {
            let with_tilt = inputs
                .clone()
                .with_small_tilt_windowing(Some(TiltWindowing {
                    tilt_deg: SMALL_TILT_DEG,
                    pct: f64_to_f32(tilt),
                }));
            assert_eq!(
                evaluate(&with_tilt),
                plain,
                "a tilt of {tilt} % moves nothing"
            );
        }
    }
}

#[test]
fn the_range_lands_on_the_verdict_it_belongs_to_and_on_no_other() {
    let inputs = measured_inputs();
    forget_inputs();
    let design = brilliant();
    show(verdict_of(Vec::new()), &design, true);
    // Request 1 is the verdict on screen (`show` set the slot's serial to 1).
    remember_inputs(1, &inputs);
    assert_eq!(current_inputs(), Some(inputs.clone()));

    // A newer request, or an edit, makes the remembered inputs foreign.
    remember_inputs(2, &inputs);
    assert!(current_inputs().is_none(), "another request's inputs");
    remember_inputs(1, &inputs);
    show(verdict_of(Vec::new()), &design, false);
    assert!(current_inputs().is_none(), "an out-of-date verdict");
}

/// A worker that finishes after a newer request's inputs were remembered
/// does not replace them, so the newer sensing and tilt stay available.
#[test]
fn an_obsolete_worker_does_not_replace_the_remembered_inputs() {
    let newer = measured_inputs().with_small_tilt_windowing(Some(TiltWindowing {
        tilt_deg: SMALL_TILT_DEG,
        pct: 33.0,
    }));
    let older = measured_inputs();
    assert_ne!(newer, older);
    forget_inputs();
    let design = brilliant();
    show(verdict_of(Vec::new()), &design, true);
    SLOT.with_mut(|slot| slot.serial = 9);
    remember_inputs(9, &newer);
    // The worker of request 8 reports late.
    remember_inputs(8, &older);
    assert_eq!(current_inputs(), Some(newer), "the newer inputs survive");
}
