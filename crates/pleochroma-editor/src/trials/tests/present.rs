//! The Trials view's pure parts: the sort entries, the table rows' greying and the figures of a
//! Paths run.

use crate::{
    explore_view::figures_against_open,
    live_deltas::{DeltaFigure, DeltaTone},
    sweep::test_support::{figures, rbc},
    trials::{
        COLUMNS, FiguresBlock, MeasuredPattern, NOT_SCORED, OTHER_AXIS, OTHER_MATERIAL,
        PATTERN_CAPTION, RunFigures, Trial, TrialCell, TrialDraft, TrialList, TrialOrigin,
        TrialPattern, TrialRowView, TrialSort, present, run_groups, sort_for, trial_material_part,
    },
};
use pleochroma::color::metrics::{PatternFigures, TiltMeans, TiltWindow};
use pleochroma_cut_core::{
    MaterialSelection,
    explore::{PathFigures, ShapeFigures, TableUpFigures},
};

#[test]
fn the_sort_entries_map_to_their_orders() {
    assert_eq!(sort_for(0), TrialSort::Number);
    assert_eq!(sort_for(1), TrialSort::Figure(DeltaFigure::Brilliance));
    assert_eq!(sort_for(5), TrialSort::Figure(DeltaFigure::Yield));
    assert_eq!(sort_for(-1), TrialSort::Number);
    assert_eq!(sort_for(99), TrialSort::Number);
}

fn brilliance_cell(best: bool) -> TrialCell {
    TrialCell {
        figure: DeltaFigure::Brilliance,
        text: "20.6".to_owned(),
        change_text: "+1.8".to_owned(),
        tone: DeltaTone::Better,
        best,
        tooltip: String::new(),
    }
}

fn row(has_metrics: bool, material: &str) -> TrialRowView {
    TrialRowView {
        number: 3,
        label: "P1 40.75 \u{2192} 41.25".to_owned(),
        note: String::new(),
        origin: "Sweep",
        starred: false,
        material_key: material.to_owned(),
        comparable: has_metrics,
        has_metrics,
        cells: if has_metrics {
            vec![brilliance_cell(true)]
        } else {
            Vec::new()
        },
    }
}

#[test]
fn a_row_always_has_one_cell_per_column() {
    let scored = present::row_of(&row(true, "a"), "a");
    assert_eq!(scored.cells.len(), COLUMNS.len());
    let unscored = present::row_of(&row(false, "a"), "a");
    assert_eq!(unscored.cells.len(), COLUMNS.len());
    assert!(unscored.cells.iter().all(|cell| cell.tooltip == NOT_SCORED));
}

#[test]
fn the_columns_stay_the_fixed_five_and_leave_contrast_out() {
    assert_eq!(COLUMNS.len(), 5);
    assert!(!COLUMNS.contains(&DeltaFigure::Contrast));
    let mut scored = row(true, "a");
    scored.cells.push(TrialCell {
        figure: DeltaFigure::Contrast,
        text: "27.3".to_owned(),
        change_text: "+1.0".to_owned(),
        tone: DeltaTone::Same,
        best: false,
        tooltip: String::new(),
    });
    let view = present::row_of(&scored, "a");
    assert_eq!(
        view.cells.len(),
        COLUMNS.len(),
        "a Contrast cell in the logic row adds no column"
    );
}

#[test]
fn a_figure_in_the_design_s_material_keeps_its_tone_and_best_mark() {
    let view = present::row_of(&row(true, "a"), "a");
    let cell = &view.cells[0];
    assert_eq!((cell.tone, cell.best), (1, true));
    assert_eq!(cell.change_text, "+1.8");
    assert_eq!(cell.tooltip, "Best of the list.");
}

#[test]
fn a_figure_from_another_material_shows_grey_with_its_reason() {
    let view = present::row_of(&row(true, "a"), "b");
    let cell = &view.cells[0];
    assert_eq!(cell.tone, 0);
    assert!(
        !cell.best,
        "a figure of another material is not the best of this one"
    );
    assert_eq!(cell.change_text.len(), 0);
    assert_eq!(cell.tooltip, OTHER_MATERIAL);
    // The value itself is still shown.
    assert_eq!(cell.text, "20.6");
}

/// A trial of the same material that differs only in its Crystal Axis is greyed like any figure
/// scored under other conditions, with "another Crystal Axis" as its reason. Another material
/// greys with its own reason.
#[test]
fn a_figure_that_differs_only_in_its_crystal_axis_is_greyed_with_its_reason() {
    let material = crate::trials::material_key(&MaterialSelection {
        name: Some("Rutile".to_owned()),
        ..MaterialSelection::none()
    });
    let own = format!("{material};caxis=30.00/120.00");
    let now = format!("{material};caxis=45.00/0.00");

    let view = present::row_of(&row(true, &own), &now);
    let cell = &view.cells[0];
    assert_eq!((cell.tone, cell.best), (0, false));
    assert_eq!(cell.change_text, "");
    assert_eq!(cell.tooltip, OTHER_AXIS);
    assert_ne!(cell.tooltip, OTHER_MATERIAL);

    // No axis now against an axis then is a difference of the axis too.
    let plain = present::row_of(&row(true, &own), &material);
    assert_eq!(plain.cells[0].tooltip, OTHER_AXIS);

    // The same key says nothing; another material greys with its own reason.
    let same = present::row_of(&row(true, &own), &own);
    assert_eq!(same.cells[0].tooltip, "Best of the list.");
    let elsewhere = present::row_of(&row(true, &own), "beryl;caxis=30.00/120.00");
    assert_eq!(elsewhere.cells[0].tooltip, OTHER_MATERIAL);
    assert_eq!(elsewhere.cells[0].tone, 0);
}

#[test]
fn an_unknown_current_material_greys_nothing() {
    let view = present::row_of(&row(true, "a"), "");
    assert_eq!(view.cells[0].tone, 1);
}

/// Figures of some stone for the run groups; the numbers mean nothing.
fn run_figures(measured: bool) -> PathFigures {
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
            measured,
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

/// A trial of a Paths run shows its tilt group only from measured figures, and reads it against
/// the run's base only when the base was measured too.
#[test]
fn a_run_trial_shows_no_tilt_figures_that_are_placeholders() {
    let groups = |path: bool, base: bool| {
        run_groups(&RunFigures {
            path: run_figures(path),
            base: run_figures(base),
        })
    };
    let measured = groups(true, true);
    let unmeasured_path = groups(false, true);
    assert_eq!(unmeasured_path.len() + 1, measured.len());
    let tilt_title = measured[0].title.clone();
    assert!(
        unmeasured_path
            .iter()
            .all(|group| group.title != tilt_title)
    );

    let against_unmeasured_base = groups(true, false);
    assert_eq!(against_unmeasured_base[0].title, tilt_title);
    assert!(
        against_unmeasured_base[0]
            .rows
            .iter()
            .all(|row| row.change.is_empty()),
        "no change against a base that was not measured"
    );
    assert!(
        measured[0].rows.iter().any(|row| !row.change.is_empty()),
        "control: a measured base gives changes"
    );
}

/// A further path's trial reads from the staged opening stone. Two points stay within
/// the tilt band. Three clear it, even when the gain over the intermediate stone is two.
#[test]
fn further_trials_show_the_calibrated_change_from_the_opening_stone() {
    let stone = |brilliance| {
        let mut figures = run_figures(true);
        figures.tilt_means.brilliance = brilliance;
        figures
    };
    let opening = stone(70.0);
    let intermediate = stone(71.0);
    for (path, base, value, change) in [
        (72.0, &opening, "72.0 %", "same"),
        (73.0, &opening, "73.0 %", "+3.0"),
        (73.0, &intermediate, "73.0 %", "same"),
    ] {
        let groups = run_groups(&figures_against_open(&stone(path), base));
        let tilt = groups.iter().find(|group| group.title == "Rated tilt, to \u{b1}30\u{b0}")
            .expect("the measured trial keeps its own rating range");
        let row = tilt.rows.iter().find(|row| row.label == "Brilliance")
            .expect("the rated tilt group has brilliance");
        assert_eq!(row.value, value);
        assert_eq!(row.change, change, "{path} from {}", base.tilt_means.brilliance);
    }
}

/// The tilt averages of two rating ranges are printed without a change.
#[test]
fn tilt_averages_of_two_ranges_are_not_compared() {
    let tilt_group = |path_range: u16, base_range: u16, base_measured: bool, path_measured| {
        let mut path = run_figures(path_measured);
        path.tilt_rating_range_deg = path_range;
        let mut base = run_figures(base_measured);
        base.tilt_rating_range_deg = base_range;
        run_groups(&RunFigures { path, base })
            .into_iter()
            .find(|group| group.title.starts_with("Rated tilt"))
    };
    let rows = [(90, 30, true, false), (30, 30, true, true), (30, 30, false, false)];
    for (path_range, base_range, base_measured, compared) in rows {
        let group = tilt_group(path_range, base_range, base_measured, true)
            .expect("a measured path has a tilt group");
        assert_eq!(group.rows.len(), 3);
        for row in &group.rows {
            assert!(!row.value.is_empty(), "{}", row.label);
            assert_eq!(!row.change.is_empty(), compared, "{}", row.label);
        }
    }
    let wide = tilt_group(90, 30, true, true).expect("a tilt group");
    assert_eq!(wide.title, "Rated tilt, to \u{b1}90\u{b0}");
    assert!(tilt_group(30, 30, true, false).is_none());
}

/// The one trial of a list that holds `pattern`, scored.
fn trial_with(pattern: Option<TrialPattern>) -> Trial {
    let mut list = TrialList::new();
    let number = list.push(TrialDraft {
        design: rbc(),
        solved: None,
        metrics: Some(figures(52.0, 4.0)),
        material_key: "diamond".to_owned(),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::Manual,
    });
    if let Some(pattern) = pattern {
        assert!(list.set_pattern(number, pattern));
    }
    list.get(number).expect("the trial is kept").clone()
}

#[test]
fn a_pattern_that_is_out_of_date_is_hidden_without_a_copy() {
    let has_pattern_group = |block: &FiguresBlock| {
        block
            .groups
            .iter()
            .any(|group| group.title == PATTERN_CAPTION)
    };
    let measured = trial_with(Some(TrialPattern::Measured(Box::new(MeasuredPattern {
        trial: PatternFigures::default(),
        baseline: None,
    }))));
    let hidden = present::figures_block(&measured, None, None, None);
    assert!(hidden.pattern_missing);
    assert!(!has_pattern_group(&hidden));
    let shown = present::figures_block(&measured, None, None, measured.pattern.as_ref());
    assert!(!shown.pattern_missing);
    assert!(has_pattern_group(&shown));

    let run = RunFigures {
        path: run_figures(true),
        base: run_figures(true),
    };
    let expected = run_groups(&run);
    let of_run = trial_with(Some(TrialPattern::Run(Box::new(run))));
    let block = present::figures_block(&of_run, None, None, of_run.pattern.as_ref());
    assert!(!block.pattern_missing);
    assert_eq!(block.groups, expected);

    let none = trial_with(None);
    assert!(present::figures_block(&none, None, None, none.pattern.as_ref()).pattern_missing);

    assert!(!include_str!("../book/view.rs").contains("trial.clone()"));
}

#[test]
fn a_run_trial_is_headed_by_the_design_it_started_from() {
    let mut list = TrialList::new();
    let draft = || TrialDraft {
        design: rbc(),
        solved: None,
        metrics: None,
        material_key: "diamond".to_owned(),
        design_epoch: 1,
        label: String::new(),
        origin: TrialOrigin::PathCandidate,
    };
    let number = list.push(draft());
    let heading = |list: &TrialList, number: u32| {
        present::figures_block(
            list.get(number).expect("kept"),
            None,
            None,
            list.get(number).and_then(|trial| trial.pattern.as_ref()),
        )
        .against
    };
    let run = RunFigures {
        path: run_figures(true),
        base: run_figures(true),
    };
    assert!(list.set_pattern(number, TrialPattern::Run(Box::new(run))));
    assert_eq!(heading(&list, number), "VS START");
    let measured = MeasuredPattern {
        trial: PatternFigures::default(),
        baseline: None,
    };
    assert!(list.set_pattern(number, TrialPattern::Measured(Box::new(measured))));
    assert_eq!(heading(&list, number), "VS BASELINE");
    let plain = list.push(draft());
    assert_eq!(heading(&list, plain), "VS BASELINE");
}

/// The material part of a key ignores the orientation and reads the same with or without it.
#[test]
fn the_material_part_of_a_key_ignores_the_axis() {
    assert_eq!(trial_material_part("x;caxis=1.00/2.00"), "x");
    assert_eq!(trial_material_part("x"), "x");
}
