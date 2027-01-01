mod keys;
mod notes;
mod pattern;
mod present;
mod restore;
mod texts;
mod watch;

use super::*;
use crate::{
    live_deltas::DeltaTone,
    metric_deltas::test_support::standard_shares,
    sweep::test_support::{PAVILION_MAIN, figures, rbc},
    test_support::{tier, tier_with_indices},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    PickedFacet, PreformSpec, ScheduleMeta, SurfaceFinish, SurfaceGrade, TierFrosting,
    TierMeetPick, TierSurface, TierTarget,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};

fn draft(design: &Design, metrics: Option<RowMetrics>, epoch: u64) -> TrialDraft {
    TrialDraft {
        design: design.clone(),
        solved: None,
        metrics,
        material_key: "diamond".to_owned(),
        design_epoch: epoch,
        label: "label".to_owned(),
        origin: TrialOrigin::Manual,
    }
}

fn draft_in(design: &Design, metrics: Option<RowMetrics>, material_key: &str) -> TrialDraft {
    TrialDraft {
        material_key: material_key.to_owned(),
        ..draft(design, metrics, 1)
    }
}

fn nudged(design: &Design, tiers: &[usize], by: f64) -> Design {
    let mut moved = design.clone();
    for &tier in tiers {
        let angle = moved.tiers[tier].angle_deg;
        moved.tiers[tier].angle_deg = angle + by.copysign(angle);
    }
    moved
}

#[test]
fn numbers_increase_and_are_never_reused() {
    let design = rbc();
    let mut list = TrialList::new();
    assert!(list.is_empty());
    assert_eq!(list.push(draft(&design, None, 1)), 1);
    assert_eq!(list.push(draft(&design, None, 1)), 2);
    assert!(list.remove(2));
    assert!(!list.remove(2));
    assert_eq!(list.push(draft(&design, None, 1)), 3);
    assert_eq!(list.len(), 2);
    assert!(list.get(2).is_none());
    assert_eq!(list.get(3).map(|trial| trial.number), Some(3));
    list.clear();
    assert!(list.is_empty());
}

#[test]
fn the_cap_drops_the_oldest_unstarred_and_keeps_starred() {
    let design = rbc();
    let mut list = TrialList::new();
    for _ in 0..MAX_TRIALS {
        list.push(draft(&design, None, 1));
    }
    assert_eq!(list.toggle_star(1), Some(true));
    let newest = list.push(draft(&design, None, 1));
    assert_eq!(list.len(), MAX_TRIALS);
    assert!(list.get(1).is_some(), "the starred trial 1 stays");
    assert!(list.get(2).is_none(), "the oldest unstarred trial drops");
    assert!(list.get(newest).is_some());
    assert_eq!(list.toggle_star(1), Some(false));
    assert_eq!(list.toggle_star(999), None);
}

#[test]
fn a_new_trial_is_kept_when_every_kept_trial_is_starred() {
    let design = rbc();
    let mut list = TrialList::new();
    for _ in 0..MAX_TRIALS {
        list.push(draft(&design, None, 1));
    }
    let numbers: Vec<u32> = list.iter().map(|trial| trial.number).collect();
    for number in numbers {
        assert_eq!(list.toggle_star(number), Some(true));
    }
    let newest = list.push(draft(&design, None, 1));
    assert_eq!(list.len(), MAX_TRIALS);
    assert!(list.get(newest).is_some(), "the new trial is kept");
    assert!(list.get(1).is_none(), "the oldest starred trial drops");
    assert!(list.get(2).is_some(), "the others stay");
}

#[test]
fn notes_are_kept() {
    let design = rbc();
    let mut list = TrialList::new();
    let number = list.push(draft(&design, None, 1));
    assert!(list.set_note(number, "wider table"));
    assert!(!list.set_note(99, "nothing"));
    assert_eq!(
        list.get(number).map(|t| t.note.as_str()),
        Some("wider table")
    );
}

#[test]
fn labels_for_no_one_and_four_changes() {
    let design = rbc();
    assert_eq!(trial_label(&design, &design), "No angle change");

    let one = nudged(&design, &[PAVILION_MAIN], 0.25);
    let label = trial_label(&design, &one);
    assert!(label.contains("41.00 \u{2192} 41.25"), "{label}");
    assert!(!label.contains(','), "{label}");

    let four = nudged(&design, &[2, 3, PAVILION_MAIN, 6], 0.25);
    let label = trial_label(&design, &four);
    assert!(label.ends_with(" and 1 more"), "{label}");
    assert_eq!(label.matches('\u{2192}').count(), 3, "{label}");
}

fn named_flat_design(names: &[&str]) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        names
            .iter()
            .map(|name| tier(name, 35.0, MeetConstraint::ScaleReference(0.5)))
            .collect(),
    );
    design.ensure_tier_ids();
    design
}

fn named_concave_design() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers[0].name = "Groove".to_owned();
    design.concave_tiers[1].name = "Flute".to_owned();
    design.ensure_tier_ids();
    design
}

fn add_label_test_relation(design: &mut Design, index: usize) {
    let Ok(relation) = design.parse_relation("C1 + 6.5") else {
        panic!("the fixture has a C1 tier");
    };
    design
        .tier_relations
        .insert(design.tier_ids[index], relation);
}

fn add_label_test_meet_pick(design: &mut Design, index: usize) {
    let facets = [0, 2, 3].map(|i| PickedFacet {
        tier: design.tier_ids[i],
        index: 0.0,
    });
    design
        .tier_meet_picks
        .insert(design.tier_ids[index], TierMeetPick { facets });
}

#[test]
fn labels_each_flat_detail_only_change() {
    type DetailEdit = (&'static str, fn(&mut Design, usize));
    let edits: &[DetailEdit] = &[
        ("meets", |d, i| {
            d.tiers[i].constraint = MeetConstraint::MeetExisting;
        }),
        ("imported meet", |d, i| {
            d.tiers[i].imported_meet = Some(MeetConstraint::MeetExisting);
        }),
        ("name", |d, i| d.tiers[i].name.push('a')),
        ("note", |d, i| {
            d.tier_notes.insert(i, "Check the corner".to_owned());
        }),
        ("original notes", |d, i| {
            d.tiers[i].original_notes = Some("Cut to TCP".to_owned());
        }),
        ("detached facets", |d, i| d.tiers[i].detached.push(24.0)),
        ("cheater", |d, i| {
            d.cheater_offsets_deg.insert(i, 0.5);
        }),
        ("frosting", |d, i| {
            d.tier_frosting.insert(d.tier_ids[i], TierFrosting::Tier);
        }),
        ("target", |d, i| {
            d.tier_targets
                .insert(d.tier_ids[i], TierTarget::DepthMm(1.0));
        }),
        ("relation", add_label_test_relation),
        ("surface finish", |d, i| {
            let surface = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Prepolish));
            d.tier_surfaces.insert(d.tier_ids[i], surface);
        }),
        ("meet point", add_label_test_meet_pick),
    ];
    let before = named_flat_design(&["C1", "C2", "C3", "C4", "C5"]);
    for &(detail, edit) in edits {
        let mut after = before.clone();
        edit(&mut after, 1);
        let expected = if detail == "name" {
            "C2a changed"
        } else {
            "C2 changed"
        };
        assert_eq!(trial_label(&before, &after), expected, "{detail}");
    }
}

#[test]
fn labels_flat_indices_and_keeps_angle_priority() {
    let before = named_flat_design(&["Main"]);
    let mut after = before.clone();
    after.tiers[0].indices.push(95.0);
    assert_eq!(trial_label(&before, &after), "Main indices");
    after.tiers[0].angle_deg = 36.0;
    assert_eq!(trial_label(&before, &after), "Main 35.00 \u{2192} 36.00");
}

#[test]
fn move_only_summary_uses_singular_for_one_tier() {
    assert_eq!(moved_label(1), "Moved 1 tier");
}

#[test]
fn labels_flat_id_moves_and_uses_the_moved_rows_own_angles() {
    let mut before = named_flat_design(&["Main", "Break", "Star"]);
    before.tiers[0].angle_deg = -35.0;
    before.tiers[1].angle_deg = -40.0;
    before.tiers[1].indices.push(95.0);
    let mut after = before.clone();
    after.tiers.swap(0, 1);
    after.tier_ids.swap(0, 1);
    assert_eq!(trial_label(&before, &after), "Moved 2 tiers");

    after.tiers[0].name = "Upper break".to_owned();
    after.tiers[0].angle_deg = -39.5;
    assert_eq!(
        trial_label(&before, &after),
        "Upper break 40.00 \u{2192} 39.50, Main moved"
    );
}

#[test]
fn an_inserted_tier_is_named_added_and_the_shifted_tiers_read_moved() {
    let before = rbc();
    let mut after = before.clone();
    after
        .apply_edit(Edit::AddTier {
            index: 3,
            tier: tier("Star", 30.0, MeetConstraint::ScaleReference(0.5)),
        })
        .expect("the tier inserts");
    // Pairing by tier id keeps the old tiers' identities, so no shifted angle is reported;
    // the five tiers stored after the new one changed row and read moved.
    assert_eq!(
        trial_label(&before, &after),
        "Star added, Upper Girdle moved, Girdle moved and 3 more"
    );
}

#[test]
fn a_removed_tier_is_named_removed() {
    let before = rbc();
    let mut after = before.clone();
    after
        .apply_edit(Edit::RemoveTier { index: 6 })
        .expect("the tier removes");
    let label = trial_label(&before, &after);
    // The culet is stored one row lower once Lower Girdle is gone, so it reads moved.
    assert_eq!(label, "Lower Girdle removed, Culet moved");
    assert!(!label.contains('\u{2192}'), "{label}");
}

#[test]
fn a_moved_tier_is_named_moved() {
    let before = rbc();
    let mut after = before.clone();
    after
        .apply_edit(Edit::MoveTier { from: 6, to: 5 })
        .expect("the tier moves");
    let label = trial_label(&before, &after);
    assert_eq!(label, "Moved 2 tiers");
    assert!(!label.contains('\u{2192}'), "{label}");
    assert!(!label.contains("added"), "{label}");
    assert!(!label.contains("removed"), "{label}");

    // A move beside an angle change names the moved tiers; the angle change wins for the
    // tier that also moved.
    after.tiers[5].angle_deg = -43.0;
    assert_eq!(
        trial_label(&before, &after),
        "Lower Girdle 42.50 \u{2192} 43.00, Pavilion Main moved"
    );
}

#[test]
fn labels_consecutive_deletions_in_comparison_order() {
    let before = named_flat_design(&["Shoulder", "Upper break", "Lower break", "Main"]);
    let mut after = before.clone();
    drop(after.tiers.drain(1..3));
    drop(after.tier_ids.drain(1..3));
    assert_eq!(
        trial_label(&before, &after),
        "Upper break removed, Lower break removed, Main moved"
    );
    assert_eq!(
        trial_label(&after, &before),
        "Upper break added, Lower break added, Main moved"
    );

    after.tiers.swap(0, 1);
    after.tier_ids.swap(0, 1);
    assert_eq!(
        trial_label(&before, &after),
        "Main moved, Shoulder moved, Upper break removed and 1 more"
    );
}

#[test]
fn labels_each_concave_content_change() {
    type ConcaveEdit = (&'static str, fn(&mut ConcaveTier));
    let edits: &[ConcaveEdit] = &[
        ("angle", |t| t.angle_deg += 1.0),
        ("indices", |t| t.indices.push(11.0)),
        ("name", |t| t.name.push_str(" 2")),
        ("instructions", |t| t.instructions.push('x')),
        ("tool", |t| t.tool = ConcaveTool::Cone),
        ("tool azimuth", |t| t.tool_azimuth_deg += 0.25),
        ("displacement", |t| t.displacement[1] += 0.01),
        ("tool diameter", |t| t.diameter_ratio += 0.05),
        ("tool angle", |t| t.tool_angle_deg = Some(60.0)),
        ("motion", |t| t.motion = ToolMotion::Reciprocating),
    ];
    let mut before = named_concave_design();
    before.concave_tiers[0].motion = ToolMotion::Plunge;
    before.concave_tiers[0].tool_angle_deg = None;
    for &(detail, edit) in edits {
        let mut after = before.clone();
        edit(&mut after.concave_tiers[0]);
        let expected = if detail == "name" {
            "Groove 2 changed"
        } else {
            "Groove changed"
        };
        assert_eq!(trial_label(&before, &after), expected, "{detail}");
    }
}

#[test]
fn labels_concave_id_moves_and_unpaired_tiers() {
    let before = named_concave_design();
    let mut after = before.clone();
    after.concave_tiers.swap(0, 1);
    after.concave_tier_ids.swap(0, 1);
    assert_eq!(trial_label(&before, &after), "Moved 2 tiers");

    after.concave_tiers[0].name = "Outer flute".to_owned();
    assert_eq!(
        trial_label(&before, &after),
        "Outer flute changed, Groove moved"
    );

    let mut fewer = before.clone();
    fewer.concave_tiers.truncate(1);
    fewer.concave_tier_ids.truncate(1);
    assert_eq!(trial_label(&before, &fewer), "Flute removed");
    assert_eq!(trial_label(&fewer, &before), "Flute added");
}

#[test]
fn labels_unnamed_concave_tiers_with_their_table_code() {
    let mut before = named_concave_design();
    before.concave_tiers[1].name = "  ".to_owned();
    let codes = before.tier_codes();
    let code = &codes.concave[1].code;
    assert_ne!(code, "");

    let mut after = before.clone();
    after.concave_tiers[1].instructions.push('x');
    assert_eq!(trial_label(&before, &after), format!("{code} changed"));

    after.concave_tiers.truncate(1);
    after.concave_tier_ids.truncate(1);
    assert_eq!(trial_label(&before, &after), format!("{code} removed"));
    assert_eq!(trial_label(&after, &before), format!("{code} added"));
}

#[test]
fn labels_mixed_families_at_and_past_the_display_limit() {
    let mut before = named_flat_design(&["Main", "Break"]);
    before.concave_tiers = named_concave_design().concave_tiers;
    before.ensure_tier_ids();
    let mut after = before.clone();
    after.tiers.swap(0, 1);
    after.tier_ids.swap(0, 1);
    after.tiers[0].original_notes = Some("Check the break".to_owned());
    after.concave_tiers[0].instructions.push('x');
    assert_eq!(
        trial_label(&before, &after),
        "Break changed, Main moved, Groove changed"
    );

    after.concave_tiers[1].instructions.push('y');
    assert_eq!(
        trial_label(&before, &after),
        "Break changed, Main moved, Groove changed and 1 more"
    );
}

#[test]
fn labels_an_unsolvable_design() {
    let mut before = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    before.tiers.push(tier_with_indices(
        "Main",
        30.0,
        &[0.0],
        MeetConstraint::MeetExisting,
    ));
    before.ensure_tier_ids();
    let mut after = before.clone();
    after.tier_notes.insert(0, "Check the meet".to_owned());

    assert!(before.solve().is_err(), "the initial tier lacks a meet");
    assert!(after.solve().is_err(), "the edited tier still lacks a meet");
    assert_eq!(trial_label(&before, &after), "Main changed");
}

#[test]
fn restore_refuses_a_trial_of_another_epoch() {
    let design = rbc();
    let mut list = TrialList::new();
    let number = list.push(draft(&design, None, 1));
    let trial = list.get(number).expect("kept");
    let refusal = restore_edit(&design, trial, 2).err();
    assert_eq!(
        refusal.as_deref(),
        Some("This trial belongs to a design that is no longer open.")
    );
}

/// "Save as Variant" asks the same question as Restore before it files a
/// trial's design under the open design. The web app saved without asking.
#[test]
fn a_design_of_another_epoch_is_refused_for_saving() {
    assert_eq!(other_design_refusal(1, 1), None);
    assert_eq!(
        other_design_refusal(1, 2),
        Some("This trial belongs to a design that is no longer open.")
    );
}

#[test]
fn restore_of_an_equal_design_is_nothing_to_apply() {
    let design = rbc();
    let mut list = TrialList::new();
    let number = list.push(draft(&design, None, 1));
    let trial = list.get(number).expect("kept");
    assert!(matches!(restore_edit(&design, trial, 1), Ok(None)));
}

#[test]
fn restore_of_a_different_design_gives_an_edit() {
    let design = rbc();
    let moved = nudged(&design, &[PAVILION_MAIN], 0.25);
    let mut list = TrialList::new();
    let number = list.push(draft(&moved, None, 1));
    let trial = list.get(number).expect("kept");
    assert!(matches!(restore_edit(&design, trial, 1), Ok(Some(_))));
}

#[test]
fn rows_carry_tones_against_the_baseline_and_best_marks() {
    let design = rbc();
    let baseline = figures(20.0, 60.0);
    let mut list = TrialList::new();
    // 1: Brilliance at the six-point band, Windowing clearly worse.
    list.push(draft(&design, Some(figures(26.0, 67.0)), 1));
    // 2: Brilliance clearly better, Windowing clearly better.
    list.push(draft(&design, Some(figures(27.0, 53.0)), 1));
    // 3: not scored.
    list.push(draft(&design, None, 1));

    let rows = trial_rows(&list, Some(&baseline), "diamond");
    assert_eq!(rows.len(), 3);
    let cell = |row: &TrialRowView, figure: DeltaFigure| {
        row.cells
            .iter()
            .find(|cell| cell.figure == figure)
            .cloned()
            .expect("the cell exists")
    };
    assert_eq!(
        cell(&rows[0], DeltaFigure::Brilliance).tone,
        DeltaTone::Same
    );
    assert_eq!(
        cell(&rows[0], DeltaFigure::Windowing).tone,
        DeltaTone::Worse
    );
    assert_eq!(
        cell(&rows[1], DeltaFigure::Brilliance).tone,
        DeltaTone::Better
    );
    assert_eq!(
        cell(&rows[1], DeltaFigure::Windowing).tone,
        DeltaTone::Better
    );
    assert_eq!(cell(&rows[1], DeltaFigure::Brilliance).text, "27.0");
    assert_eq!(cell(&rows[1], DeltaFigure::Brilliance).change_text, "+7.0");
    assert!(cell(&rows[1], DeltaFigure::Brilliance).best);
    assert!(!cell(&rows[0], DeltaFigure::Brilliance).best);
    assert!(cell(&rows[1], DeltaFigure::Windowing).best);
    // Extinction is the same in both scored trials: nothing stands out.
    assert!(!cell(&rows[0], DeltaFigure::Extinction).best);
    assert!(!rows[2].has_metrics);
    assert_eq!(rows[2].cells, [] as [crate::trials::rows::TrialCell; 0]);
    assert_eq!(rows[0].origin, "Manual");

    // Without a Baseline there is nothing to compare.
    let rows = trial_rows(&list, None, "diamond");
    let plain = cell(&rows[1], DeltaFigure::Brilliance);
    assert_eq!(plain.tone, DeltaTone::Same);
    assert_eq!(plain.change_text, "");
}

#[test]
fn detail_figures_keep_their_own_band_and_display_units() {
    use crate::trials::present::{line_of, percent_spec, scintillation_group, tilt_rows};

    let pattern = |before, after| line_of(&percent_spec("Static area", before, after, true), true);
    let inside = pattern(0.0, 29.1_f32.next_down());
    assert_eq!((inside.change.as_str(), inside.tone), ("same", 0));
    let over = pattern(0.0, 29.1);
    assert_eq!((over.value.as_str(), over.change.as_str(), over.tone), ("29 %", "+29", 2));
    let lower = pattern(29.1, 0.0);
    assert_eq!((lower.change.as_str(), lower.tone), ("\u{2212}29", 1));

    let tilt = tilt_rows(Some([0.0; 3]), [2.6, 2.6_f32.next_up(), 0.0]);
    assert_eq!((tilt[0].change.as_str(), tilt[0].tone), ("same", 0));
    assert_eq!((tilt[1].value.as_str(), tilt[1].change.as_str(), tilt[1].tone), ("2.6 %", "+2.6", 2));
    let no_base = tilt_rows(None, [2.6; 3]);
    assert!(no_base.iter().all(|row| row.change.is_empty() && row.tone == 0));

    let scintillation = scintillation_group(5.3_f32.next_down(), Some(0.0));
    assert_eq!(scintillation.rows[0].change, "same");
    let scintillation = scintillation_group(5.3, Some(0.0));
    assert_eq!(scintillation.rows[0].value, "5.3 %");
    assert_eq!(scintillation.rows[0].change, "+5.3");
    assert_eq!(scintillation.rows[0].tone, 1);
}

#[test]
fn sorting_by_a_figure_puts_the_best_first_and_unscored_last() {
    let design = rbc();
    let mut list = TrialList::new();
    list.push(draft(&design, Some(figures(21.0, 65.0)), 1));
    list.push(draft(&design, None, 1));
    list.push(draft(&design, Some(figures(25.0, 55.0)), 1));
    let order = |sort| {
        list.sort_by(sort, "diamond")
            .iter()
            .map(|trial| trial.number)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(TrialSort::Number), vec![1, 2, 3]);
    assert_eq!(
        order(TrialSort::Figure(DeltaFigure::Brilliance)),
        vec![3, 1, 2]
    );
    // Windowing: lower is better.
    assert_eq!(
        order(TrialSort::Figure(DeltaFigure::Windowing)),
        vec![3, 1, 2]
    );
}

fn traced(brilliance: f32, contrast: f32) -> RowMetrics {
    RowMetrics {
        aset: Some(standard_shares(contrast)),
        ..figures(brilliance, 60.0)
    }
}

#[test]
fn a_trial_with_zone_figures_gets_a_contrast_cell_and_the_others_do_not() {
    let design = rbc();
    let mut list = TrialList::new();
    list.push(draft(&design, Some(traced(20.0, 15.0)), 1));
    list.push(draft(&design, Some(traced(20.0, 30.0)), 1));
    list.push(draft(&design, Some(figures(20.0, 60.0)), 1));
    let baseline = traced(20.0, 20.0);
    let rows = trial_rows(&list, Some(&baseline), "diamond");
    let contrast = |row: &TrialRowView| {
        row.cells
            .iter()
            .find(|cell| cell.figure == DeltaFigure::Contrast)
            .cloned()
    };
    let first = contrast(&rows[0]).expect("a traced trial has the cell");
    assert_eq!(first.text, "15.0");
    assert_eq!(first.change_text, "\u{2212}5.0");
    assert_eq!(first.tone, DeltaTone::Same, "equality is inside the five-point band");
    assert!(!first.best);
    let second = contrast(&rows[1]).expect("cell");
    assert_eq!(second.tone, DeltaTone::Better);
    assert!(second.best, "the highest Contrast of the list is the best");
    assert!(contrast(&rows[2]).is_none(), "no zone figures, no cell");
    assert_eq!(
        rows[0].cells.last().map(|cell| cell.figure),
        Some(DeltaFigure::Contrast),
        "cells follow DeltaFigure::ALL"
    );
}

#[test]
fn sorting_by_contrast_puts_the_highest_first_and_untraced_last() {
    let design = rbc();
    let mut list = TrialList::new();
    list.push(draft(&design, Some(traced(20.0, 18.0)), 1));
    list.push(draft(&design, Some(figures(20.0, 60.0)), 1));
    list.push(draft(&design, Some(traced(20.0, 30.0)), 1));
    let order: Vec<u32> = list
        .sort_by(TrialSort::Figure(DeltaFigure::Contrast), "diamond")
        .iter()
        .map(|trial| trial.number)
        .collect();
    assert_eq!(order, vec![3, 1, 2]);
}

#[test]
fn the_material_part_of_a_key_ignores_the_axis() {
    let key = "x;caxis=1.00/2.00";
    assert_eq!(trial_material_part(key), "x");
    assert_eq!(trial_axis_part(key), ";caxis=1.00/2.00");
    assert_eq!(trial_material_part("x"), "x");
    assert_eq!(trial_axis_part("x"), "");
}

#[test]
fn only_trials_of_the_current_material_compete_for_best_and_sort_first() {
    let design = rbc();
    let baseline = figures(50.0, 60.0);
    let mut list = TrialList::new();
    // 1: diamond, the best brilliance of the list but in another material.
    list.push(draft_in(&design, Some(figures(90.0, 60.0)), "diamond"));
    // 2 and 3: quartz, the current material.
    list.push(draft_in(&design, Some(figures(60.0, 60.0)), "quartz"));
    list.push(draft_in(&design, Some(figures(65.0, 60.0)), "quartz"));
    let rows = trial_rows_sorted(
        &list,
        Some(&baseline),
        TrialSort::Figure(DeltaFigure::Brilliance),
        "quartz",
    );
    let numbers: Vec<u32> = rows.iter().map(|row| row.number).collect();
    assert_eq!(numbers, vec![3, 2, 1]);
    let cell = |row: &TrialRowView, figure: DeltaFigure| {
        row.cells
            .iter()
            .find(|cell| cell.figure == figure)
            .cloned()
            .expect("the cell exists")
    };
    assert!(
        cell(&rows[0], DeltaFigure::Brilliance).best,
        "trial 3 is the best of the quartz trials"
    );
    assert!(!cell(&rows[1], DeltaFigure::Brilliance).best);
    let elsewhere = cell(&rows[2], DeltaFigure::Brilliance);
    assert!(
        !elsewhere.best,
        "a trial of another material takes no best mark"
    );
    assert_eq!(elsewhere.text, "90.0");
    assert_eq!(elsewhere.change_text, "", "no change for another material");
    assert_eq!(elsewhere.tone, DeltaTone::Same);
    assert!(rows[0].comparable && rows[1].comparable);
    assert!(!rows[2].comparable, "trial 1 was scored in diamond");
    assert_eq!(cell(&rows[0], DeltaFigure::Brilliance).change_text, "+15.0");
}

#[test]
fn re_scored_figures_and_pattern_are_stored() {
    let design = rbc();
    let mut list = TrialList::new();
    let number = list.push(draft(&design, None, 1));
    let metrics = figures(52.0, 4.0);
    assert!(list.set_metrics(number, Some(metrics), "quartz"));
    assert!(!list.set_metrics(99, Some(metrics), "quartz"));
    let trial = list.get(number).expect("kept");
    assert_eq!(trial.metrics, Some(metrics));
    assert_eq!(trial.material_key, "quartz");
    assert!(list.set_metrics(number, None, "diamond"));
    let trial = list.get(number).expect("kept");
    assert_eq!(trial.metrics, None);
    assert_eq!(trial.material_key, "diamond");

    let pattern = TrialPattern::Measured(Box::new(MeasuredPattern {
        trial: PatternFigures::default(),
        baseline: Some(PatternFigures::default()),
    }));
    assert!(list.set_pattern(number, pattern.clone()));
    assert!(!list.set_pattern(99, pattern));
    let stored = list
        .get(number)
        .and_then(|trial| trial.pattern.clone())
        .expect("the pattern is stored");
    match stored {
        TrialPattern::Measured(measured) => {
            assert_eq!(measured.trial, PatternFigures::default());
            assert_eq!(measured.baseline, Some(PatternFigures::default()));
        }
        TrialPattern::Run(_) => panic!("a measured pattern was stored"),
    }
}

#[test]
fn restoring_a_trial_brings_its_design_back() {
    let design = rbc();
    let moved = nudged(&design, &[PAVILION_MAIN], 0.25);
    assert_ne!(moved, design);
    let mut list = TrialList::new();
    let number = list.push(draft(&moved, None, 1));
    let trial = list.get(number).expect("kept");
    let edit = restore_edit(&design, trial, 1)
        .expect("a trial of this design")
        .expect("the designs differ");
    let mut restored = design;
    restored.apply_edit(edit).expect("the restore edit applies");
    assert_eq!(restored, trial.design);
    assert_eq!(restored, moved);
}

#[test]
fn labels_name_index_and_concave_changes() {
    let before = named_flat_design(&["Main"]);
    let mut after = before.clone();
    after.tiers[0].indices.push(95.0);
    assert_eq!(trial_label(&before, &after), "Main indices");

    let fewer = named_concave_design();
    let mut full = fewer.clone();
    full.concave_tiers.truncate(1);
    full.concave_tier_ids.truncate(1);
    assert_eq!(trial_label(&full, &fewer), "Flute added");
}
