//! The count of the rendered frames, which makes no list of them.

use super::super::*;

/// The sweep from `start` to `end` in steps of `step` degrees.
fn sweep(start: f64, end: f64, step: f64) -> TiltSweep {
    TiltSweep::of(start, end, TiltStep::nearest(step))
}

#[test]
fn the_rendered_count_equals_the_enumeration() {
    const RANGES: [(f64, f64); 8] = [
        (-90.0, 90.0),
        (-10.0, 10.0),
        (-25.0, 20.0),
        (10.0, 20.0),
        (-20.0, -10.0),
        (0.0, 30.0),
        (0.0, 0.0),
        (5.0, 5.0),
    ];
    const STEPS: [f64; 7] = [0.125, 0.3, 0.5, 0.7, 1.0, 3.333_334, 5.0];
    for axes in 1..=4_usize {
        let chosen: Vec<usize> = (0..axes).collect();
        for (start, end) in RANGES {
            for step in STEPS {
                let plan = FramePlan::of(&chosen, start, end, step);
                let listed = (0..plan.total())
                    .filter(|&index| !plan.is_repeat(index))
                    .count();
                assert_eq!(
                    rendered_pose_count(axes, sweep(start, end, step)),
                    listed,
                    "{axes} axes, {start} to {end} by {step}"
                );
            }
        }
    }
    for (start, end, step, one, two) in [
        (-90.0, 90.0, 0.3, 601, 1202),
        (-25.0, 20.0, 0.3, 151, 434),
        (10.0, 20.0, 0.7, 15, 112),
        (0.0, 0.0, 1.0, 1, 1),
        (5.0, 5.0, 1.0, 1, 12),
        (-10.0, 10.0, 3.333_334, 6, 22),
        (10.0, -10.0, 1.0, 0, 0),
    ] {
        let wanted = sweep(start, end, step);
        let counted = (rendered_pose_count(1, wanted), rendered_pose_count(2, wanted));
        assert_eq!(counted, (one, two), "{start} to {end} by {step}");
    }
    assert_eq!(rendered_pose_count(0, sweep(-10.0, 10.0, 1.0)), 0);
}

#[test]
fn the_rendered_count_makes_no_pose_list() {
    let wanted = sweep(-90.0, 90.0, 0.01);
    let before = POSE_LISTS.with(std::cell::Cell::get);
    assert_eq!(wanted.rendered_count(4), 72_004);
    assert_eq!(POSE_LISTS.with(std::cell::Cell::get), before);
}

#[test]
fn an_angle_is_on_a_leg_only_at_a_whole_step_or_at_its_end() {
    const STEP: i64 = 300_000;
    for (from, to, step, angle, on) in [
        (0, 1_000_000, STEP, 0, true),
        (0, 1_000_000, STEP, 300_000, true),
        // The last whole step is not visited: the pinned end takes its place.
        (0, 1_000_000, STEP, 900_000, false),
        (0, 1_000_000, STEP, 1_000_000, true),
        (0, 1_000_000, STEP, 600_001, false),
        (0, 1_000_000, STEP, 1_200_000, false),
        (0, 1_000_000, STEP, -300_000, false),
        (1_000_000, 0, STEP, 1_000_000, true),
        (1_000_000, 0, STEP, 700_000, true),
        (1_000_000, 0, STEP, 100_000, false),
        (1_000_000, 0, STEP, 0, true),
        (1_000_000, 0, STEP, 300_000, false),
        (5, 5, STEP, 5, true),
        (5, 5, STEP, 6, false),
        (0, 10_000_000, 3_333_334, 6_666_668, true),
        (0, 10_000_000, 3_333_334, 10_000_000, true),
        (0, 10_000_000, 3_333_334, 10_000_002, false),
    ] {
        assert_eq!(
            on_leg(from, to, step, angle),
            on,
            "{angle} on {from} to {to} by {step}"
        );
    }
}
