//! Figure rows with "same", the groups of the detail page, the picture pose and the sheet changes.

mod sheet;

use super::{brilliant, culet_params, figures, path_of, result_of};
use crate::{
    explore_view::{cards::card_view, text::effect_sentence},
    explore_view::figures::{
        FigureInputs, FigureRowView, FigureSpec, RegionBarView, RegionSplit, RockedPose,
        SheetChangeTag, brilliance_spec, cost_spec, figure_groups, rated_tilt_spec, region_bars,
        rocked_pose, sheet_change_rows, table_up_specs, target_figure,
    },
    figure_change::{
        BRILLIANCE_NOISE_POINTS, CONTRAST_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
        PATTERN_NOISE_POINTS, SCINTILLATION_NOISE_POINTS, SHAPE_NOISE_POINTS, TILT_NOISE_POINTS,
        WINDOWING_NOISE_POINTS, YIELD_NOISE_POINTS, fire_band,
    },
    live_deltas::DeltaTone,
    metric_deltas::{DeltaMetric, Tone, judge},
};
use pleochroma::color::metrics::{AsetAreaShares, AxisProfile, TiltWindow};
use pleochroma_cut_core::explore::{
    ExploreResult, GuardedFigure, Path, PathFigures, Region, Weakness, WeaknessKind, WeaknessValue,
};

fn row<'a>(
    groups: &'a [crate::explore_view::figures::FigureGroupView],
    title: &str,
    label: &str,
) -> &'a crate::explore_view::figures::FigureRowView {
    groups
        .iter()
        .find(|group| group.title == title)
        .and_then(|group| group.rows.iter().find(|row| row.label == label))
        .expect("the row exists")
}

#[test]
fn the_picture_numbers_are_shared() {
    use crate::explore_view::figures::{SOLID_EDGE, TRACE_EDGE, TRACE_SPP};
    // The desktop's start values: a traced picture is 256 px square at 24 samples per pixel,
    // and the solid stand-in raster is 200 px square.
    assert_eq!(TRACE_EDGE, 256);
    assert_eq!(SOLID_EDGE, 200);
    assert_eq!(TRACE_SPP, 24);
}

#[test]
fn a_change_inside_the_noise_band_is_the_word_same() {
    let mut base = figures();
    let mut path = figures();
    base.table_up.windowing_pct = 12.0;
    path.table_up.brilliance_pct = 90.5;
    path.table_up.windowing_pct = 5.0;
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    let brilliance = row(&groups, "Table up", "Brilliance");
    assert_eq!(brilliance.change, "same");
    assert_eq!(brilliance.tone, DeltaTone::Same);
    let windowing = row(&groups, "Table up", "Windowing");
    assert_eq!(windowing.change, "\u{2212}7.0");
    assert_eq!(windowing.tone, DeltaTone::Better);
    assert_eq!(windowing.base, "12.0");
    assert_eq!(windowing.path, "5.0");
}

/// The table-up and tilt groups of a stone with no geometry hold no rows (the figures are
/// placeholders) and say so, whichever side was not measured.
#[test]
fn placeholder_figures_are_not_shown_as_rows() {
    let measured = figures();
    let mut placeholder = figures();
    placeholder.table_up.measured = false;
    placeholder.table_up.fire_and_scintillation_measured = false;
    for (base, path) in [(&measured, &placeholder), (&placeholder, &measured)] {
        let groups = figure_groups(&FigureInputs {
            base,
            path,
            display_range_deg: 90,
            base_wide: None,
            path_wide: None,
        });
        let table_up = groups.iter().find(|group| group.title == "Table up");
        let table_up = table_up.expect("the group is kept");
        assert_eq!(table_up.rows, [] as [FigureRowView; 0]);
        assert_eq!(
            table_up.note,
            crate::explore_view::figures::NOT_MEASURED_NOTE
        );
        let tilt = groups
            .iter()
            .find(|group| group.title.starts_with("Rated tilt"))
            .expect("the group is kept");
        assert_eq!(tilt.rows, [] as [FigureRowView; 0]);
        assert!(groups.iter().all(|group| !group.measuring));
    }
    let groups = figure_groups(&FigureInputs {
        base: &measured,
        path: &figures(),
        display_range_deg: 30,
        base_wide: None,
        path_wide: None,
    });
    assert_ne!(row(&groups, "Table up", "Brilliance").path, "");
}

#[test]
fn the_two_tilt_groups_are_captioned_apart() {
    let base = figures();
    let mut path = figures();
    path.tilt_means.brilliance = 73.5;
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    let titles: Vec<&str> = groups.iter().map(|group| group.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Table up",
            "Rocked",
            "Rated tilt, to \u{b1}30\u{b0}",
            "Tilt average to \u{b1}90\u{b0}",
            "Stone"
        ]
    );
    let rated = &groups[2];
    assert_eq!(rated.note, "What this run rated the paths on.");
    assert_eq!(rated.rows[0].change, "+3.5");
    // The window holds 30 degrees only: the displayed group waits for the trace.
    let displayed = &groups[3];
    assert!(displayed.measuring);
    assert_eq!(
        displayed.rows,
        [] as [crate::explore_view::figures::FigureRowView; 0]
    );
    assert_eq!(
        displayed.note,
        "Your Tilt Average Range in Preferences. Not used to rate the paths."
    );
}

#[test]
fn equal_ranges_leave_out_the_displayed_group() {
    let base = figures();
    let path = figures();
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 30,
        base_wide: None,
        path_wide: None,
    });
    assert!(
        groups
            .iter()
            .all(|group| !group.title.starts_with("Tilt average"))
    );
    let rated = groups
        .iter()
        .find(|group| group.title.starts_with("Rated tilt"))
        .expect("the rated group");
    assert_eq!(
        rated.note,
        "What this run rated the paths on. Your Tilt Average Range is the same."
    );
}

#[test]
fn a_displayed_range_inside_the_window_needs_no_trace() {
    let axis = AxisProfile {
        brilliance: [60.0; 181],
        extinction: [5.0; 181],
        windowing: [10.0; 181],
        measured: true,
        extras: None,
    };
    let window = TiltWindow {
        max_tilt_deg: 30,
        axes: vec![axis; 4],
    };
    let mut base = figures();
    base.tilt = window.clone();
    let mut path = figures();
    path.tilt = window;
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 15,
        base_wide: None,
        path_wide: None,
    });
    let displayed = groups
        .iter()
        .find(|group| group.title == "Tilt average to \u{b1}15\u{b0}")
        .expect("the displayed group");
    assert!(!displayed.measuring);
    assert_eq!(displayed.rows[0].path, "60.0");
}

#[test]
fn the_chip_figure_of_the_viewers_reflection_has_its_exact_text() {
    let mut base = figures();
    let mut path = figures();
    base.pattern.center.observer_pct = 37.0;
    path.pattern.center.observer_pct = 6.0;
    let spec = target_figure(WeaknessKind::ViewerReflection, Region::Center, &base, &path)
        .expect("the figure exists");
    assert_eq!(spec.value_text(spec.path), "6 %");
    assert_eq!(spec.change_text(), "\u{2212}31");
    assert_eq!(spec.tone(), DeltaTone::Better);
}

#[test]
fn a_figure_that_rounds_to_zero_reads_zero_not_minus_zero() {
    let mut base = figures();
    let mut path = figures();
    base.pattern.center.zone_evenness = -0.003;
    path.pattern.center.zone_evenness = 0.5;
    let spec = target_figure(WeaknessKind::OneNoteCenter, Region::Center, &base, &path)
        .expect("the figure exists");
    assert_eq!(spec.value_text(spec.base), "0");
    assert_eq!(spec.value_text(-12.0), "-12");
    assert_eq!(spec.value_text(spec.path), "50");
}

#[test]
fn region_bars_follow_the_three_regions() {
    let base = figures();
    let mut path = figures();
    path.pattern.mid.observer_pct = 9.0;
    let bars = region_bars(&base, &path);
    assert_eq!(
        bars.iter().map(|bar| bar.region).collect::<Vec<_>>(),
        vec!["Center", "Mid", "Rim"]
    );
    assert!((bars[1].path.reflection - 9.0).abs() < f32::EPSILON);
}

#[test]
fn region_bars_carry_both_sides_of_every_region() {
    let mut base = figures();
    let mut path = figures();
    base.pattern.center.lit_pct = 61.0;
    base.pattern.center.observer_pct = 12.0;
    base.pattern.center.dark_pct = 27.0;
    path.pattern.center.lit_pct = 70.0;
    path.pattern.center.observer_pct = 8.0;
    path.pattern.center.dark_pct = 22.0;
    base.pattern.mid.lit_pct = 50.0;
    base.pattern.mid.observer_pct = 5.0;
    base.pattern.mid.dark_pct = 45.0;
    path.pattern.mid.lit_pct = 55.0;
    path.pattern.mid.observer_pct = 4.0;
    path.pattern.mid.dark_pct = 41.0;
    base.pattern.rim.lit_pct = 40.0;
    base.pattern.rim.observer_pct = 3.0;
    base.pattern.rim.dark_pct = 57.0;
    path.pattern.rim.lit_pct = 44.0;
    path.pattern.rim.observer_pct = 2.0;
    path.pattern.rim.dark_pct = 54.0;
    let split = |bright: f32, reflection: f32, dark: f32| RegionSplit {
        bright,
        reflection,
        dark,
    };
    assert_eq!(
        region_bars(&base, &path),
        vec![
            RegionBarView {
                region: "Center",
                base: split(61.0, 12.0, 27.0),
                path: split(70.0, 8.0, 22.0),
            },
            RegionBarView {
                region: "Mid",
                base: split(50.0, 5.0, 45.0),
                path: split(55.0, 4.0, 41.0),
            },
            RegionBarView {
                region: "Rim",
                base: split(40.0, 3.0, 57.0),
                path: split(44.0, 2.0, 54.0),
            },
        ]
    );
}

#[test]
fn the_rocked_picture_takes_the_pose_that_differs_most() {
    let flat = AxisProfile {
        brilliance: [60.0; 181],
        extinction: [5.0; 181],
        windowing: [10.0; 181],
        measured: true,
        extras: None,
    };
    let base_window = TiltWindow {
        max_tilt_deg: 30,
        axes: vec![flat; 4],
    };
    let mut base = figures();
    base.tilt = base_window;
    let mut path = figures();
    // Only axis 2, +10 degrees, differs.
    let mut axes = vec![
        AxisProfile {
            brilliance: [60.0; 181],
            extinction: [5.0; 181],
            windowing: [10.0; 181],
            measured: true,
            extras: None,
        };
        4
    ];
    axes[2].brilliance[100] = 40.0;
    path.tilt = TiltWindow {
        max_tilt_deg: 30,
        axes,
    };
    assert_eq!(
        rocked_pose(&base, &path),
        RockedPose {
            axis: 2,
            tilt_deg: 10
        }
    );
    // Without entries the first pose is used.
    assert_eq!(rocked_pose(&figures(), &figures()), RockedPose::FIRST);
}

/// Index zero of a changed tier prints as the gear's tooth count in the "What changes on the
/// sheet" rows, as on the printed sheet, never as `00`.
#[test]
fn the_sheet_change_rows_print_index_zero_as_the_tooth_count() {
    let mut base = brilliant();
    let mut path = brilliant();
    for design in [&mut base, &mut path] {
        let crown = design
            .tiers
            .iter_mut()
            .find(|tier| tier.name == "Crown Main")
            .expect("the brilliant has a Crown Main");
        crown.indices = vec![0.0, 24.0, 48.0, 72.0];
    }
    path.tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the brilliant has a Crown Main")
        .angle_deg = 37.0;
    let gear = base.meta.gear_teeth_abs();
    assert_eq!(gear, 96, "the premise: a 96 gear");
    let rows = sheet_change_rows(&base, &path);
    let changed = rows
        .iter()
        .find(|row| row.name == "Crown Main")
        .expect("the crown main changed");
    assert_eq!(changed.from, "34.50\u{b0} 96-24-48-72");
    assert_eq!(changed.to, "37.00\u{b0} 96-24-48-72");
}

#[test]
fn a_steeper_crown_shows_as_a_changed_tier_on_the_sheet() {
    let base = brilliant();
    let mut path = brilliant();
    path.tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the brilliant has a Crown Main")
        .angle_deg = 37.0;
    let rows = sheet_change_rows(&base, &path);
    let changed = rows
        .iter()
        .find(|row| row.name == "Crown Main")
        .expect("the crown main changed");
    assert_eq!(changed.tag, SheetChangeTag::Changed);
    assert!(changed.from.starts_with("34.50"), "{}", changed.from);
    assert!(changed.to.starts_with("37.00"), "{}", changed.to);
    assert_ne!(changed.meets, "");
    assert_eq!(
        sheet_change_rows(&base, &base),
        [] as [crate::explore_view::figures::SheetChangeRowView; 0]
    );
}

#[test]
fn the_chip_favors_yield_only_when_both_yields_are_measured() {
    let mut base = figures();
    let mut path = figures();
    base.shape.depth_pct = Some(63.0);
    path.shape.depth_pct = Some(59.0);
    path.shape.volumetric_yield = Some(0.25);
    let chip = |base: &pleochroma_cut_core::explore::PathFigures| {
        target_figure(WeaknessKind::YieldOrDepth, Region::Face, base, &path)
            .expect("both sides have depths")
    };
    let depth = chip(&base);
    assert_eq!(depth.label, "Depth");
    assert_eq!(depth.value_text(depth.path), "59.0 %");
    assert_eq!(depth.tone(), DeltaTone::Better);

    base.shape.volumetric_yield = Some(0.5);
    let yield_spec = chip(&base);
    assert_eq!(yield_spec.label, "Yield");
    assert_eq!(yield_spec.value_text(yield_spec.path), "25.0 %");
    assert_eq!(yield_spec.tone(), DeltaTone::Worse);
}

/// The Yield row prints the difference of the two percentages, not the relative change.
#[test]
fn the_yield_row_changes_in_points_as_the_manual_says() {
    let mut base = figures();
    let mut path = figures();
    base.shape.volumetric_yield = Some(0.30);
    path.shape.volumetric_yield = Some(0.27);
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    let lower = row(&groups, "Stone", "Yield");
    assert_eq!(lower.base, "30.0 %");
    assert_eq!(lower.path, "27.0 %");
    assert_eq!(lower.change, "\u{2212}3.0");
    assert_eq!(lower.tone, DeltaTone::Worse);

    path.shape.volumetric_yield = Some(0.3005);
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    assert_eq!(row(&groups, "Stone", "Yield").change, "same");
}

#[test]
fn the_figures_doc_names_points_for_the_yield() {
    let doc = include_str!("../figures.rs");
    assert!(!doc.contains("relative percent"), "the yield is in points");
    assert!(doc.contains("the yield included"), "{doc}");
}

/// The zone shares of a traced table-up pass with the given Contrast and nothing else.
fn aset(contrast: f32) -> AsetAreaShares {
    AsetAreaShares {
        red_pct: 0.0,
        green_pct: 0.0,
        blue_pct: 0.0,
        leak_pct: 0.0,
        lost_pct: 0.0,
        contrast,
    }
}

/// The band of the spec labelled `label`.
fn band_of(specs: &[FigureSpec], label: &str) -> f64 {
    specs
        .iter()
        .find(|spec| spec.label == label)
        .expect("the figure has a spec")
        .band
}

/// The target figure of `kind` at the detector's usual center region.
fn center_target(kind: WeaknessKind, base: &PathFigures, path: &PathFigures) -> FigureSpec {
    target_figure(kind, Region::Center, base, path).expect("the figure exists")
}

#[test]
fn contrast_prints_one_decimal_and_its_own_band() {
    let mut base = figures();
    let mut path = figures();
    base.table_up.aset = Some(aset(2.0));
    path.table_up.aset = Some(aset(3.4));
    let spec = center_target(WeaknessKind::LowContrast, &base, &path);
    assert_eq!(spec.value_text(spec.path), "3.4");
    assert_eq!(spec.change_text(), "same");
    assert_eq!(spec.tone(), DeltaTone::Same);
    path.table_up.aset = Some(aset(7.0));
    let edge = center_target(WeaknessKind::LowContrast, &base, &path);
    assert_eq!(edge.change_text(), "same");
    path.table_up.aset = Some(aset(8.5));
    let spec = center_target(WeaknessKind::LowContrast, &base, &path);
    assert_eq!(spec.value_text(spec.path), "8.5");
    assert_eq!(spec.change_text(), "+6.5");
    assert_eq!(spec.tone(), DeltaTone::Better);
}

#[test]
fn explore_and_the_compare_window_judge_brilliance_alike() {
    let base = figures();
    let mut path = figures();
    path.table_up.brilliance_pct = 85.5;
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    let brilliance = row(&groups, "Table up", "Brilliance");
    assert_eq!(brilliance.change, "same");
    assert_eq!(brilliance.tone, DeltaTone::Same);
    let compared =
        judge(DeltaMetric::Brilliance, 85.0, 85.5, false).expect("both figures are finite");
    assert_eq!(compared.tone, Tone::Same);
}

#[test]
fn every_explore_band_comes_from_the_table() {
    let mut base = figures();
    let mut path = figures();
    base.table_up.aset = Some(aset(4.0));
    path.table_up.aset = Some(aset(4.0));
    base.small_tilt_windowing_pct = Some([10.0; 4]);
    path.small_tilt_windowing_pct = Some([8.0; 4]);
    base.shape.volumetric_yield = Some(0.20);
    path.shape.volumetric_yield = Some(0.20);
    let table_up = table_up_specs(&base, &path);
    assert_eq!(band_of(&table_up, "Brilliance"), BRILLIANCE_NOISE_POINTS);
    assert_eq!(band_of(&table_up, "Windowing"), WINDOWING_NOISE_POINTS);
    assert_eq!(band_of(&table_up, "Extinction"), EXTINCTION_NOISE_POINTS);
    assert_eq!(band_of(&table_up, "Contrast"), CONTRAST_NOISE_POINTS);
    assert_eq!(
        band_of(&table_up, "Scintillation"),
        SCINTILLATION_NOISE_POINTS
    );
    let fire = band_of(&table_up, "Fire");
    assert_eq!(fire, fire_band(f64::from(base.table_up.fire_index)));
    assert_eq!(
        fire.to_bits(),
        3.3_f64.to_bits(),
        "a Fire index of 1 is under the floor",
    );
    for kind in [
        WeaknessKind::ViewerReflection,
        WeaknessKind::OneNoteCenter,
        WeaknessKind::Static,
        WeaknessKind::CoarseCenter,
        WeaknessKind::DarkPocket,
        WeaknessKind::WeakSparkle,
        WeaknessKind::DarkCenter,
    ] {
        assert_eq!(
            center_target(kind, &base, &path).band,
            PATTERN_NOISE_POINTS,
            "{kind:?}"
        );
    }
    assert_eq!(
        center_target(WeaknessKind::SmallTiltWindow, &base, &path).band,
        TILT_NOISE_POINTS
    );
    assert_eq!(
        center_target(WeaknessKind::LowContrast, &base, &path).band,
        CONTRAST_NOISE_POINTS
    );
    assert_eq!(
        center_target(WeaknessKind::WeakFire, &base, &path).band,
        fire_band(f64::from(base.table_up.fire_index))
    );
    assert_eq!(
        center_target(WeaknessKind::YieldOrDepth, &base, &path).band,
        YIELD_NOISE_POINTS
    );
    assert_eq!(
        brilliance_spec(&base, &path).expect("measured").band,
        BRILLIANCE_NOISE_POINTS
    );
    assert_eq!(
        rated_tilt_spec(&base, &path).expect("measured").band,
        TILT_NOISE_POINTS
    );
    let windowing =
        cost_spec(GuardedFigure::TableUpWindowing, &[], &base, &path).expect("measured");
    assert_eq!(windowing.band, WINDOWING_NOISE_POINTS);
    let tilt_windowing =
        cost_spec(GuardedFigure::RatedTiltWindowing, &[], &base, &path).expect("measured");
    assert_eq!(tilt_windowing.band, TILT_NOISE_POINTS);
    // Without a yield the depth stands in and takes the shape band.
    base.shape.volumetric_yield = None;
    path.shape.volumetric_yield = None;
    base.shape.depth_pct = Some(60.0);
    path.shape.depth_pct = Some(60.0);
    assert_eq!(
        center_target(WeaknessKind::YieldOrDepth, &base, &path).band,
        SHAPE_NOISE_POINTS
    );
}

fn small_tilt_case() -> (ExploreResult, Path) {
    let kind = WeaknessKind::SmallTiltWindow;
    let mut path = path_of(3, culet_params(), kind);
    path.base_figures.small_tilt_windowing_pct = Some([10.0, 20.0, 11.0, 30.0]);
    let mut result = result_of(Vec::new(), Vec::new());
    result.base.figures = path.base_figures.clone();
    result.weaknesses = vec![Weakness {
        kind,
        region: Region::Face,
        severity: 0.5,
        values: vec![
            (WeaknessValue::TiltDegrees, 10.0),
            (WeaknessValue::SmallTiltWindowingPct, 20.0),
        ],
    }];
    (result, path)
}

#[test]
fn the_small_tilt_target_chip_agrees_with_its_detail_row_at_the_base_angle() {
    let (result, mut path) = small_tilt_case();
    let group = "Window at small tilts";
    // The path makes 15 degrees worst, while the target stays at the base's worst of 5, 10 and
    // 15 degrees. The 20-degree measurement has its own row. The two f32 readings around
    // 17.4 print alike but land on opposite sides of the 2.6-point band.
    for (after, shown, tone, change, sentence) in [
        (
            17.4_f32.next_up(),
            "17 %",
            DeltaTone::Same,
            "same",
            "the window at 10\u{b0} stays about the same at 17 %",
        ),
        (
            17.4,
            "17 %",
            DeltaTone::Better,
            "\u{2212}3",
            "the window at 10\u{b0} shrinks from 20 % to 17 %",
        ),
        (
            20.0,
            "20 %",
            DeltaTone::Same,
            "same",
            "the window at 10\u{b0} stays about the same at 20 %",
        ),
        (
            8.0,
            "8 %",
            DeltaTone::Better,
            "\u{2212}12",
            "the window at 10\u{b0} shrinks from 20 % to 8 %",
        ),
        (
            28.0,
            "28 %",
            DeltaTone::Worse,
            "+8",
            "the window at 10\u{b0} grows from 20 % to 28 %",
        ),
    ] {
        path.figures.small_tilt_windowing_pct = Some([10.0, after, 35.0, 42.0]);
        let groups = figure_groups(&FigureInputs {
            base: &path.base_figures,
            path: &path.figures,
            display_range_deg: 30,
            base_wide: None,
            path_wide: None,
        });
        let ten = row(&groups, group, "Window at 10\u{b0}");
        assert_eq!(ten.base, "20 %");
        assert_eq!(ten.path, shown);
        assert_eq!(row(&groups, group, "Window at 15\u{b0}").path, "35 %");
        assert_eq!(row(&groups, group, "Window at 20\u{b0}").base, "30 %");
        assert_eq!(row(&groups, group, "Window at 20\u{b0}").path, "42 %");

        assert_eq!(ten.tone, tone);
        assert_eq!(ten.change, change);
        let target = target_figure(path.addresses, Region::Face, &path.base_figures, &path.figures)
            .expect("the measured target");
        assert_eq!(&target.to_row(), ten);
        let card = card_view(&result, &path);
        let chip = card.chips.first().expect("the addressed target chip");
        assert_eq!(chip.label, ten.label);
        assert_eq!(chip.value, ten.path);
        assert_eq!(chip.change, ten.change);
        assert_eq!(chip.tone, ten.tone);
        assert_eq!(
            effect_sentence(path.addresses, Region::Face, &path.base_figures, &path.figures),
            sentence,
        );
    }
}

#[test]
fn missing_small_tilt_measurements_hide_both_the_target_chip_and_detail_group() {
    let (result, mut path) = small_tilt_case();
    let base_tilts = path.base_figures.small_tilt_windowing_pct;
    let path_tilts = Some([10.0, 18.75, 35.0, 42.0]);
    for (before, after) in [(None, path_tilts), (base_tilts, None)] {
        path.base_figures.small_tilt_windowing_pct = before;
        path.figures.small_tilt_windowing_pct = after;
        assert!(
            target_figure(path.addresses, Region::Face, &path.base_figures, &path.figures).is_none()
        );
        let card = card_view(&result, &path);
        assert!(
            !card
                .chips
                .iter()
                .any(|chip| chip.label.starts_with("Window at "))
        );
        assert_eq!(
            effect_sentence(path.addresses, Region::Face, &path.base_figures, &path.figures),
            "window at a small tilt changes",
        );
        let groups = figure_groups(&FigureInputs {
            base: &path.base_figures,
            path: &path.figures,
            display_range_deg: 30,
            base_wide: None,
            path_wide: None,
        });
        assert!(!groups.iter().any(|group| group.title == "Window at small tilts"));
    }
}

#[test]
fn a_change_that_prints_as_zero_is_same() {
    let mut base = figures();
    base.shape.smallest_facet_mm = Some(0.412);
    base.shape.carat_weight = Some(1.0001);
    let mut path = figures();
    path.shape.smallest_facet_mm = Some(0.415);
    path.shape.carat_weight = Some(1.0003);
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    // 0.412 to 0.415 mm prints as the same two decimals, so it reads "same", never "0.00".
    let facet = row(&groups, "Stone", "Smallest facet");
    assert_eq!(facet.change, "same");
    assert_eq!(facet.tone, DeltaTone::Same);
    assert_eq!(facet.base, "0.41 mm");
    // 1.0001 to 1.0003 ct prints as the same three decimals, so it reads "same", never "0.000".
    let carat = row(&groups, "Stone", "Carat weight");
    assert_eq!(carat.change, "same");
    assert_eq!(carat.tone, DeltaTone::Same);
    // A change that shows in the printed digits is still a change.
    path.shape.smallest_facet_mm = Some(0.419);
    let groups = figure_groups(&FigureInputs {
        base: &base,
        path: &path,
        display_range_deg: 90,
        base_wide: None,
        path_wide: None,
    });
    let facet = row(&groups, "Stone", "Smallest facet");
    assert_eq!(facet.path, "0.42 mm");
    assert_eq!(facet.change, "+0.01");
    assert_eq!(facet.tone, DeltaTone::Better);
}
