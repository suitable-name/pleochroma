//! Tests of the verdict glue: the popover rows, the guards in front of a Fix and the worker.
//!
//! The verdict and its fixes are tested in `pleochroma_editor::verdict`.

use super::{
    FIX_RUNNING, HiddenBanner, NoticeChange, OUT_OF_DATE, SLOT, Slot, advance_baseline,
    failure_text, first_problem, hidden_after, notice_change, pending_fix,
    present::{ReasonRow, rows_of},
    work::{compute, current_inputs, remember_inputs},
};
use pleochroma::optics::LightingPreset;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierFrosting};
use pleochroma_editor::verdict::{
    FixAction, Level, Reason, ReasonKind, SolveFacts, VanishEntry, VanishSnapshot, Verdict,
    VerdictInputs, WINDOWING_CHECK_READS_TILT, evaluate,
};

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
    SLOT.with(|cell| {
        *cell.borrow_mut() = Slot {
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
            fix_hint: FixAction::SnapToTeeth { tier: 3 }.hint().to_string(),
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
        failure_text("failed", "  P2 never meets anything.  ").as_deref(),
        Some("P2 never meets anything.")
    );
    assert_eq!(failure_text("failed", "   "), None);
    // The "Not solved" marker an edit leaves is not a reason.
    assert_eq!(failure_text("stale", "Not solved -- click Solve"), None);
    assert_eq!(failure_text("solved", "Closed solid"), None);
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

    // A second fix while one is running.
    show(verdict, &design, true);
    SLOT.with(|cell| cell.borrow_mut().busy = true);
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
    let lighting = LightingPreset::RingLights;

    // No custom list handed over: geometry only.
    let inputs = compute(&design, Some(&solved), 1.76, lighting, None);
    assert_eq!(inputs.solve, SolveFacts::Closed);
    assert!(inputs.optics.is_none());

    // A custom list, but the design names no material: still nothing to measure.
    let inputs = compute(&design, Some(&solved), 1.76, lighting, Some(&[]));
    assert!(inputs.optics.is_none());

    // A named preset: the three figures are in range.
    design.material.name = Some("Sapphire".to_string());
    let inputs = compute(&design, Some(&solved), 1.76, lighting, Some(&[]));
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
    let lighting = LightingPreset::RingLights;
    let polished = compute(&design, Some(&solved), 1.76, lighting, Some(&[]))
        .optics
        .expect("a named material is measured");

    // The figures are those of the flat polished stone, as `measure_column` gives them.
    let direct = pleochroma_editor::retarget::metrics::measure_column(
        &design.planes_from_solved(&solved),
        &pleochroma_editor::material_lookup::resolved_gem_material_for_design(
            &design.material,
            &pleochroma_editor::material_lookup::EditorMaterialLookup::new(&[]),
            &design.render_effects,
        ),
        lighting,
    );
    assert_eq!(polished, direct, "a polished design reads as it always did");

    for index in 0..design.tiers.len() {
        design
            .apply_edit(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier exists");
    }
    let frosted = compute(&design, Some(&solved), 1.76, lighting, Some(&[]))
        .optics
        .expect("a named material is measured");
    assert_ne!(frosted, polished, "frosted facets scatter the light");
    let again = compute(&design, Some(&solved), 1.76, lighting, Some(&[]))
        .optics
        .expect("a named material is measured");
    assert_eq!(frosted, again, "the frosted figures repeat exactly");
}

#[test]
fn a_design_that_did_not_solve_gets_a_verdict_input_without_optics() {
    let mut design = brilliant();
    design.material.name = Some("Sapphire".to_string());
    let inputs = compute(&design, None, 1.76, LightingPreset::RingLights, Some(&[]));
    assert!(matches!(inputs.solve, SolveFacts::DoesNotSolve(_)));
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
    // A verdict that repeats the baseline hides it too while the drag runs, as it always did.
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
    compute(
        &design,
        Some(&solved),
        1.76,
        LightingPreset::RingLights,
        Some(&[]),
    )
}

#[test]
fn the_tilt_reading_changes_nothing_while_the_check_ignores_the_tilt() {
    let inputs = measured_inputs();
    assert!(inputs.optics.is_some(), "a named material is measured");
    let plain = evaluate(&inputs);
    if !WINDOWING_CHECK_READS_TILT {
        for tilt in [0.0, 14.0, 45.0] {
            let with_tilt = inputs.clone().with_small_tilt_windowing(Some(tilt));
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
