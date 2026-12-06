//! The sentences: exact strings of the blueprint, one test per family and per result text.

use super::{brilliant, culet_params, path_of, result_of, steps_path};
use crate::explore_view::text::{
    gallery_summary, held_back_families, held_back_sentence, move_description, path_sentence,
    path_title, refusal_sentence, result_notice, stage_text, tried_line, tried_rows,
    weakness_sentence,
};
use pleochroma_cut_core::explore::{
    BuildRefusal, Cost, ExploreProgress, ExploreStage, FamilyTried, GateFailure, GateFailureKind,
    GuardedFigure, MoveFamily, MoveParams, NotTried, Region, Weakness, WeaknessKind, WeaknessValue,
};

fn params(family: MoveFamily) -> MoveParams {
    MoveParams::new(family)
}

#[test]
fn every_family_reads_the_fields_its_report_documents() {
    assert_eq!(
        move_description(&culet_params()),
        "Adds 10 culet facets at 38.5\u{b0}"
    );

    // M2 on a mirror axis: no tier added, the facets are in `extra`, the angle is signed.
    let mut split = params(MoveFamily::Split);
    split.tier_codes = vec!["P2".to_owned()];
    split.angle_deg = Some(-41.0);
    split.count_change = Some(0);
    split.extra = vec![("facets_added", 8.0)];
    assert_eq!(
        move_description(&split),
        "Splits tier P2 into narrower facets, 8 more facets at 41.0\u{b0}"
    );
    split.extra.clear();
    split.count_change = Some(1);
    assert_eq!(
        move_description(&split),
        "Splits tier P2 into two tiers at 41.0\u{b0}"
    );

    let mut table = params(MoveFamily::Table);
    table.amount = Some(-15.0);
    assert_eq!(move_description(&table), "Makes the table 15 % smaller");
    table.amount = Some(8.0);
    assert_eq!(move_description(&table), "Makes the table 8 % larger");

    // M4 and M7 keep the facet count in `extra`; `count_change` counts the tier.
    let mut star = params(MoveFamily::Star);
    star.count_change = Some(1);
    star.extra = vec![("facets", 16.0)];
    star.angle_deg = Some(20.0);
    assert_eq!(move_description(&star), "Adds 16 star facets at 20.0\u{b0}");
    let mut brk = params(MoveFamily::BreakFacets);
    brk.count_change = Some(1);
    brk.extra = vec![("facets", 1.0)];
    assert_eq!(move_description(&brk), "Adds 1 break facet");

    let mut crown = params(MoveFamily::Crown);
    crown.amount = Some(1.08);
    assert_eq!(move_description(&crown), "Raises the crown by 8 %");
    crown.amount = Some(0.92);
    assert_eq!(move_description(&crown), "Lowers the crown by 8 %");
    let mut pavilion = params(MoveFamily::Pavilion);
    pavilion.amount = Some(1.06);
    assert_eq!(move_description(&pavilion), "Deepens the pavilion by 6 %");

    // M8 counts tiers in `count_change` and facets in `extra`.
    let mut girdle = params(MoveFamily::Girdle);
    girdle.count_change = Some(1);
    girdle.extra = vec![("facets", 10.0), ("half_width", 0.1)];
    assert_eq!(move_description(&girdle), "Adds 10 girdle facets");
    girdle.count_change = Some(-1);
    girdle.extra = vec![("facets", -8.0)];
    assert_eq!(move_description(&girdle), "Removes 8 girdle facets");

    let mut merge = params(MoveFamily::Merge);
    merge.tier_codes = vec!["C2".to_owned(), "C3".to_owned()];
    merge.count_change = Some(-1);
    assert_eq!(move_description(&merge), "Merges C2 and C3");
    let mut remove = params(MoveFamily::Remove);
    remove.tier_codes = vec!["P3".to_owned()];
    assert_eq!(move_description(&remove), "Removes tier P3");

    // M11: the two shifts are in `extra`, `angle_offset_deg` is empty.
    let mut pair = params(MoveFamily::Pair);
    pair.tier_codes = vec!["C1".to_owned(), "P1".to_owned()];
    pair.extra = vec![("crown_shift_deg", 1.0), ("pavilion_shift_deg", -1.0)];
    assert_eq!(
        move_description(&pair),
        "Shifts C1 by +1.0\u{b0} and P1 by \u{2212}1.0\u{b0}"
    );

    let mut turn = params(MoveFamily::Turn);
    turn.tier_codes = vec!["P2".to_owned()];
    turn.teeth = Some(-2);
    assert_eq!(move_description(&turn), "Turns tier P2 by \u{2212}2 teeth");
}

#[test]
fn the_sentence_of_a_path_is_what_changes_the_effect_and_the_cost() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.base_figures.pattern.center.static_pct = 50.0;
    path.figures.pattern.center.static_pct = 20.0;
    path.costs = vec![Cost {
        figure: GuardedFigure::TableUpBrilliance,
        worsening: 1.0,
        cost: 0.2,
    }];
    assert_eq!(
        path_sentence(&path, Region::Center),
        "Adds 10 culet facets at 38.5\u{b0}: the center now flashes when the stone is rocked; brilliance \u{2212}1 point."
    );
    path.costs.clear();
    assert!(path_sentence(&path, Region::Center).ends_with("; nothing else changes much."));
}

#[test]
fn the_main_effect_names_the_numbers() {
    let mut path = path_of(1, culet_params(), WeaknessKind::ViewerReflection);
    path.base_figures.pattern.center.observer_pct = 27.0;
    path.figures.pattern.center.observer_pct = 6.0;
    let sentence = path_sentence(&path, Region::Center);
    assert!(
        sentence.contains("the viewer's reflection in the center shrinks from 27 % to 6 %"),
        "{sentence}"
    );
}

#[test]
fn a_chain_titles_a_second_level_card() {
    let mut table = params(MoveFamily::Table);
    table.amount = Some(-15.0);
    assert_eq!(
        path_title(&[culet_params(), table], MoveFamily::Table),
        "Culet facets, then smaller table"
    );
    assert_eq!(
        path_title(&[culet_params()], MoveFamily::Culet),
        "Culet facets"
    );
}

#[test]
fn the_weakness_sentences_are_the_blueprints() {
    let reflection = Weakness {
        kind: WeaknessKind::ViewerReflection,
        region: Region::Center,
        severity: 0.5,
        values: vec![(WeaknessValue::CenterObserverPct, 26.5)],
    };
    assert_eq!(
        weakness_sentence(&reflection),
        "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down."
    );
    let window = Weakness {
        kind: WeaknessKind::SmallTiltWindow,
        region: Region::Face,
        severity: 0.3,
        values: vec![
            (WeaknessValue::TiltDegrees, 10.0),
            (WeaknessValue::SmallTiltWindowingPct, 18.0),
        ],
    };
    assert_eq!(
        weakness_sentence(&window),
        "Tilted by 10\u{b0}, about 18 % of the stone becomes a window."
    );
    let depth = Weakness {
        kind: WeaknessKind::YieldOrDepth,
        region: Region::Face,
        severity: 0.0,
        values: vec![(WeaknessValue::DepthPct, 68.0)],
    };
    assert_eq!(weakness_sentence(&depth), "Depth is 68 % of the width.");
}

fn tried(family: MoveFamily, seeds: usize) -> FamilyTried {
    FamilyTried {
        seeds,
        ..FamilyTried::tried(family)
    }
}

#[test]
fn short_and_empty_results_say_so_with_the_families_tried() {
    let families = vec![
        tried(MoveFamily::Culet, 5),
        tried(MoveFamily::Table, 5),
        tried(MoveFamily::Split, 5),
        FamilyTried::skipped(MoveFamily::Girdle, NotTried::OptionOff),
    ];
    let none = result_of(Vec::new(), families.clone());
    assert_eq!(
        result_notice(&none).as_deref(),
        Some(
            "No path found. Every move type that was tried made the design worse than yours, could not be cut to meet points, or was too sensitive to cutting error."
        )
    );
    let two = result_of(
        vec![
            path_of(1, culet_params(), WeaknessKind::Static),
            path_of(2, params(MoveFamily::Table), WeaknessKind::Static),
        ],
        families.clone(),
    );
    assert_eq!(
        result_notice(&two).as_deref(),
        Some(
            "Two paths found. The other 1 of the 3 move types tried made the design worse or could not be cut to meet points."
        )
    );
    let one = result_of(
        vec![path_of(1, culet_params(), WeaknessKind::Static)],
        families,
    );
    assert!(
        result_notice(&one)
            .expect("one path is short")
            .starts_with("One path found. The other 2 of the 3")
    );
}

#[test]
fn the_what_was_tried_line_adds_up() {
    let mut culet = tried(MoveFamily::Culet, 100);
    culet
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 31);
    culet.too_sensitive = 9;
    let table = tried(MoveFamily::Table, 114);
    let result = result_of(
        (1..=8)
            .map(|id| path_of(id, culet_params(), WeaknessKind::Static))
            .collect(),
        vec![culet, table],
    );
    assert_eq!(
        tried_line(&result),
        "2 move types, 214 designs tried: 31 could not be cut to meet points, 9 too sensitive to cutting error, 166 worse than your design, 8 shown."
    );
    assert!(result_notice(&result).is_none());
}

#[test]
fn a_family_is_held_back_only_when_every_seed_failed_at_the_floating_step() {
    let mut held = tried(MoveFamily::Culet, 4);
    held.gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 4);
    let mut mixed = tried(MoveFamily::BreakFacets, 4);
    mixed
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 3);
    mixed.gate_failures.insert(GateFailureKind::OffGear, 1);
    let mut passed = tried(MoveFamily::Table, 4);
    passed
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 2);
    let summary = pleochroma_cut_core::explore::TriedSummary {
        families: vec![held, mixed, passed],
    };
    let held = held_back_families(&summary);
    assert_eq!(held, vec![MoveFamily::Culet]);
    assert_eq!(
        held_back_sentence(&[MoveFamily::Culet, MoveFamily::BreakFacets]).as_deref(),
        Some("Culet facets and break facets found no meet point.")
    );
    let rows = tried_rows(&summary);
    assert_eq!(rows.len(), 3);
    let skipped = tried_rows(&pleochroma_cut_core::explore::TriedSummary {
        families: vec![FamilyTried::skipped(
            MoveFamily::Girdle,
            NotTried::OptionOff,
        )],
    });
    assert_eq!(skipped[0].family, "Girdle facets");
    assert_eq!(skipped[0].text, "not tried, Keep the Outline is on");
}

#[test]
fn the_stage_texts_are_the_blueprints() {
    let at = |stage, family, done, total| {
        stage_text(
            &ExploreProgress {
                stage,
                family,
                done,
                total,
                step: 1,
                steps: 1,
            },
            false,
        )
    };
    assert_eq!(
        at(ExploreStage::Sensing, None, 0, 1),
        "Looking at your design"
    );
    assert_eq!(
        at(ExploreStage::Trying, None, 86, 240),
        "Trying moves: 86 of 240"
    );
    assert_eq!(
        at(ExploreStage::Refining, Some(MoveFamily::Culet), 7, 24),
        "Refining 7 of 24: Culet facets"
    );
    assert_eq!(at(ExploreStage::Scoring, None, 5, 24), "Scoring 5 of 24");
    assert_eq!(at(ExploreStage::Choosing, None, 0, 1), "Choosing paths");
    let server = stage_text(
        &ExploreProgress {
            stage: ExploreStage::Scoring,
            family: None,
            done: 5,
            total: 24,
            step: 1,
            steps: 1,
        },
        true,
    );
    assert_eq!(server, "Scoring on Render Server: 5 of 24");
    assert_eq!(
        gallery_summary(8, "Standard", false),
        "8 paths \u{b7} Standard run \u{b7} figures under the grading tray"
    );
}

#[test]
fn a_run_of_several_steps_prefixes_every_stage_but_choosing() {
    let at = |stage, family, done, total, step, steps| {
        stage_text(
            &ExploreProgress {
                stage,
                family,
                done,
                total,
                step,
                steps,
            },
            false,
        )
    };
    assert_eq!(
        at(ExploreStage::Sensing, None, 0, 1, 1, 3),
        "Step 1 of 3: Looking at your design"
    );
    assert_eq!(
        at(ExploreStage::Trying, None, 86, 576, 2, 3),
        "Step 2 of 3: Trying moves: 86 of 576"
    );
    assert_eq!(
        at(ExploreStage::Refining, Some(MoveFamily::Culet), 7, 24, 3, 5),
        "Step 3 of 5: Refining 7 of 24: Culet facets"
    );
    assert_eq!(
        at(ExploreStage::Refining, None, 2, 6, 2, 3),
        "Step 2 of 3: Refining 2 of 6"
    );
    assert_eq!(
        at(ExploreStage::Scoring, None, 5, 24, 3, 3),
        "Step 3 of 3: Scoring 5 of 24"
    );
    assert_eq!(
        at(ExploreStage::Choosing, None, 0, 1, 3, 3),
        "Choosing paths"
    );
    let server = stage_text(
        &ExploreProgress {
            stage: ExploreStage::Scoring,
            family: None,
            done: 5,
            total: 24,
            step: 2,
            steps: 3,
        },
        true,
    );
    assert_eq!(server, "Step 2 of 3: Scoring on Render Server: 5 of 24");
    // One step stays as it was, whatever the step field says.
    assert_eq!(
        at(ExploreStage::Trying, None, 86, 240, 1, 1),
        "Trying moves: 86 of 240"
    );
}

#[test]
fn a_path_of_several_steps_names_its_steps_in_the_sentence() {
    let mut path = steps_path();
    path.base_figures.pattern.center.static_pct = 50.0;
    path.figures.pattern.center.static_pct = 20.0;
    path.costs = vec![Cost {
        figure: GuardedFigure::TableUpBrilliance,
        worsening: 1.0,
        cost: 0.2,
    }];
    assert_eq!(
        path_sentence(&path, Region::Center),
        "3 steps: culet facets, smaller table, deeper pavilion: the center now flashes when the stone is rocked; brilliance \u{2212}1 point."
    );
    // The Explore Further prefix is not one of this run's steps.
    path.chain.insert(0, params(MoveFamily::Crown));
    assert!(
        path_sentence(&path, Region::Center)
            .starts_with("3 steps: culet facets, smaller table, deeper pavilion: ")
    );
    // Two steps count two.
    path.steps.remove(0);
    assert!(path_sentence(&path, Region::Center).starts_with("2 steps: smaller table, deeper "));
    // One step keeps the description of the move.
    path.steps.remove(0);
    assert!(path_sentence(&path, Region::Center).starts_with("Deepens the pavilion by 6 %: "));
}

#[test]
fn designs_met_before_join_the_counts_before_the_worse_ones() {
    let mut culet = tried(MoveFamily::Culet, 100);
    culet
        .gate_failures
        .insert(GateFailureKind::MoreFloatingTiers, 31);
    culet.too_sensitive = 9;
    culet.same_as_earlier = 4;
    let mut table = tried(MoveFamily::Table, 114);
    table.same_as_earlier = 6;
    let rows = tried_rows(&pleochroma_cut_core::explore::TriedSummary {
        families: vec![culet.clone(), table.clone()],
    });
    // 100 - 31 - 9 - 4 = 56 worse, none shown.
    assert_eq!(
        rows[0].text,
        "100 designs tried: 31 could not be cut to meet points, 9 too sensitive to cutting error, 4 same as an earlier design, 56 worse than your design, 0 shown"
    );
    assert_eq!(
        rows[1].text,
        "114 designs tried: 6 same as an earlier design, 108 worse than your design, 0 shown"
    );
    let result = result_of(
        (1..=8)
            .map(|id| path_of(id, culet_params(), WeaknessKind::Static))
            .collect(),
        vec![culet, table],
    );
    // 214 designs - 31 - 9 - 10 same - 8 shown = 156 worse.
    assert_eq!(
        tried_line(&result),
        "2 move types, 214 designs tried: 31 could not be cut to meet points, 9 too sensitive to cutting error, 10 same as an earlier design, 156 worse than your design, 8 shown."
    );
}

#[test]
fn refusals_are_the_blueprints_sentences() {
    let design = brilliant();
    assert_eq!(
        refusal_sentence(&BuildRefusal::NoCorner, &design),
        "No corner on the stone as cut"
    );
    assert_eq!(
        refusal_sentence(&BuildRefusal::NoMergePartner, &design),
        "No neighbouring tier of this block is within 2.5\u{b0} on interleaving indices."
    );
    assert_eq!(
        refusal_sentence(
            &BuildRefusal::Gate(GateFailure::whole(GateFailureKind::MoreFloatingTiers)),
            &design
        ),
        "No meet point for these facets on the stone as cut"
    );
    let named = refusal_sentence(
        &BuildRefusal::Gate(GateFailure::new(
            GateFailureKind::UndersizedFacet,
            vec![0, 99],
        )),
        &design,
    );
    assert!(
        named.starts_with("A facet would be too small to polish ("),
        "{named}"
    );
    assert!(named.ends_with(", new tier)"), "{named}");
}
