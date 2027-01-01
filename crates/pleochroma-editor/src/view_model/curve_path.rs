//! Converts a full-axis tilt curve into an SVG path-data string.
//!
//! The string is the path data of the performance graph dialogs of the desktop and the
//! browser app. Slint has no polyline primitive, so each dialog draws each optical channel
//! (brilliance, windowing, extinction) as a `Path` scaled into a fixed 0..100 x 0..100
//! viewbox.
//!
//! [`full_axis_curve_path`] takes the [`FULL_AXIS_SAMPLE_COUNT`] samples (one per 1° step,
//! `-90..=+90°`) of the full-axis sweep the apps compute off the UI thread for all four
//! [`pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG`] axes. What angle each index stands
//! for is a labelling concern of whoever draws the tick marks. A non-finite sample breaks
//! the line into a gap rather than writing invalid path data.

use std::fmt::Write as _;

/// Number of full-axis tilt-angle samples (-90°, -89°, ..., 0°, ..., 90°).
///
/// Matches `pleochroma::color::metrics::TILT_ANGLES_DEG` and the rows the apps'
/// tilt sweeps produce.
pub const FULL_AXIS_SAMPLE_COUNT: usize = 181;

/// Builds an `M x y L x y L x y ...` SVG path string from `values`, laid out in a
/// 0..100 x 0..100 viewbox. `x` sweeps evenly across the `N` samples so the first and
/// last points sit exactly on the box's left/right edges; `y` is `100 - value` so a
/// value of 100 lands at the top of the box (Slint's `Path` grows downward, the
/// opposite of `values`' percentage sense).
///
/// `values` are clamped to 0..100 before conversion: they're percentages and should
/// already be in range, but a stray out-of-range sample must not draw outside the
/// chart's clipped `Rectangle`.
///
/// A non-finite sample breaks the line: it is skipped and the next finite sample starts a
/// new subpath with `M`. A curve with no finite sample is the empty string.
///
/// The length is a parameter so that its tests can write every point of a short curve.
fn curve_path_generic<const N: usize>(values: &[f32; N]) -> String {
    let mut commands = String::new();
    let mut pen_down = false;
    for (i, &value) in values.iter().enumerate() {
        if !value.is_finite() {
            pen_down = false;
            continue;
        }
        if !commands.is_empty() {
            commands.push(' ');
        }
        let x = i as f32 * 100.0 / (N - 1) as f32;
        let y = 100.0 - value.clamp(0.0, 100.0);
        let cmd = if pen_down { 'L' } else { 'M' };
        let _ = write!(commands, "{cmd} {x:.2} {y:.2}");
        pen_down = true;
    }
    commands
}

/// 181-sample (1°-step, `-90..=+90°`) full-axis curve path -- see
/// `pleochroma::color::metrics::TILT_ANGLES_DEG` for what each index represents.
#[must_use]
pub fn full_axis_curve_path(values: &[f32; FULL_AXIS_SAMPLE_COUNT]) -> String {
    curve_path_generic(values)
}

#[cfg(test)]
mod tests {
    use super::{FULL_AXIS_SAMPLE_COUNT, curve_path_generic, full_axis_curve_path};

    /// A short curve, small enough to write every point of its path.
    const SAMPLE_COUNT: usize = 19;

    #[test]
    fn known_input_produces_expected_path() {
        let values = [0.0f32; SAMPLE_COUNT];
        let path = curve_path_generic(&values);
        assert_eq!(
            path,
            "M 0.00 100.00 L 5.56 100.00 L 11.11 100.00 L 16.67 100.00 L 22.22 100.00 \
             L 27.78 100.00 L 33.33 100.00 L 38.89 100.00 L 44.44 100.00 L 50.00 100.00 \
             L 55.56 100.00 L 61.11 100.00 L 66.67 100.00 L 72.22 100.00 L 77.78 100.00 \
             L 83.33 100.00 L 88.89 100.00 L 94.44 100.00 L 100.00 100.00"
        );
    }

    #[test]
    fn first_and_last_points_span_full_width() {
        let values = [42.0f32; SAMPLE_COUNT];
        let path = curve_path_generic(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        // Each point is 3 tokens (command, x, y); 19 points -> 57 tokens.
        assert_eq!(tokens.len(), SAMPLE_COUNT * 3);
        assert_eq!(tokens[1], "0.00", "first sample must sit at x=0");
        assert_eq!(
            tokens[tokens.len() - 2],
            "100.00",
            "last sample must sit at x=100"
        );
    }

    #[test]
    fn value_100_maps_to_top_and_0_maps_to_bottom() {
        let mut values = [50.0f32; SAMPLE_COUNT];
        values[0] = 100.0;
        values[1] = 0.0;
        let path = curve_path_generic(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        // First point is tokens[0..3] = ["M", x, y]; second is tokens[3..6] = ["L", x, y].
        assert_eq!(tokens[2], "0.00", "value 100 must map to y=0 (top)");
        assert_eq!(tokens[5], "100.00", "value 0 must map to y=100 (bottom)");
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let mut values = [50.0f32; SAMPLE_COUNT];
        values[0] = 150.0; // above the 0..100 range
        values[1] = -20.0; // below the 0..100 range
        let path = curve_path_generic(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        assert_eq!(tokens[2], "0.00", "150 must clamp to 100 -> y=0");
        assert_eq!(tokens[5], "100.00", "-20 must clamp to 0 -> y=100");
    }

    #[test]
    fn a_non_finite_sample_breaks_the_line() {
        let mut values = [50.0f32; SAMPLE_COUNT];
        values[3] = f32::NAN;
        values[10] = f32::INFINITY;
        let path = curve_path_generic(&values);
        assert!(!path.contains("NaN") && !path.contains("inf"), "{path}");
        let tokens: Vec<&str> = path.split_whitespace().collect();
        assert_eq!(tokens.len(), (SAMPLE_COUNT - 2) * 3);
        let command_at = |x: &str| {
            tokens
                .as_chunks::<3>()
                .0
                .iter()
                .find(|point| point[1] == x)
                .map(|point| point[0])
        };
        assert_eq!(command_at("22.22"), Some("M"));
        assert_eq!(command_at("61.11"), Some("M"));
        assert_eq!(command_at("27.78"), Some("L"));
    }

    #[test]
    fn a_curve_without_a_finite_sample_is_empty() {
        assert_eq!(curve_path_generic(&[f32::NAN; SAMPLE_COUNT]), "");
    }

    // ---- full_axis_curve_path (181 samples, -90..=+90 deg) ----

    #[test]
    fn full_axis_first_and_last_points_span_full_width() {
        let values = [42.0f32; FULL_AXIS_SAMPLE_COUNT];
        let path = full_axis_curve_path(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        // Each point is 3 tokens (command, x, y); 181 points -> 543 tokens.
        assert_eq!(tokens.len(), FULL_AXIS_SAMPLE_COUNT * 3);
        assert_eq!(tokens[1], "0.00", "first sample (-90 deg) must sit at x=0");
        assert_eq!(
            tokens[tokens.len() - 2],
            "100.00",
            "last sample (+90 deg) must sit at x=100"
        );
    }

    #[test]
    fn full_axis_midpoint_sits_at_the_horizontal_center() {
        // Index 90 is the shared zero-degree (table-up) point; with 181 evenly spaced
        // samples it must land exactly at the plot's horizontal midpoint.
        let values = [50.0f32; FULL_AXIS_SAMPLE_COUNT];
        let path = full_axis_curve_path(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        // Point 90 (0-indexed) occupies tokens[90*3 .. 90*3+3].
        assert_eq!(tokens[90 * 3 + 1], "50.00");
    }

    #[test]
    fn full_axis_value_100_maps_to_top_and_0_maps_to_bottom() {
        let mut values = [50.0f32; FULL_AXIS_SAMPLE_COUNT];
        values[0] = 100.0;
        values[FULL_AXIS_SAMPLE_COUNT - 1] = 0.0;
        let path = full_axis_curve_path(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        assert_eq!(tokens[2], "0.00", "value 100 must map to y=0 (top)");
        assert_eq!(
            tokens[tokens.len() - 1],
            "100.00",
            "value 0 must map to y=100 (bottom)"
        );
    }

    #[test]
    fn full_axis_out_of_range_values_are_clamped() {
        let mut values = [50.0f32; FULL_AXIS_SAMPLE_COUNT];
        values[0] = 150.0; // above the 0..100 range
        values[1] = -20.0; // below the 0..100 range
        let path = full_axis_curve_path(&values);
        let tokens: Vec<&str> = path.split_whitespace().collect();
        assert_eq!(tokens[2], "0.00", "150 must clamp to 100 -> y=0");
        assert_eq!(tokens[5], "100.00", "-20 must clamp to 0 -> y=100");
    }
}
