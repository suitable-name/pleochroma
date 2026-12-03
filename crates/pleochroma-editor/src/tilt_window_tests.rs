//! The two means of a traced tilt window equal the editor crate's own tilt averages.

use crate::{
    metric_deltas::{average_axis_profiles, average_axis_profiles_within},
    sweep::TiltAverages,
};
use pleochroma::{
    color::metrics::{
        AxisProfile, FinishedStone, TiltMeans, TiltWindow,
        evaluate_all_axes_profiles_finished_threaded, tilt_window_means, tilt_window_means_within,
    },
    geometry::{StoneGeometry, cuts::StandardGemCuts},
    optics::{LightingPreset, materials::GemMaterial},
};

/// The ranges, in degrees, the displayed tilt average can take besides the whole profile.
const RANGES_DEG: [u16; 6] = [15, 20, 30, 45, 60, 90];

/// How far the two arithmetics may differ; they are meant to be identical.
const TOLERANCE: f32 = 1e-6;

/// Four axes of made-up curves that differ by axis and by tilt, so a wrong entry shows.
fn made_up_axes() -> Vec<AxisProfile> {
    (0..4u8)
        .map(|axis| {
            let curve = |scale: f32, shift: f32| -> [f32; 181] {
                std::array::from_fn(|index| {
                    let step = f32::from(u16::try_from(index).unwrap_or(0));
                    step.mul_add(scale, f32::from(axis) * shift)
                        .sin()
                        .abs()
                        .mul_add(60.0, 10.0)
                })
            };
            AxisProfile {
                brilliance: curve(0.37, 1.1),
                extinction: curve(0.11, 0.7),
                windowing: curve(0.23, 2.3),
                measured: true,
            }
        })
        .collect()
}

fn same(means: TiltMeans, editor: TiltAverages) -> bool {
    (means.brilliance - editor.brilliance_pct).abs() < TOLERANCE
        && (means.windowing - editor.windowing_pct).abs() < TOLERANCE
        && (means.extinction - editor.extinction_pct).abs() < TOLERANCE
}

fn assert_same_means(axes: &[AxisProfile]) {
    let whole = TiltWindow {
        max_tilt_deg: 90,
        axes: axes.to_vec(),
    };
    assert!(same(tilt_window_means(&whole), average_axis_profiles(axes)));
    for range in RANGES_DEG {
        let within = tilt_window_means_within(&whole, range).expect("inside the window");
        assert!(
            same(within, average_axis_profiles_within(axes, f32::from(range))),
            "range {range}"
        );
    }
    for range in [15u16, 30, 60] {
        let window = TiltWindow {
            max_tilt_deg: range,
            axes: axes.to_vec(),
        };
        assert!(
            same(
                tilt_window_means(&window),
                average_axis_profiles_within(axes, f32::from(range))
            ),
            "window {range}"
        );
    }
}

/// Made-up curves: the means are the editor's, for the whole profile and for every range.
#[test]
fn the_means_of_made_up_curves_equal_the_editor_averages() {
    assert_same_means(&made_up_axes());
}

/// A traced profile of a round brilliant: the same.
#[test]
fn the_means_of_a_traced_profile_equal_the_editor_averages() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let axes = evaluate_all_axes_profiles_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        None,
    );
    assert_same_means(&axes);
}
