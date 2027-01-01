//! Figure, chart and CSV coverage for angle sweeps.

use super::*;
use crate::sweep::test_support::{figures, figures_with_aset, near};

fn row(angle_deg: f64, is_current: bool, metrics: Option<RowMetrics>) -> SweepRow {
    SweepRow {
        angle_deg,
        is_current,
        metrics,
        notes: Vec::new(),
    }
}

fn outcome_of(rows: Vec<SweepRow>, tilt_average: bool) -> SweepOutcome {
    SweepOutcome {
        tier: 0,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: rows.len(),
        cancelled: false,
        tilt_average,
        rows,
    }
}

// --- the figures, the best rows, the CSV ---------------------------------------------

#[test]
fn the_best_rows_are_marked_per_figure_among_the_valid_ones() {
    let rows = vec![
        row(40.0, false, Some(figures(70.0, 5.0))),
        row(41.0, true, Some(figures(80.0, 3.0))),
        row(42.0, false, None),
        row(43.0, false, Some(figures(80.001, 9.0))),
    ];
    let flags = best_flags(&rows);
    assert_eq!(flags.len(), 4);
    assert!(
        flags[1].get(SweepMetric::Brilliance),
        "the highest brilliance"
    );
    assert!(
        flags[3].get(SweepMetric::Brilliance),
        "a tie at two decimals is a tie"
    );
    assert!(!flags[0].get(SweepMetric::Brilliance));
    assert!(
        flags[1].get(SweepMetric::Windowing),
        "the lowest windowing is the best"
    );
    assert!(!flags[0].get(SweepMetric::Windowing) && !flags[3].get(SweepMetric::Windowing));
    assert_eq!(
        flags[2],
        BestFlags::default(),
        "an invalid row is never best"
    );
    // Extinction is 10 in every valid row: nothing stands out.
    assert!(
        !flags[0].get(SweepMetric::Extinction)
            && !flags[1].get(SweepMetric::Extinction)
            && !flags[3].get(SweepMetric::Extinction)
    );
    assert!(flags[1].get(SweepMetric::Brilliance));
    assert!(!flags[0].get(SweepMetric::Windowing));
}

#[test]
fn the_metrics_know_their_columns_and_direction() {
    assert_eq!(SweepMetric::ALL.len(), 10);
    for (index, metric) in SweepMetric::ALL.into_iter().enumerate() {
        assert_eq!(metric.index(), index);
        assert_eq!(SweepMetric::from_index(index), Some(metric));
    }
    assert_eq!(SweepMetric::from_index(9), Some(SweepMetric::Contrast));
    assert_eq!(SweepMetric::from_index(10), None);
    assert!(SweepMetric::Brilliance.higher_is_better());
    assert!(!SweepMetric::Windowing.higher_is_better());
    assert!(!SweepMetric::TiltExtinction.higher_is_better());
    assert!(SweepMetric::TiltBrilliance.is_tilt() && !SweepMetric::Yield.is_tilt());
    let valid = row(41.0, true, Some(figures(80.0, 3.0)));
    assert_eq!(SweepMetric::Brilliance.cell_text(&valid), "80.00");
    assert_eq!(SweepMetric::Yield.cell_text(&valid), "40.00");
    assert_eq!(SweepMetric::TiltBrilliance.cell_text(&valid), "-");
    assert_eq!(
        SweepMetric::Brilliance.cell_text(&row(1.0, false, None)),
        "-"
    );
}

#[test]
fn the_csv_has_a_header_fixed_precision_and_quotes_where_needed() {
    let mut refused = row(-40.0, false, None);
    refused.notes.push("It does not close, sorry".to_owned());
    let mut outcome = outcome_of(
        vec![row(-41.0, true, Some(figures(80.0, 3.0))), refused],
        false,
    );
    outcome.tier_name = "Pavilion \"main\", 1".to_owned();

    let csv = sweep_csv(&outcome);
    let lines: Vec<&str> = csv.split("\r\n").collect();
    assert_eq!(lines.len(), 4, "{csv:?}");
    assert_eq!(lines[3], "", "the last line ends with a line break");
    assert_eq!(
        lines[0],
        "tier,angle_deg,current,valid,brilliance_pct,windowing_pct,extinction_pct,\
         fire_index,scintillation_pct,yield_pct,problem_facets,notes,contrast,aset_red_pct,\
         aset_green_pct,aset_blue_pct,aset_dark_pct,aset_leak_pct,aset_lost_pct,figure_model"
    );
    let tier = "\"Pavilion \"\"main\"\", 1\"";
    // The rows carry the stored negative angles; the file shows magnitudes, like the table.
    assert_eq!(
        lines[1],
        format!(
            "{tier},41.0000,yes,yes,80.0000,3.0000,10.0000,20.0000,30.0000,40.0000,0,{},2",
            ",".repeat(7)
        )
    );
    // Six empty figures, an empty warning count, then the quoted note, seven empty appended
    // columns and the figure model.
    assert_eq!(
        lines[2],
        format!(
            "{tier},40.0000,no,no{}\"It does not close, sorry\"{},2",
            ",".repeat(8),
            ",".repeat(7)
        )
    );
}

#[test]
fn the_csv_uses_a_point_and_adds_the_tilt_columns_only_when_asked() {
    let mut with_tilt = figures(80.5, 3.25);
    with_tilt.tilt = Some(TiltAverages {
        brilliance_pct: 61.5,
        windowing_pct: 12.25,
        extinction_pct: 26.0,
    });
    let csv = sweep_csv(&outcome_of(vec![row(-41.0, true, Some(with_tilt))], true));
    let lines: Vec<&str> = csv.lines().collect();
    assert!(
        lines[0].contains("yield_pct,tilt_brilliance_pct,tilt_windowing_pct,tilt_extinction_pct,"),
        "{}",
        lines[0]
    );
    assert!(lines[1].contains("80.5000,3.2500"), "{}", lines[1]);
    assert!(lines[1].contains("61.5000,12.2500,26.0000"), "{}", lines[1]);
    assert!(!lines[1].contains("80,5"));
    let plain = sweep_csv(&outcome_of(vec![row(-41.0, true, Some(with_tilt))], false));
    assert!(!plain.contains("tilt_"));
    // A sweep with no rows is the header alone.
    assert_eq!(sweep_csv(&outcome_of(Vec::new(), false)).lines().count(), 1);
}

#[test]
fn contrast_is_the_last_figure_and_the_older_ones_keep_their_positions() {
    use SweepMetric::{
        Brilliance, Contrast, Extinction, Fire, Scintillation, TiltBrilliance, TiltExtinction,
        TiltWindowing, Windowing, Yield,
    };
    assert_eq!(
        SweepMetric::ALL,
        [
            Brilliance,
            Windowing,
            Extinction,
            Fire,
            Scintillation,
            Yield,
            TiltBrilliance,
            TiltWindowing,
            TiltExtinction,
            Contrast,
        ]
    );
    assert_eq!(Contrast.index(), 9);
    assert!(Contrast.higher_is_better() && !Contrast.is_tilt());
    assert_eq!(Contrast.label(), "Contrast");
    assert_eq!(Contrast.column_title(), "Contrast");
    assert_eq!(Contrast.csv_name(), "contrast");
    assert_eq!(Contrast.unit(), "");
    let measured = row(41.0, true, Some(figures_with_aset(80.0, 3.0, 27.5)));
    assert_eq!(Contrast.cell_text(&measured), "27.50");
    let unmeasured = row(41.0, true, Some(figures(80.0, 3.0)));
    assert_eq!(Contrast.cell_text(&unmeasured), "-");
}

#[test]
fn the_best_contrast_is_the_highest_one() {
    let rows = vec![
        row(40.0, false, Some(figures_with_aset(70.0, 5.0, 20.0))),
        row(41.0, true, Some(figures_with_aset(70.0, 5.0, 35.0))),
        row(42.0, false, Some(figures(70.0, 5.0))),
    ];
    let flags = best_flags(&rows);
    assert!(
        !flags[0].get(SweepMetric::Contrast)
            && flags[1].get(SweepMetric::Contrast)
            && !flags[2].get(SweepMetric::Contrast)
    );
    assert!(flags[1].get(SweepMetric::Contrast));
}

/// Fails when a column before the appended ones moves, or a line of the file does not name
/// the figure model its numbers belong to.
#[test]
fn the_csv_writes_contrast_the_zone_shares_and_the_model_after_the_notes() {
    let outcome = outcome_of(
        vec![row(-41.0, true, Some(figures_with_aset(80.0, 3.0, 27.5)))],
        false,
    );
    let csv = sweep_csv(&outcome);
    let lines: Vec<&str> = csv.lines().collect();
    let header: Vec<&str> = lines[0].split(',').collect();
    assert_eq!(
        header[header.len() - 10..header.len() - 8],
        ["problem_facets", "notes"]
    );
    assert_eq!(
        header[header.len() - 8..],
        [
            "contrast",
            "aset_red_pct",
            "aset_green_pct",
            "aset_blue_pct",
            "aset_dark_pct",
            "aset_leak_pct",
            "aset_lost_pct",
            "figure_model",
        ]
    );
    assert_eq!(header.iter().filter(|name| **name == "contrast").count(), 1);
    assert!(
        lines[1].ends_with(",0,,27.5000,44.0000,19.0000,16.0000,21.0000,9.0000,12.0000,2"),
        "{}",
        lines[1]
    );
}

// --- the chart -----------------------------------------------------------------------

fn three_rows() -> Vec<SweepRow> {
    vec![
        row(10.0, false, Some(figures(50.0, 1.0))),
        row(20.0, true, Some(figures(100.0, 3.0))),
        row(30.0, false, Some(figures(75.0, 2.0))),
    ]
}

#[test]
fn a_line_is_scaled_to_its_own_range_inside_the_margins() {
    let rows = three_rows();
    assert_eq!(
        chart_path(&rows, SweepMetric::Brilliance),
        "M 2.00 94.00 L 50.00 6.00 L 98.00 50.00"
    );
    // Windowing is lower-is-better but the line still just follows the value.
    assert_eq!(
        chart_path(&rows, SweepMetric::Windowing),
        "M 2.00 94.00 L 50.00 6.00 L 98.00 50.00"
    );
}

#[test]
fn a_constant_figure_is_a_line_across_the_middle() {
    let rows = three_rows();
    assert_eq!(
        chart_path(&rows, SweepMetric::Extinction),
        "M 2.00 50.00 L 50.00 50.00 L 98.00 50.00"
    );
}

#[test]
fn an_invalid_row_breaks_the_line_and_a_missing_figure_draws_nothing() {
    let mut rows = three_rows();
    rows[1].metrics = None;
    assert_eq!(
        chart_path(&rows, SweepMetric::Brilliance),
        "M 1.20 94.00 L 2.80 94.00 M 97.20 6.00 L 98.80 6.00",
        "the two valid rows become short level ticks"
    );
    assert_eq!(chart_path(&rows, SweepMetric::TiltBrilliance), "");
    assert_eq!(chart_path(&[], SweepMetric::Brilliance), "");
}

#[test]
fn a_lone_point_is_drawn_as_a_tick() {
    let mut rows = three_rows();
    rows[1].metrics = None;
    assert_eq!(
        chart_path(&rows, SweepMetric::Brilliance),
        "M 1.20 94.00 L 2.80 94.00 M 97.20 6.00 L 98.80 6.00"
    );
    // A sweep whose only valid row is the middle one: a single tick in the middle.
    let mut middle_only = three_rows();
    middle_only[0].metrics = None;
    middle_only[2].metrics = None;
    assert_eq!(
        chart_path(&middle_only, SweepMetric::Brilliance),
        "M 49.20 50.00 L 50.80 50.00"
    );
    // A run of two keeps its line, and a lone point after a gap becomes a tick.
    let mixed = vec![
        row(10.0, false, Some(figures(50.0, 1.0))),
        row(20.0, false, Some(figures(100.0, 3.0))),
        row(30.0, false, None),
        row(40.0, false, Some(figures(75.0, 2.0))),
    ];
    assert_eq!(
        chart_path(&mixed, SweepMetric::Brilliance),
        "M 2.00 94.00 L 34.00 6.00 M 97.20 50.00 L 98.80 50.00"
    );
}

#[test]
fn rows_sit_on_the_x_axis_by_angle_and_the_pointer_finds_the_nearest() {
    let rows = three_rows();
    assert!(near(chart_x_percent(&rows, 0), 2.0));
    assert!(near(chart_x_percent(&rows, 1), 50.0));
    assert!(near(chart_x_percent(&rows, 2), 98.0));
    assert!(near(chart_x_percent(&rows, 9), 50.0));
    assert_eq!(current_x_percent(&rows), Some(50.0));
    assert_eq!(current_x_percent(&[row(1.0, false, None)]), None);
    assert!(near(chart_x_percent(&rows[..1], 0), 50.0));

    // A pavilion sweep stores negative angles, flattest first: the axis still runs from
    // the flattest on the left to the steepest on the right.
    let pavilion = vec![
        row(-40.0, false, Some(figures(50.0, 1.0))),
        row(-41.0, true, Some(figures(100.0, 3.0))),
        row(-42.0, false, Some(figures(75.0, 2.0))),
    ];
    assert!(near(chart_x_percent(&pavilion, 0), 2.0));
    assert!(near(chart_x_percent(&pavilion, 1), 50.0));
    assert!(near(chart_x_percent(&pavilion, 2), 98.0));
    assert_eq!(
        chart_path(&pavilion, SweepMetric::Brilliance),
        "M 2.00 94.00 L 50.00 6.00 L 98.00 50.00"
    );
    assert_eq!(nearest_row(&pavilion, 0.9), Some(2));

    assert_eq!(nearest_row(&rows, 0.0), Some(0));
    assert_eq!(nearest_row(&rows, 0.2), Some(0));
    assert_eq!(nearest_row(&rows, 0.3), Some(1));
    assert_eq!(nearest_row(&rows, 0.5), Some(1));
    assert_eq!(nearest_row(&rows, 1.0), Some(2));
    assert_eq!(nearest_row(&rows, 7.0), Some(2));
    assert_eq!(nearest_row(&[], 0.5), None);
}

/// A pointer over a gap (a missing sample between two rows) finds no row: the figures of a
/// neighbour do not stand in for a sample that is not there. A row that is only not valid is
/// still found (it says why).
#[test]
fn the_pointer_over_a_missing_sample_finds_no_row() {
    let rows = vec![
        row(40.0, false, Some(figures(70.0, 5.0))),
        row(40.5, false, Some(figures(71.0, 5.0))),
        // 41.0 is missing from the chart.
        row(41.5, false, Some(figures(73.0, 5.0))),
        row(42.0, false, None),
    ];
    // x of 41.0 is 2 + 96 / 2 = 50 percent: right in the gap.
    assert_eq!(nearest_row(&rows, 0.5), None);
    assert_eq!(nearest_row(&rows, 0.0), Some(0));
    assert_eq!(nearest_row(&rows, 1.0 / 3.0), Some(1));
    assert_eq!(nearest_row(&rows, 2.0 / 3.0), Some(2));
    assert_eq!(nearest_row(&rows, 1.0), Some(3), "not valid, still a row");
}

/// With dense rows (half a step is narrower than the 2 percent plot margin, as
/// `sweep/dialog/state.rs` hover uses it) the pointer over the margin on either side
/// still finds the end row, so the end rows can be hovered at their edge. A gap inside the
/// plot still finds no row.
#[test]
fn the_plot_margins_belong_to_the_end_rows_of_a_dense_chart() {
    let dense: Vec<SweepRow> = (0..120)
        .map(|step| {
            row(
                f64::from(step).mul_add(0.05, 40.0),
                false,
                Some(figures(70.0, 5.0)),
            )
        })
        .collect();
    assert_eq!(nearest_row(&dense, 0.0), Some(0));
    assert_eq!(nearest_row(&dense, 0.01), Some(0));
    assert_eq!(nearest_row(&dense, 1.0), Some(119));
    assert_eq!(nearest_row(&dense, 0.99), Some(119));
    assert!(
        nearest_row(&dense, 0.5).is_some(),
        "inside the plot every pointer finds a row"
    );
    let mut gapped = dense;
    gapped.drain(58..=62);
    // Rows 57 and 63 now neighbour each other; row 60 sat at 2 + 96 * 60 / 119 percent.
    assert_eq!(
        nearest_row(&gapped, 0.504),
        None,
        "a gap inside the plot stays a gap"
    );
}

#[test]
fn the_readout_names_the_angle_the_figures_and_why_a_row_is_not_valid() {
    let mut rows = three_rows();
    let metrics = [SweepMetric::Brilliance, SweepMetric::Windowing];
    assert_eq!(
        hover_text(&rows, 1, &metrics),
        "20.00\u{b0} (current): Brilliance 100.00 %, Windowing 3.00 %"
    );
    assert_eq!(hover_text(&rows, 0, &[]), "10.00\u{b0}");
    rows[2].metrics = None;
    rows[2].notes.push("It does not close.".to_owned());
    assert_eq!(
        hover_text(&rows, 2, &metrics),
        "30.00\u{b0}: not valid - It does not close."
    );
    assert_eq!(hover_text(&rows, 9, &metrics), "");
    // A pavilion row stores -41 and reads 41.
    let pavilion = vec![row(-41.0, true, Some(figures(80.0, 3.0)))];
    assert_eq!(
        hover_text(&pavilion, 0, &metrics),
        "41.00\u{b0} (current): Brilliance 80.00 %, Windowing 3.00 %"
    );
    assert_eq!(
        series_range_text(&rows, SweepMetric::Brilliance),
        "Brilliance 50.00 to 100.00 %"
    );
    assert_eq!(
        series_range_text(&rows, SweepMetric::Fire),
        "Fire 20.00 to 20.00 %"
    );
    assert_eq!(
        series_range_text(&rows, SweepMetric::TiltBrilliance),
        "Tilt Brilliance: no values"
    );
}
