use super::*;

fn tilts(axis_count: usize, start: f64, end: f64, step: f64) -> Vec<(usize, f64)> {
    pose_sequence(axis_count, start, end, step).collect()
}

#[test]
fn the_default_sweeps_have_19_and_9_frames() {
    // The dialog's 0..90 at 5 degrees, and the two-axis rock over -10..10 at 10 degrees.
    assert_eq!(frame_count(0.0, 90.0, 5.0), 19);
    assert_eq!(pose_count(&[0_u32], 0.0, 90.0, 5.0), 19);
    assert_eq!(pose_count(&[0_u32, 2], -10.0, 10.0, 10.0), 9);
    assert_eq!(frame_count(-90.0, 90.0, 1.0), 181);
    assert_eq!(frame_count(-90.0, 90.0, 0.01), 18_001);
}

#[test]
fn a_span_shorter_than_the_step_is_one_frame_on_the_end_angle() {
    assert_eq!(frame_count(0.0, 0.5, 1.0), 1);
    assert_eq!(frame_angles(0.0, 0.5, 1.0).collect::<Vec<_>>(), [0.5]);
    assert_eq!(frame_count(5.0, 5.0, 1.0), 1);
}

#[test]
fn a_span_that_is_not_a_multiple_of_the_step_ends_exactly_on_the_end() {
    let angles: Vec<f64> = frame_angles(0.0, 10.0, 3.0).collect();
    assert_eq!(angles, [0.0, 3.0, 6.0, 10.0]);
    for step in [0.01, 0.25, 1.0] {
        let angles: Vec<f64> = frame_angles(-90.0, 90.0, step).collect();
        assert_eq!(angles.len(), frame_count(-90.0, 90.0, step));
        assert!((angles[0] + 90.0).abs() < 1e-9, "step {step}");
        assert!(
            (angles[angles.len() - 1] - 90.0).abs() < 1e-9,
            "step {step}"
        );
        assert!(angles.windows(2).all(|pair| pair[1] >= pair[0]));
    }
}

#[test]
fn a_degenerate_request_has_no_frames() {
    assert_eq!(frame_count(0.0, -10.0, 1.0), 0, "end before start");
    assert_eq!(frame_count(-10.0, 10.0, 0.0), 0, "zero step");
    assert_eq!(frame_count(-10.0, 10.0, -1.0), 0, "negative step");
    assert_eq!(frame_count(-10.0, 10.0, f64::NAN), 0, "NaN step");
    assert_eq!(frame_count(0.0, f64::INFINITY, 1.0), 0, "infinite end");
    assert_eq!(pose_count(&[0_u32], 10.0, -10.0, 1.0), 0);
    assert_eq!(pose_count(&[0_u32, 1], 10.0, -10.0, 1.0), 0);
    assert_eq!(pose_count(&[0_u32, 1], -10.0, 10.0, 0.0), 0);
    assert_eq!(pose_count::<u32>(&[], -10.0, 10.0, 1.0), 0);
}

/// A step so small that the count would not fit counts as the largest number, without any
/// allocation, so a caller that bounds the count refuses it.
#[test]
fn a_tiny_step_saturates_the_count() {
    assert_eq!(frame_count(-90.0, 90.0, 1e-9), usize::MAX);
    assert_eq!(frame_count(-90.0, 90.0, 1e-300), usize::MAX);
}

/// A step so small that the quotient overflows to infinity is a count past `u32::MAX`, not an
/// empty sweep: the edit would otherwise say "no frames" about the biggest sweep there is.
#[test]
fn a_step_whose_quotient_overflows_saturates_the_count() {
    assert!((180.0_f64 / 1e-320).is_infinite(), "the quotient overflows");
    assert_eq!(frame_count(-90.0, 90.0, 1e-320), usize::MAX);
    assert_eq!(
        frame_count(-90.0, 90.0, f64::MIN_POSITIVE * 1e-10),
        usize::MAX
    );
}

#[test]
fn a_range_that_does_not_include_zero_still_rocks_through_face_up() {
    let rocked: Vec<f64> = tilts(2, 10.0, 20.0, 10.0)
        .into_iter()
        .map(|(_, tilt)| tilt)
        .collect();
    assert_eq!(rocked, [0.0, 10.0, 20.0, 10.0, 0.0, 10.0, 20.0, 10.0, 0.0]);
    assert_eq!(pose_count(&[0_u32, 2], 10.0, 20.0, 10.0), 9);
    // One axis is the plain pass and does not touch zero.
    assert_eq!(
        tilts(1, 10.0, 20.0, 10.0),
        [(0, 10.0), (0, 20.0)],
        "one axis is start to end"
    );
}

/// Each angle between the ends is passed twice per axis (out and back) and face-up three
/// times; the joint between legs and between axes is drawn once.
#[test]
fn several_axes_pass_every_angle_twice_per_axis_without_repeating_a_pose() {
    let one_axis = |axis: usize| {
        [0.0, 5.0, 10.0, 5.0, 0.0, -5.0, -10.0, -5.0, 0.0]
            .into_iter()
            .map(|tilt| (axis, tilt))
            .collect::<Vec<_>>()
    };
    let mut expected = one_axis(0);
    // The second axis starts table-up, where the first one ended: drawn once.
    expected.extend(one_axis(1).into_iter().skip(1));
    assert_eq!(tilts(2, -10.0, 10.0, 5.0), expected);
    assert_eq!(pose_count(&[0_u32, 2], -10.0, 10.0, 5.0), 17);
    for pair in tilts(2, -30.0, 25.0, 0.3).windows(2) {
        assert!(
            (pair[1].1 - pair[0].1).abs() > 1e-9,
            "no pose twice in a row"
        );
    }
}

#[test]
fn a_leg_runs_in_either_direction_and_pins_its_last_angle() {
    assert_eq!(
        leg_angles(0.0, 10.0, 5.0).collect::<Vec<_>>(),
        [0.0, 5.0, 10.0]
    );
    assert_eq!(
        leg_angles(10.0, -10.0, 10.0).collect::<Vec<_>>(),
        [10.0, 0.0, -10.0]
    );
    assert_eq!(leg_angles(0.0, 7.0, 5.0).collect::<Vec<_>>(), [0.0, 7.0]);
    assert_eq!(leg_angles(3.0, 3.0, 1.0).collect::<Vec<_>>(), [3.0]);
}

/// The counts the tilt video dialog gave before it used this module, written from its code
/// (`frame_poses(..).len()`): `(axes, start, end, step, frames)`.
#[test]
fn the_former_results_of_the_dialog_are_reproduced() {
    let table: [(usize, f64, f64, f64, usize); 14] = [
        (1, -90.0, 90.0, 1.0, 181),
        (1, -90.0, 90.0, 0.01, 18_001),
        (1, -10.0, 10.0, 5.0, 5),
        (1, 0.0, 90.0, 5.0, 19),
        (1, 5.0, 5.0, 1.0, 1),
        (2, -10.0, 10.0, 5.0, 17),
        (2, -10.0, 10.0, 10.0, 9),
        (2, -1.0, 1.0, 0.1, 81),
        (2, 10.0, 20.0, 10.0, 9),
        (3, -10.0, 10.0, 10.0, 13),
        (2, 10.0, -10.0, 1.0, 0),
        (1, 10.0, -10.0, 1.0, 0),
        (2, -10.0, 10.0, 0.0, 0),
        (0, -10.0, 10.0, 1.0, 0),
    ];
    for (axes, start, end, step, expected) in table {
        assert_eq!(
            pose_sequence(axes, start, end, step).count(),
            expected,
            "{axes} axes, {start}..{end} at {step}"
        );
    }
    // The first axis of every sequence is 0 and the axes follow in order.
    let axes_seen: Vec<usize> = tilts(3, -10.0, 10.0, 10.0)
        .into_iter()
        .map(|(axis, _)| axis)
        .collect();
    assert!(axes_seen.windows(2).all(|pair| pair[1] >= pair[0]));
    assert_eq!(axes_seen.first(), Some(&0));
    assert_eq!(axes_seen.last(), Some(&2));
}

#[test]
fn counting_poses_over_the_full_range_at_the_finest_step_does_not_allocate_a_list() {
    // Two axes at the finest step: 2 x 36 000 poses, counted lazily.
    assert_eq!(pose_count(&[0_u32, 1], -90.0, 90.0, 0.01), 72_001);
}
