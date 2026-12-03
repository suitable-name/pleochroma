//! Figure rows with "same", the groups of the detail page, the picture pose and the sheet changes.

use super::{brilliant, figures};
use crate::{
    explore_view::figures::{
        FigureInputs, RockedPose, SheetChangeTag, figure_groups, region_bars, rocked_pose,
        sheet_change_rows, target_figure,
    },
    live_deltas::DeltaTone,
};
use pleochroma::color::metrics::{AxisProfile, TiltWindow};
use pleochroma_cut_core::explore::{Region, WeaknessKind};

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
fn a_change_inside_the_noise_band_is_the_word_same() {
    let base = figures();
    let mut path = figures();
    path.table_up.brilliance_pct = 85.1;
    path.table_up.windowing_pct = 3.0;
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
    assert_eq!(windowing.change, "\u{2212}2.0");
    assert_eq!(windowing.tone, DeltaTone::Better);
    assert_eq!(windowing.base, "5.0");
    assert_eq!(windowing.path, "3.0");
}

#[test]
fn the_two_tilt_groups_are_captioned_apart() {
    let base = figures();
    let mut path = figures();
    path.tilt_means.brilliance = 70.4;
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
    assert_eq!(rated.rows[0].change, "+0.4");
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
fn the_chip_figure_of_the_viewers_reflection_reads_like_the_blueprint() {
    let mut base = figures();
    let mut path = figures();
    base.pattern.center.observer_pct = 27.0;
    path.pattern.center.observer_pct = 6.0;
    let spec = target_figure(WeaknessKind::ViewerReflection, Region::Center, &base, &path)
        .expect("the figure exists");
    assert_eq!(spec.value_text(spec.path), "6 %");
    assert_eq!(spec.change_text(), "\u{2212}21");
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
fn the_rocked_picture_takes_the_pose_that_differs_most() {
    let flat = AxisProfile {
        brilliance: [60.0; 181],
        extinction: [5.0; 181],
        windowing: [10.0; 181],
        measured: true,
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
