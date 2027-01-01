//! The measured samples of the four tilt axes. Values of zero remain valid observations.

use pleochroma::color::metrics::{AxisExtras, PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG};

use super::{extras::EXTRA_COLUMNS, tilt_profile::AxisCurveRows};

#[derive(Clone, Debug)]
pub(in crate::gui) struct TiltMeasurements {
    samples: Vec<Sample>,
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    angle: f32,
    azimuth: f32,
    brilliance: f32,
    windowing: f32,
    extinction: f32,
    /// The further curves in the order of [`EXTRA_COLUMNS`]; `None` when the sweep has none.
    extras: Option<[f32; 16]>,
}

impl TiltMeasurements {
    /// The table of the four axes. `extras` are the further curves of the same sweep, one
    /// entry per axis; `None` when the sweep has none.
    pub(super) fn full(
        brilliance: &AxisCurveRows,
        extinction: &AxisCurveRows,
        windowing: &AxisCurveRows,
        extras: Option<&[AxisExtras]>,
    ) -> Option<Self> {
        let count = PROFILE_AZIMUTHS_DEG.len();
        if [brilliance.len(), extinction.len(), windowing.len()] != [count; 3]
            || extras.is_some_and(|axes| axes.len() != count)
        {
            return None;
        }
        let samples = PROFILE_AZIMUTHS_DEG
            .iter()
            .copied()
            .enumerate()
            .flat_map(|(axis, azimuth)| {
                TILT_ANGLES_DEG
                    .iter()
                    .copied()
                    .enumerate()
                    .map(move |(offset, angle)| Sample {
                        angle,
                        azimuth,
                        brilliance: brilliance[axis][offset],
                        windowing: windowing[axis][offset],
                        extinction: extinction[axis][offset],
                        extras: extras.map(|axes| {
                            std::array::from_fn(|column| {
                                (EXTRA_COLUMNS[column].values)(&axes[axis])[offset]
                            })
                        }),
                    })
            })
            .collect();
        Self::validate(samples)
    }

    fn validate(samples: Vec<Sample>) -> Option<Self> {
        samples
            .iter()
            .all(|sample| {
                [sample.brilliance, sample.windowing, sample.extinction]
                    .into_iter()
                    .all(|value| value.is_finite() && value >= 0.0)
                    && sample.extras.is_none_or(|extras| {
                        EXTRA_COLUMNS
                            .iter()
                            .zip(extras)
                            .all(|(column, value)| column.accepts(value))
                    })
            })
            .then_some(Self { samples })
    }

    pub(in crate::gui) fn csv(&self) -> (String, &'static str) {
        use std::fmt::Write as _;
        let mut csv = String::from(
            "Tilt from table-up (°),Axis azimuth (°),Brilliance (%),Windowing (%),Extinction (%)",
        );
        if self
            .samples
            .first()
            .is_some_and(|sample| sample.extras.is_some())
        {
            for column in &EXTRA_COLUMNS {
                csv.push(',');
                csv.push_str(column.header);
            }
        }
        csv.push('\n');
        for sample in &self.samples {
            write!(
                csv,
                "{},{},{:.1},{:.1},{:.1}",
                sample.angle,
                sample.azimuth,
                sample.brilliance,
                sample.windowing,
                sample.extinction
            )
            .expect("writing to a String succeeds");
            if let Some(extras) = sample.extras {
                for (column, value) in EXTRA_COLUMNS.iter().zip(extras) {
                    csv.push(',');
                    if !column.is_gap(value) {
                        write!(csv, "{value:.1}").expect("writing to a String succeeds");
                    }
                }
            }
            csv.push('\n');
        }
        (
            csv,
            "Copied 724 measured rows, four axes from −90° to +90° in 1° steps.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::tilt::{
        extras::tests::{extras_from, marker},
        tilt_profile::{Swept, split_axes, sweep_all_axes_while},
    };
    use pleochroma::{
        color::metrics::{FinishedStone, evaluate_gem_optical_metrics_core_observed},
        optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
    };
    use pleochroma_cut_core::optimize::canonical_environment;

    #[test]
    fn four_complete_axes_export_724_measured_samples() {
        let axes = vec![[12.5; 181]; 4];
        let (csv, summary) = TiltMeasurements::full(&axes, &axes, &axes, None)
            .unwrap()
            .csv();
        assert_eq!(csv.lines().count(), 725);
        assert!(csv.contains("-90,0,12.5,12.5,12.5"));
        assert!(csv.ends_with("90,135,12.5,12.5,12.5\n"));
        assert!(summary.contains("724 measured rows"));
    }

    /// The row of tilt 0 and azimuth 0 is the rating of the stone on the card.
    #[test]
    fn the_table_up_row_is_the_rating_of_the_stone() {
        use pleochroma::geometry::{cuts::StandardGemCuts, tool::StoneGeometry};
        let planes = StandardGemCuts::standard_round_brilliant();
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let diamond = GemMaterial::diamond();
        let Swept::Axes(axes) = sweep_all_axes_while(stone, &diamond, &mut |_| true) else {
            panic!("nothing stops the sweep")
        };
        let (brilliance, extinction, windowing) = split_axes(axes);
        let table = TiltMeasurements::full(&brilliance, &extinction, &windowing, None)
            .expect("measured");
        let row = table
            .samples
            .iter()
            .find(|sample| sample.angle.abs() < f32::EPSILON && sample.azimuth.abs() < f32::EPSILON)
            .expect("the table-up row");
        let rated = evaluate_gem_optical_metrics_core_observed(
            stone,
            &diamond,
            0.0,
            FACE_UP_PITCH,
            canonical_environment(),
        )
        .d_line
        .value
        .expect("rated");
        assert_eq!(
            [row.brilliance, row.windowing, row.extinction].map(f32::to_bits),
            [
                rated.brilliance_pct,
                rated.windowing_pct,
                rated.extinction_pct
            ]
            .map(f32::to_bits)
        );
    }

    #[test]
    fn a_table_is_the_four_whole_axes_or_nothing() {
        let good = vec![[12.5; 181]; 4];
        let three = good[..3].to_vec();
        let empty: AxisCurveRows = Vec::new();
        let mut nan = good.clone();
        nan[2][7] = f32::NAN;
        let mut negative = good.clone();
        negative[1][4] = -1.0;
        let extras: Vec<AxisExtras> = (0..3).map(|_| extras_from(|_, _| 1.0)).collect();
        let table = TiltMeasurements::full(&good, &good, &good, None).expect("a whole table");
        assert_eq!(table.samples.len(), 724);
        assert!(TiltMeasurements::full(&good, &good, &three, None).is_none());
        assert!(TiltMeasurements::full(&empty, &empty, &empty, None).is_none());
        assert!(TiltMeasurements::full(&nan, &good, &good, None).is_none());
        assert!(TiltMeasurements::full(&good, &negative, &good, None).is_none());
        assert!(TiltMeasurements::full(&good, &good, &good, Some(&extras)).is_none());
    }

    /// The header of the full table: the five columns, then the sixteen further curves.
    const FULL_HEADER: [&str; 21] = [
        "Tilt from table-up (\u{b0})",
        "Axis azimuth (\u{b0})",
        "Brilliance (%)",
        "Windowing (%)",
        "Extinction (%)",
        "Glare (%)",
        "Head Shadow (%)",
        "Leak (%)",
        "Dark Sky (%)",
        "Unresolved (%)",
        "Brilliance No Head (%)",
        "Brilliance Walk-Around (%)",
        "Windowing Walk-Around (%)",
        "Extinction Walk-Around (%)",
        "Brightness Even Dome 10\u{b0} (%)",
        "Brightness Fading Dome 10\u{b0} (%)",
        "Brilliance Table (%)",
        "Windowing Table (%)",
        "Head Shadow Table (%)",
        "Brightness Table Even Dome 10\u{b0} (%)",
        "Brightness Table Fading Dome 10\u{b0} (%)",
    ];

    /// A full table of numbers that name their column, axis and tilt: the three standard
    /// curves are columns 16 to 18, and `change` edits the extras of the four axes.
    fn marked_table(change: impl FnOnce(&mut Vec<AxisExtras>)) -> Option<TiltMeasurements> {
        let curve = |column: usize| -> Vec<[f32; 181]> {
            (0..4)
                .map(|axis| std::array::from_fn(|offset| marker(column, axis, offset)))
                .collect()
        };
        let mut extras: Vec<AxisExtras> = (0..4)
            .map(|axis| extras_from(|column, offset| marker(column, axis, offset)))
            .collect();
        change(&mut extras);
        // `full` takes brilliance, extinction, windowing.
        TiltMeasurements::full(&curve(16), &curve(18), &curve(17), Some(&extras))
    }

    fn rows(csv: &str) -> Vec<Vec<&str>> {
        csv.lines().map(|line| line.split(',').collect()).collect()
    }

    /// Fails when a column holds another curve, axis or tilt than its header names, over
    /// all 724 rows; a measured zero (column Glare, first row) prints 0.0.
    #[test]
    fn every_curve_uses_its_own_column() {
        let (csv, summary) = marked_table(|_| {}).expect("valid").csv();
        let rows = rows(&csv);
        assert_eq!(rows.len(), 725);
        assert_eq!(rows[1][5], "0.0", "column 0, axis 0, tilt index 0 is zero");
        for (line, row) in rows[1..].iter().enumerate() {
            let (axis, offset) = (line / 181, line % 181);
            let angle = i32::try_from(offset).expect("small") - 90;
            let mut expected = vec![angle.to_string(), ["0", "45", "90", "135"][axis].to_owned()];
            for column in [16, 17, 18].into_iter().chain(0..16) {
                expected.push(format!("{}.0", column * 1000 + axis * 200 + offset));
            }
            assert_eq!(row, &expected, "row {line}");
        }
        assert!(summary.contains("724 measured rows"));
    }

    /// Fails when the first five columns move or a header of the sixteen is another.
    #[test]
    fn the_copied_table_keeps_the_five_columns_first_and_adds_sixteen() {
        let (csv, _) = marked_table(|_| {}).expect("valid").csv();
        assert_eq!(rows(&csv)[0], FULL_HEADER);
    }

    /// Fails when a header or a cell holds a comma and so splits.
    #[test]
    fn no_header_holds_a_comma() {
        let (csv, _) = marked_table(|_| {}).expect("valid").csv();
        for row in rows(&csv) {
            assert_eq!(row.len(), 21, "{row:?}");
        }
    }

    /// Fails when the columns of the second motion are named otherwise.
    #[test]
    fn the_walk_around_columns_are_named_so() {
        let (csv, _) = marked_table(|_| {}).expect("valid").csv();
        assert_eq!(
            rows(&csv)[0][11..14],
            [
                "Brilliance Walk-Around (%)",
                "Windowing Walk-Around (%)",
                "Extinction Walk-Around (%)"
            ]
        );
    }

    /// A table value of -1 is an empty cell; its neighbors and a zero stay.
    #[test]
    fn a_missing_table_value_is_an_empty_cell() {
        let table = marked_table(|extras| {
            extras[1].table_windowing_pct[3] = -1.0;
            extras[1].table_windowing_pct[4] = 0.0;
        })
        .expect("a gap in a table curve is valid");
        let (csv, _) = table.csv();
        let rows = rows(&csv);
        // Line 0 is the header; axis 1 starts after 181 rows. Table Windowing is field 17.
        assert_eq!(rows[1 + 181 + 3][17], "");
        assert_eq!(rows[1 + 181 + 4][17], "0.0");
        assert_eq!(rows[1 + 181 + 5][17], "12205.0");
        assert_eq!(rows[1 + 181 + 3].len(), 21);
    }

    /// A value that is no share refuses the whole table: a gap outside the table curves,
    /// another negative number, a NaN, a missing axis.
    #[test]
    fn a_misplaced_sentinel_or_a_bad_value_refuses_the_table() {
        assert!(marked_table(|_| {}).is_some(), "control");
        assert!(marked_table(|x| x[3].leak_pct[180] = -1.0).is_none());
        assert!(marked_table(|x| x[0].fading_brightness_pct[0] = -1.0).is_none());
        assert!(marked_table(|x| x[0].table_brilliance_pct[7] = -2.0).is_none());
        assert!(marked_table(|x| x[2].glare_pct[90] = f32::NAN).is_none());
        assert!(marked_table(|x| x[2].even_table_brightness_pct[90] = f32::INFINITY).is_none());
        assert!(marked_table(|x| x.truncate(3)).is_none());
    }
}
