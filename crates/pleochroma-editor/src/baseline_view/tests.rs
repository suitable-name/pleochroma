//! The strip's Slint-free rules: the words and the cells, the book's feed, debounce, install
//! and note rules, and the range averaging.

use super::{
    book::{
        BaselineBook, FeedOutcome, ScoreJob, ScoredPart, Side, baseline_subject, displayed_figures,
        feed_is_outdated,
    },
    present::{
        Origin, SOLVE_FIRST_FOR_TILT, age_text, card_of, cells_of, label_text, material_label,
        set_text,
    },
};
use crate::{
    live_deltas::{DeltaFigure, figure_deltas},
    metric_deltas::{average_axis_profiles, average_axis_profiles_within},
    sweep::{RowMetrics, TiltAverages},
};
use pleochroma::{
    color::metrics::{AsetAreaShares, AxisProfile},
    geometry::meet_solver::SolvedTier,
};
use pleochroma_cut_core::{Design, MaterialSelection};
use std::sync::Arc;

mod time_and_text;

/// A design and its solved masts: the standard round brilliant template.
pub(super) fn brilliant() -> (Design, Vec<SolvedTier>) {
    let design = crate::test_support::brilliant_session().design;
    let solved = design
        .solve()
        .expect("every tier of the template is pinned");
    (design, solved)
}

pub(super) fn metrics(brilliance_pct: f32, warning_count: usize) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct: 20.0,
        extinction_pct: 15.0,
        fire_index: 4.0,
        scintillation_pct: 30.0,
        yield_pct: Some(38.0),
        warning_count,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        aset: None,
        tilt: None,
    }
}

/// Windowing is flagged above 10 % and Extinction above 9 %. Check each boundary with
/// the other figure far below its limit, then check readings between and above both limits.
#[test]
fn a_cell_is_flagged_above_its_own_limit() {
    let flag = |windowing: f32, extinction: f32, figure: DeltaFigure| {
        let now = RowMetrics {
            windowing_pct: windowing,
            extinction_pct: extinction,
            ..metrics(20.0, 0)
        };
        cells_of(&figure_deltas(&metrics(20.0, 0), &now))
            .into_iter()
            .find(|cell| cell.figure == figure)
            .expect("the cell")
            .flag
    };
    for (value, flagged) in [
        (10.0_f32.next_down(), false),
        (10.0, false),
        (10.0_f32.next_up(), true),
    ] {
        assert_eq!(flag(value, 0.0, DeltaFigure::Windowing), flagged, "{value}");
    }
    for (value, flagged) in [
        (9.0_f32.next_down(), false),
        (9.0, false),
        (9.0_f32.next_up(), true),
    ] {
        assert_eq!(
            flag(0.0, value, DeltaFigure::Extinction),
            flagged,
            "{value}"
        );
    }
    // Between the limits, only Extinction is flagged. Above both limits, both are flagged.
    assert!(!flag(9.5, 9.5, DeltaFigure::Windowing));
    assert!(flag(9.5, 9.5, DeltaFigure::Extinction));
    assert!(flag(11.0, 11.0, DeltaFigure::Windowing));
    assert!(flag(11.0, 11.0, DeltaFigure::Extinction));
}

/// The book holds the design that was fed, not a copy of it, and an ignored feed changes
/// nothing.
#[test]
fn a_feed_shares_the_design() {
    let (design, solved) = brilliant();
    let design = Arc::new(design);
    let mut book = BaselineBook::new();
    let _ = book.feed(&design, &solved, 1, 1000);
    assert!(Arc::ptr_eq(book.fed_design().expect("fed"), &design));
    assert_eq!(Arc::strong_count(&design), 2);
    let _ = book.feed(&design, &solved, 0, 1100);
    assert_eq!(Arc::strong_count(&design), 2);
}

#[test]
fn a_feed_older_than_the_last_is_ignored() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    assert_eq!(book.feed(&Arc::new(design.clone()), &solved, 2, 1000), FeedOutcome::default());
    assert!(
        book.solved_masts(2)
            .is_some_and(|masts| masts.len() == solved.len())
    );
    // The masts of generation 2 are held; a solve of generation 1 that arrives late does not
    // replace them.
    assert_eq!(book.feed(&Arc::new(design.clone()), &solved, 1, 1100), FeedOutcome::default());
    assert!(book.solved_masts(1).is_none(), "the older feed is ignored");
    assert!(
        book.solved_masts(2)
            .is_some_and(|masts| masts.len() == solved.len())
    );
    // A design opened at generation 5 drops the solves of the design before it.
    assert!(!book.baseline_installed(1, Origin::Opened, Some(5), &design, 1200));
    assert_eq!(book.feed(&Arc::new(design.clone()), &solved, 4, 1300), FeedOutcome::default());
    assert!(book.solved_masts(4).is_none());
}

#[test]
fn the_design_waits_for_the_debounce_before_it_is_scored() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert_eq!(book.feed(&Arc::new(design), &solved, 1, 1000), FeedOutcome::default());
    book.tick(1299, 1, false);
    assert_eq!(
        book.next_job(1299),
        None,
        "299 ms after the feed is too early"
    );
    book.tick(1300, 1, false);
    assert_eq!(
        book.next_job(1300),
        Some(ScoreJob {
            side: Side::Design,
            generation: 1,
            tilt: false,
            material_revision: 0,
        })
    );
}

/// What only a library knows of a material is part of its optics, so another
/// name scores both sides again; the Baseline figures of the old optics stay comparable until
/// the design follows; a job that could not be started is offered again. It fails when the
/// book compares the material selection alone.
#[test]
fn other_library_optics_score_both_sides_again_and_keep_the_comparison_meanwhile() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    book.set_library_optics("row one".to_owned());
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    let part = |key: &str| ScoredPart {
        key: key.to_owned(),
        metrics: Some(metrics(20.0, 0)),
        tilt_profiles: None,
    };
    for side in [Side::Baseline, Side::Design] {
        let job = book.next_job(1300).expect("a job is due");
        assert_eq!(job.side, side);
        book.file_parts(job, Some(part("old")));
    }
    assert_eq!(book.next_job(1300), None, "control: nothing is owed");

    book.set_library_optics("row two".to_owned());
    let job = book.next_job(1300).expect("the Baseline again");
    assert_eq!(job.side, Side::Baseline);
    book.abandon_job(job);
    assert_eq!(book.next_job(1300), Some(job), "offered again");
    book.file_parts(job, Some(part("new")));
    let between = book.view(1300, true, Origin::Set.label(), 90);
    assert!(
        between.cells.iter().any(|cell| !cell.delta.is_empty()),
        "old against old meanwhile"
    );
    assert_eq!(between.note, "");
    let next = book.next_job(1300).expect("the design follows");
    assert_eq!(next.side, Side::Design);
    book.file_parts(next, Some(part("new")));
    let after = book.view(1300, true, Origin::Set.label(), 90);
    let material = material_label(&design.material);
    assert_eq!(after.note, format!("Baseline re-scored for {material}."));
}

/// The Baseline side is scored under the material of the design now and
/// keeps its own effects and geometry.
#[test]
fn the_baseline_side_takes_the_material_of_the_design_now() {
    let (held, _) = brilliant();
    let mut now = held.clone();
    now.material.name = Some("Quartz".to_owned());
    now.meta.refractive_index = 1.55;
    now.render_effects.girdle_frosted = true;
    let subject = baseline_subject(&held, &now);
    assert_eq!(subject.material.name.as_deref(), Some("Quartz"));
    assert_eq!(subject.meta.refractive_index, 1.55);
    assert_eq!(subject.render_effects, held.render_effects);
    assert_eq!(subject.tiers, held.tiers);
}

#[test]
fn the_note_fades_after_its_hold() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert_eq!(book.feed(&Arc::new(design), &solved, 1, 1000), FeedOutcome::default());
    // The design moves on to a new generation without a solve: after the stale grace the
    // strip says the design has to be solved before the tilt can be measured.
    book.tick(1000, 2, false);
    assert_eq!(book.next_job(2000), None);
    assert!(!book.toggle_tilt(false));
    assert!(
        book.view(1999, true, Origin::Set.label(), 90)
            .status
            .measuring_tilt
    );
    book.tick(2000, 2, false);
    let shown = book.view(2000 + 5999, true, Origin::Set.label(), 90);
    assert_eq!(shown.note, SOLVE_FIRST_FOR_TILT);
    let gone = book.view(2000 + 6000, true, Origin::Set.label(), 90);
    assert_ne!(gone.note, SOLVE_FIRST_FOR_TILT);
    assert_eq!(gone.note, "");
}

#[test]
fn the_unscored_baseline_is_scored_before_the_design() {
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let outcome = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    assert!(
        outcome.fill_baseline_masts,
        "the open's solve fills the awaiting Baseline's masts"
    );
    let job = book
        .next_job(1300)
        .expect("a job is due after the debounce");
    assert_eq!(
        job.side,
        Side::Baseline,
        "the unscored Baseline comes first"
    );
    book.file_parts(
        job,
        Some(ScoredPart {
            key: "baseline-key".to_owned(),
            metrics: Some(metrics(20.0, 0)),
            tilt_profiles: None,
        }),
    );
    assert_eq!(
        book.baseline_figures().map(|(key, _)| key),
        Some("baseline-key".to_owned())
    );
    let next = book.next_job(1300).expect("the design follows");
    assert_eq!(next.side, Side::Design);
}

/// Another Baseline ends the job that still scores the one before it and is scored next, with
/// the tilt profiles that are asked for; a job of the design goes on. Fails when the job of the
/// old Baseline runs to its end first, when Set as Baseline stops the design's measurement, or when
/// the tilt request forgets the new Baseline.
#[test]
fn another_baseline_ends_the_job_of_the_one_before() {
    let (design, solved) = brilliant();
    let mut held = design.clone();
    held.tiers[0].angle_deg += 1.0;
    let measured = || {
        Some(ScoredPart {
            key: "key".to_owned(),
            metrics: Some(metrics(20.0, 0)),
            tilt_profiles: Some(Vec::new()),
        })
    };
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    assert!(!book.toggle_tilt(false));
    let first = book.next_job(1300).expect("the opened Baseline is due");
    assert_eq!((first.side, first.tilt), (Side::Baseline, true));

    assert!(
        book.baseline_installed(2, Origin::Set, None, &held, 1400),
        "the front end cancels the job of the old Baseline"
    );
    let second = book.next_job(1400).expect("the new Baseline at once");
    assert_eq!((second.side, second.tilt), (Side::Baseline, true));
    book.file_parts(second, measured());

    let of_design = book.next_job(1400).expect("the design follows");
    assert_eq!((of_design.side, of_design.tilt), (Side::Design, true));
    assert!(
        !book.baseline_installed(3, Origin::Set, None, &held, 1500),
        "the design's measurement goes on"
    );
    assert_eq!(book.next_job(1500), None, "it is still in flight");
    book.file_parts(of_design, measured());
    let third = book.next_job(1500).expect("the third Baseline");
    assert_eq!((third.side, third.tilt), (Side::Baseline, true));

    // A Baseline the store replaced or cleared behind the book's back ends its job as well.
    assert!(book.sync_baseline(4, false, 1600));
    assert!(
        !book.sync_baseline(4, false, 1700),
        "a known marker ends nothing"
    );
}

#[test]
fn a_late_solve_of_an_older_design_is_not_fed() {
    // Nothing fed yet, no design opened above generation 0: anything is taken.
    assert!(!feed_is_outdated(None, 0, 3));
    // The masts of generation 7 are held; a solve of generation 5 (an edit was undone while it
    // ran) is older, the same generation and a newer one are not.
    assert!(feed_is_outdated(Some(7), 0, 5));
    assert!(!feed_is_outdated(Some(7), 0, 7));
    assert!(!feed_is_outdated(Some(7), 0, 8));
    // A design opened at generation 10 drops the solves of the design before it.
    assert!(feed_is_outdated(None, 10, 9));
    assert!(!feed_is_outdated(None, 10, 10));
}

/// A finish-only edit (haze, material) feeds the same masts again at the next generation, so the
/// figures are scored under the new finish: that feed must never be dropped as outdated, in the
/// middle of a design or right after it opened.
#[test]
fn a_finish_only_edit_refeeds_the_same_masts_at_the_new_generation() {
    assert!(!feed_is_outdated(Some(7), 0, 8));
    assert!(!feed_is_outdated(None, 7, 8));
    // The re-fed generation then guards against the solve it replaced arriving late.
    assert!(feed_is_outdated(Some(8), 0, 7));
}

#[test]
fn an_age_reads_in_the_largest_whole_unit() {
    assert_eq!(age_text(0), "just now");
    assert_eq!(age_text(59), "just now");
    assert_eq!(age_text(60), "1 min ago");
    assert_eq!(age_text(3599), "59 min ago");
    assert_eq!(age_text(3600), "1 h ago");
    assert_eq!(age_text(7300), "2 h ago");
}

#[test]
fn the_label_names_how_the_baseline_came_to_be() {
    assert_eq!(label_text("opened", 240), "Baseline: opened 4 min ago");
    assert_eq!(
        label_text("after Optimize", 5),
        "Baseline: after Optimize just now"
    );
}

#[test]
fn setting_a_baseline_reports_the_name_it_was_given() {
    assert_eq!(
        set_text("Round Brilliant"),
        "Baseline set: \"Round Brilliant\"."
    );
}

#[test]
fn a_material_is_named_by_its_pick_its_override_or_the_design() {
    let named = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::default()
    };
    assert_eq!(material_label(&named), "Quartz");
    let typed = MaterialSelection {
        refractive_index_override: Some(1.74),
        ..MaterialSelection::default()
    };
    assert_eq!(material_label(&typed), "Custom RI");
    assert_eq!(
        material_label(&MaterialSelection::default()),
        "the design's refractive index"
    );
}

#[test]
fn the_cells_follow_the_figures_with_their_tone() {
    let cells = cells_of(&figure_deltas(&metrics(20.0, 0), &metrics(28.0, 1)));
    let brilliance = cells.first().expect("brilliance is the first figure");
    assert_eq!(brilliance.short_label, "Bril.");
    assert_eq!(brilliance.tone, 1, "a large rise in brilliance is better");
    let warnings = cells
        .iter()
        .find(|cell| cell.short_label == "Prob. Facets")
        .expect("the problem-facet count is always shown");
    assert_eq!(warnings.tone, 2, "a facet that appears is worse");
}

fn with_contrast(contrast: f32) -> RowMetrics {
    RowMetrics {
        aset: Some(AsetAreaShares {
            red_pct: 40.0,
            green_pct: 20.0,
            blue_pct: 20.0,
            leak_pct: 10.0,
            lost_pct: 10.0,
            contrast,
        }),
        ..metrics(20.0, 0)
    }
}

#[test]
fn contrast_follows_extinction_and_precedes_yield_in_the_cells() {
    let cells = cells_of(&figure_deltas(&with_contrast(20.0), &with_contrast(32.0)));
    let names: Vec<&str> = cells.iter().map(|cell| cell.name.as_str()).collect();
    let extinction = names
        .iter()
        .position(|name| *name == "Extinction")
        .expect("extinction is shown");
    assert_eq!(names.get(extinction + 1), Some(&"Contrast"));
    assert_eq!(names.get(extinction + 2), Some(&"Yield"));
    let contrast = &cells[extinction + 1];
    assert_eq!(contrast.short_label, "Contr.");
    assert_eq!(contrast.tone, 1, "more contrast by 12 points is better");
    assert!(!contrast.flag);
}

#[test]
fn a_design_without_zone_figures_has_no_contrast_cell() {
    let cells = cells_of(&figure_deltas(&metrics(20.0, 0), &metrics(20.0, 0)));
    assert!(cells.iter().all(|cell| cell.name != "Contrast"));
}

fn with_tilt(brilliance: f32) -> RowMetrics {
    RowMetrics {
        tilt: Some(TiltAverages {
            brilliance_pct: brilliance,
            windowing_pct: 12.0,
            extinction_pct: 25.0,
        }),
        ..with_contrast(20.0)
    }
}

/// The figures card puts the caption "Tilt average " + the range before the last three cells, so the
/// tilt averages must stay the last three, in this order.
#[test]
fn the_three_tilt_averages_are_the_last_cells() {
    let cells = cells_of(&figure_deltas(&with_tilt(44.0), &with_tilt(46.0)));
    let names: Vec<&str> = cells.iter().map(|cell| cell.name.as_str()).collect();
    assert!(
        names.ends_with(&["Tilt Brilliance", "Tilt Windowing", "Tilt Extinction"]),
        "{names:?}"
    );
    let without = cells_of(&figure_deltas(&with_contrast(20.0), &with_contrast(20.0)));
    assert!(
        without.iter().all(|cell| !cell.name.starts_with("Tilt")),
        "no tilt cells until both sides carry the averages"
    );
}

/// The figures card is found from the typed figure ids, so translated names change nothing:
/// every one of the eleven figures has its row, the dividers sit after the last face-up figure
/// (Contrast) and before the tilt averages, and the copy text keeps Contrast.
#[test]
fn the_card_follows_the_typed_figures_not_their_translated_names() {
    let mut cells = cells_of(&figure_deltas(&with_tilt(44.0), &with_tilt(46.0)));
    assert_eq!(cells.len(), 11);
    for cell in &mut cells {
        cell.name = format!("<{}>", cell.name);
    }
    let card = card_of(&cells, "");
    assert_eq!(card.open.len(), 11, "one row per figure, none cut off");
    assert_eq!(card.open[5].name, "<Contrast>");
    assert_eq!(card.divider_a, 5, "after the last face-up figure, Contrast");
    assert_eq!(card.divider_b, 7, "before the three tilt averages");
    assert!(card.has_tilt);
    assert!(card.copy_text.contains("<Contrast> "));
    assert_eq!(
        card.copy_text.lines().count(),
        7,
        "the standard, five figures and Contrast"
    );
    let folded: Vec<&str> = card.folded.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(folded, ["Bril", "Wind", "Ext", "Fire", "Scint"]);
}

/// More cells than eleven slots all get a row.
#[test]
fn a_twelfth_figure_is_not_truncated() {
    let mut cells = cells_of(&figure_deltas(&with_tilt(44.0), &with_tilt(46.0)));
    let extra = cells[0].clone();
    cells.push(extra);
    assert_eq!(card_of(&cells, "").open.len(), 12);
}

/// Without Contrast and tilt the only divider follows Extinction, and with nothing scored the
/// card shows the five blank names.
#[test]
fn the_card_without_contrast_or_tilt_and_the_empty_card() {
    let cells = cells_of(&figure_deltas(&metrics(20.0, 0), &metrics(20.0, 0)));
    let card = card_of(&cells, "");
    assert_eq!(
        (card.divider_a, card.divider_b, card.has_tilt),
        (4, -1, false)
    );
    assert_eq!(card.copy_text.lines().count(), 6, "the standard and five");
    let empty = card_of(&[], "Light: Brilliance 1.0 %");
    assert_eq!(empty.open.len(), 5);
    assert!(empty.open.iter().all(|row| row.value.is_empty()));
    assert!(empty.folded.iter().all(|row| row.value.is_empty()));
    assert_eq!(
        (empty.divider_a, empty.divider_b, empty.copy_text.as_str()),
        (-1, -1, "")
    );
}

/// Fails when the editor card does not state the standard it rates under, with figures
/// or without.
#[test]
fn the_card_states_the_standard() {
    let standard = "Under the grading tray, head shadow 16\u{b0}";
    let scored = cells_of(&figure_deltas(&metrics(20.0, 0), &metrics(20.0, 0)));
    assert_ne!(scored.len(), 0);
    assert_eq!(card_of(&scored, "").subtitle, standard);
    assert_eq!(card_of(&[], "").subtitle, standard);
}

/// Fails when the copied text does not start with the standard's line, a figure line
/// changes, moves or is dropped (a measured zero too), the light line is not last, or a card
/// without one gets a line for it.
#[test]
fn the_copied_card_names_the_standard_first() {
    const LIGHT: &str = "Light: Brilliance 40.0 % \u{b7} Glare 5.0 %";
    let mut cells = cells_of(&figure_deltas(&with_contrast(20.0), &with_contrast(32.0)));
    let fire = cells
        .iter_mut()
        .find(|cell| cell.figure == DeltaFigure::Fire)
        .expect("Fire has a cell");
    fire.value = "0.0 %".to_owned();
    let figures: Vec<String> = cells
        .iter()
        .take(6)
        .map(|cell| format!("{} {}", cell.name, cell.value))
        .collect();
    assert_eq!(figures[1], "Fire 0.0 %");
    assert!(figures[5].starts_with("Contrast "), "{figures:?}");
    let mut wanted = vec!["Scored under the grading tray, head shadow 16\u{b0}".to_owned()];
    wanted.extend(figures);
    let without = card_of(&cells, "").copy_text;
    assert_eq!(without.lines().collect::<Vec<_>>(), wanted);
    wanted.push(LIGHT.to_owned());
    let with = card_of(&cells, LIGHT).copy_text;
    assert_eq!(with.lines().collect::<Vec<_>>(), wanted);
}

/// Fails when the view drops the card's sentence or block, takes them from the
/// Baseline instead of the design now, or marks another rung than the standard's.
#[test]
fn the_view_reads_the_design_now_beside_the_rows() {
    use crate::rating::{FigureReadout, LightView};
    use pleochroma::color::metrics::{FaceAppearance, HeadLadder, LightBudget};

    let rated = |dark_by_head: f32| RowMetrics {
        budget: Some(LightBudget {
            brilliance_pct: 40.0,
            glare_pct: 5.0,
            head_shadow_pct: 23.0,
            leak_pct: 30.0,
            dark_sky_pct: 2.0,
            unresolved_pct: 0.0,
            samples: 1,
        }),
        appearance: Some(FaceAppearance {
            lit_pct: 60.0,
            window_pct: 10.0,
            extinct_pct: 30.0,
            extinct_by_head_pct: dark_by_head,
        }),
        ladder: Some(HeadLadder {
            brilliance: [50.0, 47.0, 44.0, 40.0, 33.0],
            glare: [4.0; 5],
            sky_brightness: [dark_by_head, 55.0, 48.0],
        }),
        rock_difference: Some(dark_by_head + 4.0),
        fire_unpaired_pct: Some(dark_by_head + 1.0),
        fire_spread_deg: Some(dark_by_head / 8.0),
        ..metrics(20.0, 0)
    };
    let (design, solved) = brilliant();
    let mut book = BaselineBook::new();
    book.tick(1000, 1, false);
    assert!(!book.baseline_installed(1, Origin::Opened, Some(1), &design, 1000));
    let _ = book.feed(&Arc::new(design.clone()), &solved, 1, 1000);
    let before = book.view(1000, true, Origin::Set.label(), 90);
    assert_eq!(before.readout, FigureReadout::default(), "nothing is rated");
    // The Baseline reads 30 % dark for the head, the design now 7 %.
    for (side, share) in [(Side::Baseline, 30.0), (Side::Design, 7.0)] {
        let job = book.next_job(1300).expect("a job is due");
        assert_eq!(job.side, side);
        book.file_parts(
            job,
            Some(ScoredPart {
                key: "design-key".to_owned(),
                metrics: Some(rated(share)),
                tilt_profiles: None,
            }),
        );
    }
    let readout = book.view(1400, true, Origin::Set.label(), 90).readout;
    assert_eq!(
        readout.extinction_note,
        "7 % of the face shows your own shadow."
    );
    assert!(matches!(readout.light.view, LightView::Budget { .. }));
    // The copied line is the design's budget, without a share that is zero.
    assert_eq!(
        readout.copy_light_line,
        "Light: Brilliance 40.0 % \u{b7} Glare 5.0 % \u{b7} Head shadow 23.0 % \u{b7} \
         Leak 30.0 % \u{b7} Dark sky 2.0 %"
    );
    let marked: Vec<bool> = readout
        .light
        .ladder
        .iter()
        .map(|cell| cell.marked)
        .collect();
    assert_eq!(marked, [false, false, true, false, false]);
    // The popover's rows are those of the design now as well: 7 + 4 = 11,
    // 7 + 1 = 8 and 7 / 8 = 0.875, which two decimals write as 0.88 (the Baseline's 30 would
    // give 34, 31 and 3.75).
    let rows: Vec<&str> = readout
        .comparison
        .iter()
        .map(|row| row.0.as_str())
        .collect();
    assert_eq!(
        rows,
        [
            "Other skies: even 7 % \u{b7} fading 55 % \u{b7} brightest at 45\u{b0} 48 %",
            "Rock difference 11",
            "Fire not judged 8 %",
            "Mean color spread 0.88\u{b0}",
        ]
    );
}

#[test]
fn identical_figures_are_all_about_the_same() {
    let cells = cells_of(&figure_deltas(&metrics(20.0, 0), &metrics(20.0, 0)));
    assert_ne!(cells.len(), 0);
    assert!(cells.iter().all(|cell| cell.tone == 0));
}

/// Four axes whose brilliance rises with the square of the tilt, so a narrower range reads lower.
fn sloped_profiles(base: f32) -> Vec<AxisProfile> {
    (0..4)
        .map(|_| AxisProfile {
            brilliance: std::array::from_fn(|index| {
                let tilt = index as f32 - 90.0;
                tilt.mul_add(tilt * 0.001, base)
            }),
            windowing: std::array::from_fn(|index| (index as f32).mul_add(0.01, 10.0)),
            extinction: std::array::from_fn(|index| (index as f32).mul_add(-0.01, 20.0)),
            measured: true,
            extras: None,
        })
        .collect()
}

/// Figures whose stored tilt average is the all-tilts mean of `profiles`, as the worker files them.
fn scored_with(profiles: &[AxisProfile]) -> RowMetrics {
    RowMetrics {
        tilt: average_axis_profiles(profiles),
        ..with_contrast(20.0)
    }
}

#[test]
fn the_default_range_shows_the_all_tilts_mean_bit_for_bit() {
    let profiles = sloped_profiles(44.0);
    let stored = scored_with(&profiles);
    let shown = displayed_figures(&stored, Some(&profiles), 90);
    assert_eq!(shown, stored, "at 90 the shown figures are the scored ones");
    assert_eq!(shown.tilt, average_axis_profiles(&profiles));
    assert!(shown.tilt.is_some());
}

#[test]
fn a_narrower_range_averages_the_kept_profiles_again_and_back_to_ninety_returns_the_first() {
    let profiles = sloped_profiles(44.0);
    let stored = scored_with(&profiles);
    let first = displayed_figures(&stored, Some(&profiles), 90);
    let narrow = displayed_figures(&stored, Some(&profiles), 30);
    assert_eq!(narrow.tilt, average_axis_profiles_within(&profiles, 30.0));
    assert!(narrow.tilt.is_some());
    assert_ne!(
        narrow.tilt, first.tilt,
        "a window of 30 degrees reads lower"
    );
    let brilliance = |figures: &RowMetrics| figures.tilt.map(|tilt| tilt.brilliance_pct);
    assert!(brilliance(&narrow) < brilliance(&first));
    assert_eq!(
        narrow.brilliance_pct.to_bits(),
        stored.brilliance_pct.to_bits(),
        "the table-up figures never follow the range"
    );
    assert_eq!(displayed_figures(&stored, Some(&profiles), 90), first);
}

#[test]
fn figures_without_profiles_or_without_a_tilt_average_are_shown_as_they_are() {
    let profiles = sloped_profiles(44.0);
    let plain = with_contrast(20.0);
    assert_eq!(displayed_figures(&plain, Some(&profiles), 30), plain);
    let stored = scored_with(&profiles);
    assert_eq!(displayed_figures(&stored, None, 30), stored);
}

#[test]
fn the_cells_change_with_the_range_and_no_measurement_is_needed() {
    let was = sloped_profiles(40.0);
    let now = sloped_profiles(43.0);
    let cells_at = |window_deg: u8| {
        cells_of(&figure_deltas(
            &displayed_figures(&scored_with(&was), Some(&was), window_deg),
            &displayed_figures(&scored_with(&now), Some(&now), window_deg),
        ))
    };
    let wide = cells_at(90);
    let narrow = cells_at(30);
    assert_eq!(wide.len(), narrow.len(), "the same cells at any range");
    let tilt_cell = |cells: &[super::present::CellView]| {
        cells
            .iter()
            .find(|cell| cell.name == "Tilt Brilliance")
            .map(|cell| (cell.value.clone(), cell.delta.clone()))
    };
    assert_ne!(tilt_cell(&wide), tilt_cell(&narrow));
    assert_eq!(
        tilt_cell(&cells_at(90)),
        tilt_cell(&wide),
        "back to 90: the first values"
    );
}
