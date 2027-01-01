//! The nine poses of a range row: rated by the pose entry point on the face grid under the
//! standard, and reduced to the table-up figure and three means.

use super::*;
use pleochroma::color::metrics::{
    FACE_GRID, Head, MetricsWanted, STANDARD_HEAD_DEG, Sky, evaluate_pose_figures,
};

/// A standard round brilliant whose facets are pushed out by 0 to 3.6 percent in a cycle of
/// seven, which no symmetry of the eight-fold design maps onto itself.
fn lopsided() -> Vec<GpuFacetPlane> {
    let mut planes = StandardGemCuts::standard_round_brilliant();
    for (index, plane) in planes.iter_mut().enumerate() {
        let step = u8::try_from(index % 7).expect("below seven");
        plane.d *= 0.006_f32.mul_add(f32::from(step), 1.0);
    }
    planes
}

/// The table-up figure and the three means of a row are those of the public pose entry
/// point on the face grid under the standard, at cameras written out here. Fails when a pose is
/// omitted, repeated or turned to another angle, or is rated on another grid, sky or head.
#[test]
fn the_range_is_rated_on_the_face_grid_under_the_standard() {
    let planes = lopsided();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let material = GemMaterial::new_custom("Flat", 1.54, 0.0, 0.0, [0.0; 3]);
    let rated = |yaw_deg: f32, pitch_deg: f32| {
        evaluate_pose_figures(
            stone,
            &material,
            (yaw_deg.to_radians(), pitch_deg.to_radians()),
            FACE_GRID,
            &Sky::standard(),
            Head::soft(STANDARD_HEAD_DEG),
            MetricsWanted::CONSUMED_ONLY,
        )
        .d_line
        .value
        .expect("a closed stone is rated")
    };
    let face = rated(0.0, 90.0);
    // The four axes at -10 and +10 degrees: a negative tilt turns the yaw by a half turn.
    let tilted = [180.0, 0.0, 225.0, 45.0, 270.0, 90.0, 315.0, 135.0].map(|yaw| rated(yaw, 80.0));
    let readings = tilted.each_ref().map(|pose| {
        [
            pose.windowing_pct.to_bits(),
            pose.brilliance_pct.to_bits(),
            pose.extinction_pct.to_bits(),
        ]
    });
    for (first, reading) in readings.iter().enumerate() {
        for other in readings.iter().skip(first + 1) {
            assert_ne!(reading, other, "the eight readings differ");
        }
    }
    let mean = |values: [f32; 8]| values.iter().sum::<f32>() / 8.0;
    let expected = RiGridRow {
        n: 1.54,
        windowing_table_up: face.windowing_pct,
        windowing_tilt: mean(tilted.each_ref().map(|pose| pose.windowing_pct)),
        brilliance_tilt: mean(tilted.each_ref().map(|pose| pose.brilliance_pct)),
        extinction_tilt: mean(tilted.each_ref().map(|pose| pose.extinction_pct)),
    };
    let actual = row_at(stone, 1.54, &AtomicBool::new(false)).expect("not cancelled");
    assert_eq!(actual, (expected, true));
}

/// Each of the three means takes its own figure of all eight poses, with readings chosen
/// by the camera asked for. Fails when a pose is omitted or asked twice, when the table-up
/// reading enters a mean, or when two figures are swapped.
#[test]
fn distinctive_eight_pose_means() {
    let nothing = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    let blank = evaluate_gem_optical_metrics_finished_core(
        nothing,
        &flat_material(1.54),
        0.0,
        0.0,
        pleochroma::color::metrics::canonical_environment(),
    );
    // Indexed by the yaw in eighths of a turn: 0, 45, ... 315 degrees.
    let brilliance = [61.0_f32, 57.0, 73.0, 52.0, 68.0, 79.0, 55.0, 66.0];
    let extinction = [9.0_f32, 14.0, 6.0, 21.0, 11.0, 3.0, 17.0, 8.0];
    let windowing = [4.0_f32, 12.0, 7.0, 2.0, 19.0, 5.0, 1.0, 14.0];
    let mut asked = Vec::new();
    let mut rate = |unmeasured: Option<u16>, (yaw, pitch): (f32, f32)| {
        let mut reading = blank;
        reading.measured = true;
        if pitch > 85.0_f32.to_radians() {
            reading.windowing_pct = 31.0;
            return reading;
        }
        assert!((pitch.to_degrees() - 80.0).abs() < 1e-3, "{pitch}");
        let eighth = (0..8_u16)
            .find(|&k| {
                let axis = 45.0 * f32::from(k);
                (yaw.to_degrees() - axis).abs() < 1e-3
            })
            .expect("a yaw on an axis");
        asked.push(eighth);
        let at = usize::from(eighth);
        reading.brilliance_pct = brilliance[at];
        reading.extinction_pct = extinction[at];
        reading.windowing_pct = windowing[at];
        reading.measured = unmeasured != Some(eighth);
        reading
    };
    let row = row_from(1.54, &mut |pose| Some(rate(None, pose)));
    // The sums are 511, 89 and 64.
    let expected = RiGridRow {
        n: 1.54,
        windowing_table_up: 31.0,
        windowing_tilt: 8.0,
        brilliance_tilt: 63.875,
        extinction_tilt: 11.125,
    };
    assert_eq!(row, Some((expected, true)));
    let flagged = row_from(1.54, &mut |pose| Some(rate(Some(5), pose)));
    assert_eq!(flagged, Some((expected, false)));
    asked.sort_unstable();
    assert_eq!(
        asked,
        [0_u16, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7],
        "each of the eight cameras once per row"
    );
    assert_eq!(row_from(1.54, &mut |_| None), None);
}
