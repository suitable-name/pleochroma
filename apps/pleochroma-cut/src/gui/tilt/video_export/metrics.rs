//! Reads the 181-point curves of the tilt dialog at any angle.
//!
//! The chart does the same in `interpolated_value` of
//! `ui/components/performance_graph/tilt_curve_chart.slint`: clamp to ±90 degrees, take the
//! two points around the angle, weigh them. The two calculate in different precision and
//! round differently, so they can differ by one unit of the last printed digit.

use pleochroma::cast::{f64_to_f32, f64_to_usize};

/// Linearly interpolates `values` (a 181-point, 1°-spaced ±90° sweep; index 0 = -90°,
/// index 180 = +90°) at `tilt_deg`. The same formula as the chart's `interpolated_value`.
#[must_use]
pub fn interpolated_value(values: &[f32], tilt_deg: f64) -> f32 {
    if values.len() < 181 {
        return 0.0;
    }
    let clamped = tilt_deg.clamp(-90.0, 90.0);
    let shifted = clamped + 90.0; // 0..180
    let lower_idx = f64_to_usize(shifted.floor().clamp(0.0, 179.0));
    // In 0..1 (1.0 only at the last sample, where index 179 -> 180 ends); f32 is the curve precision.
    let frac = f64_to_f32(shifted - lower_idx as f64);
    values[lower_idx].mul_add(1.0 - frac, values[lower_idx + 1] * frac)
}

/// "Tilt brilliance" for the video overlay: the mean of the swept axis's full ±90° brilliance
/// curve, so it covers the whole sweep, not just face-up.
///
/// Not the same computation as `pleochroma_cut_core::optimize::objective`'s `tilt_brilliance_pct`,
/// which averages a few fixed Optimize poses. The name is shared because both answer how bright
/// the stone stays off face-up; callers showing both side by side should say they differ.
#[must_use]
pub fn mean_tilt_brilliance(brilliance_values: &[f32]) -> f32 {
    if brilliance_values.is_empty() {
        0.0
    } else {
        brilliance_values.iter().sum::<f32>() / brilliance_values.len() as f32
    }
}

/// Which metrics the "Show performance values" toggle can overlay onto a frame --
/// fixed order, also the order rows are drawn top-to-bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Brilliance,
    Windowing,
    Extinction,
    TiltBrilliance,
    Angle,
}

impl Metric {
    /// Every metric, in the fixed order of the rows.
    pub const ALL: [Self; 5] = [
        Self::Brilliance,
        Self::Windowing,
        Self::Extinction,
        Self::TiltBrilliance,
        Self::Angle,
    ];

    /// The place of this metric in [`Self::ALL`].
    const fn index(self) -> usize {
        match self {
            Self::Brilliance => 0,
            Self::Windowing => 1,
            Self::Extinction => 2,
            Self::TiltBrilliance => 3,
            Self::Angle => 4,
        }
    }
}

/// One resolved metric reading for one frame: which metric, and its numeric value at
/// that frame's exact tilt angle.
#[derive(Debug, Clone, Copy)]
pub struct MetricReading {
    pub metric: Metric,
    pub value: f32,
}

/// Every metric curve `interpolated_value`/`mean_tilt_brilliance` need, captured once
/// (not per-frame -- the curve itself doesn't change during an export) before the
/// background render loop starts.
pub struct MetricCurves {
    pub brilliance: Vec<f32>,
    pub windowing: Vec<f32>,
    pub extinction: Vec<f32>,
}

/// Which metrics are selected, matching `TiltVideoExportModel`'s own five checkboxes.
#[derive(Debug, Clone, Copy, Default)]
pub struct MetricSelection {
    /// One switch per [`Metric`], at [`Metric::ALL`]'s places.
    shown: [bool; 5],
}

impl MetricSelection {
    /// The selection of exactly `metrics`.
    #[must_use]
    pub fn of(metrics: impl IntoIterator<Item = Metric>) -> Self {
        let mut shown = [false; 5];
        for metric in metrics {
            shown[metric.index()] = true;
        }
        Self { shown }
    }

    /// Whether `metric` is selected.
    #[must_use]
    pub const fn contains(self, metric: Metric) -> bool {
        self.shown[metric.index()]
    }

    /// How many of the five metrics are selected -- what `overlay::plan_overlay`
    /// bases its layout choice on.
    #[must_use]
    pub fn count(self) -> usize {
        self.shown.into_iter().filter(|&shown| shown).count()
    }
}

/// Builds this frame's [`MetricReading`]s for every selected metric, in fixed
/// ([`Metric`]'s own declared) order.
#[must_use]
pub fn readings_for_frame(
    selection: MetricSelection,
    curves: &MetricCurves,
    tilt_deg: f64,
) -> Vec<MetricReading> {
    let mut out = Vec::with_capacity(selection.count());
    for metric in Metric::ALL.into_iter().filter(|&m| selection.contains(m)) {
        let value = match metric {
            Metric::Brilliance => interpolated_value(&curves.brilliance, tilt_deg),
            Metric::Windowing => interpolated_value(&curves.windowing, tilt_deg),
            Metric::Extinction => interpolated_value(&curves.extinction, tilt_deg),
            Metric::TiltBrilliance => mean_tilt_brilliance(&curves.brilliance),
            // f32 is the overlay value precision; tilt is within +-90 degrees.
            Metric::Angle => f64_to_f32(tilt_deg),
        };
        out.push(MetricReading { metric, value });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::cast::f32_to_usize;
    use pleochroma_cut_test_support::app_source::source;
    use pleochroma_rules::flat;

    fn ramp() -> Vec<f32> {
        // index i -> value i, so interpolation is trivially checkable.
        (0..181).map(|i| i as f32).collect()
    }

    #[test]
    fn interpolated_value_reads_exact_measured_points() {
        let values = ramp();
        assert_eq!(interpolated_value(&values, -90.0), 0.0);
        assert_eq!(interpolated_value(&values, 0.0), 90.0);
        assert_eq!(interpolated_value(&values, 90.0), 180.0);
    }

    #[test]
    fn interpolated_value_interpolates_between_points() {
        let values = ramp();
        assert!((interpolated_value(&values, 0.5) - 90.5).abs() < 1e-4);
        assert!((interpolated_value(&values, -89.75) - 0.25).abs() < 1e-4);
    }

    /// The last degree interpolates from index 179 to 180
    /// instead of returning the final sample for everything from 89 degrees on.
    #[test]
    fn interpolated_value_interpolates_through_the_final_degree() {
        let values = ramp();
        assert_eq!(interpolated_value(&values, 89.0), 179.0);
        assert!((interpolated_value(&values, 89.5) - 179.5).abs() < 1e-4);
        assert_eq!(interpolated_value(&values, 90.0), 180.0);
        assert!((interpolated_value(&values, 88.999) - 178.999).abs() < 1e-3);
        assert_eq!(interpolated_value(&values, 200.0), 180.0);
        assert_eq!(interpolated_value(&values, -90.0), 0.0);
    }

    #[test]
    fn interpolated_value_clamps_out_of_range_angles() {
        let values = ramp();
        assert_eq!(interpolated_value(&values, 200.0), 180.0);
        assert_eq!(interpolated_value(&values, -200.0), 0.0);
    }

    #[test]
    fn interpolated_value_needs_the_full_181_points() {
        assert_eq!(interpolated_value(&[1.0, 2.0], 0.0), 0.0);
    }

    /// The chart's formula in single precision, without a fused multiply-add.
    fn chart(values: &[f32], tilt: f32) -> f32 {
        let shifted = tilt.clamp(-90.0, 90.0) + 90.0;
        let lower = shifted.floor().clamp(0.0, 179.0);
        let (at, frac) = (f32_to_usize(lower), shifted - lower);
        let below = values[at] * (1.0 - frac);
        let above = values[at + 1] * frac;
        below + above
    }

    #[test]
    fn the_video_prints_what_the_chart_shows() {
        let values: Vec<f32> = (0..181)
            .map(|i| (i as f32 * 0.7).sin().mul_add(45.0, 50.0))
            .collect();
        for angle in [
            -200.0_f32, -90.0, -45.25, -0.5, 0.0, 33.3, 89.5, 90.0, 200.0,
        ] {
            let video = interpolated_value(&values, f64::from(angle));
            let shown = chart(&values, angle);
            assert!((video - shown).abs() < 0.05, "{angle}: {video} {shown}");
        }
        for (angle, sample) in [(-90.0_f32, 0), (0.0, 90), (90.0, 180)] {
            assert_eq!(
                interpolated_value(&values, f64::from(angle)),
                values[sample]
            );
            assert_eq!(chart(&values, angle), values[sample]);
        }
    }

    #[test]
    fn the_files_the_comments_name_hold_what_they_say() {
        let curve_chart = include_str!(
            "../../../../ui/components/performance_graph/tilt_curve_chart.slint"
        );
        assert!(curve_chart.contains("function interpolated_value"));
        let section = include_str!(
            "../../../../ui/components/performance_graph/tilt_video_export_section.slint"
        );
        assert!(section.contains("Start Video Export"));
        assert!(section.contains("Video Resolution"));

        for name in ["metrics", "params", "direct", "overlay"] {
            let path = format!("src/gui/tilt/video_export/{name}.rs");
            let lines: Vec<String> = source(&path)
                .comments()
                .into_iter()
                .map(|comment| comment.text)
                .collect();
            let comments = flat(&lines.join(" "));
            for wrong in [
                "performance_graph_dialog.slint",
                "`frames::render_frames`",
                "bit-for-bit",
            ] {
                assert!(!comments.contains(wrong), "{path}: {wrong}");
            }
        }
    }

    #[test]
    fn mean_tilt_brilliance_averages_the_whole_curve() {
        let values = vec![0.0, 50.0, 100.0];
        assert!((mean_tilt_brilliance(&values) - 50.0).abs() < 1e-6);
        assert_eq!(mean_tilt_brilliance(&[]), 0.0);
    }

    #[test]
    fn metric_selection_count_matches_the_flags_set() {
        assert_eq!(MetricSelection::default().count(), 0);
        let all = MetricSelection::of(Metric::ALL);
        assert_eq!(all.count(), 5);
        assert!(Metric::ALL.into_iter().all(|metric| all.contains(metric)));
        let one = MetricSelection::of([Metric::Windowing]);
        assert_eq!(one.count(), 1);
        assert!(one.contains(Metric::Windowing) && !one.contains(Metric::Angle));
    }

    #[test]
    fn readings_for_frame_respects_selection_and_fixed_order() {
        let curves = MetricCurves {
            brilliance: ramp(),
            windowing: ramp(),
            extinction: ramp(),
        };
        let selection = MetricSelection::of([Metric::Angle, Metric::Extinction]);
        let readings = readings_for_frame(selection, &curves, 0.0);
        assert_eq!(readings.len(), 2);
        assert_eq!(readings[0].metric, Metric::Extinction);
        assert_eq!(readings[1].metric, Metric::Angle);
        assert_eq!(readings[1].value, 0.0);
    }
}
