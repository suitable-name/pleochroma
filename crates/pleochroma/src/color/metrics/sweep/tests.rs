use super::*;
use crate::{
    color::metrics::{
        FinishedStone, MetricsWanted, PoseFrame, TILT_ANGLES_DEG, canonical_environment,
        evaluate_full_axis_profile_at_azimuth, evaluate_full_axis_profile_at_azimuth_stepped,
        evaluate_gem_optical_metrics_finished, evaluate_pose_figures,
        ledger::{Head, Sky, test_stones::shallow_roof},
        model::FACE_GRID,
        pose_batch::{ExtrasRater, evaluate_axes, sweep_prepared, table_surface},
        small_tilt::small_tilt_mean,
    },
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::raytracer::camera::FACE_UP_PITCH,
};

mod extras;
mod window_onset;

fn bits(curves: &([f32; 181], [f32; 181], [f32; 181])) -> Vec<u32> {
    curves
        .0
        .iter()
        .chain(&curves.1)
        .chain(&curves.2)
        .map(|v| v.to_bits())
        .collect()
}

/// The full-axis function, re-derived from the pose entry point under the standard (tilt `t`
/// looks from pitch `90 - |t|`, at the axis azimuth for `t >= 0` and its opposite for
/// `t < 0`, and table-up at yaw 0), and the stepped variant: bit-identical, one gate call per
/// evaluation.
#[test]
fn a_full_axis_profile_is_the_metric_at_each_tilt_pose_and_the_stepped_one_matches() {
    // Five planes keep the 181 single poses quick.
    let planes = shallow_roof(40.0);
    let material = GemMaterial::diamond();
    let plain = evaluate_full_axis_profile_at_azimuth(&planes, &material, 45.0);
    // Control: the curve moves with the tilt, so a slot read at the wrong pose shows.
    assert!(plain.0.iter().any(|v| v.to_bits() != plain.0[90].to_bits()));
    for (index, &tilt) in TILT_ANGLES_DEG.iter().enumerate() {
        let azimuth = if tilt >= 0.0 { 45.0f32 } else { 225.0 };
        let yaw = if index == 90 {
            0.0
        } else {
            azimuth.to_radians()
        };
        let m = evaluate_gem_optical_metrics_finished(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &material,
            yaw,
            (90.0 - tilt.abs()).to_radians(),
            canonical_environment(),
        );
        assert_eq!(plain.0[index].to_bits(), m.brilliance_pct.to_bits());
        assert_eq!(plain.1[index].to_bits(), m.extinction_pct.to_bits());
        assert_eq!(plain.2[index].to_bits(), m.windowing_pct.to_bits());
    }
    let mut gate_calls = 0usize;
    let stepped =
        evaluate_full_axis_profile_at_azimuth_stepped(&planes, &material, 45.0, &mut || {
            gate_calls += 1;
            true
        })
        .expect("the workers start")
        .expect("never stopped");
    assert_eq!(bits(&stepped), bits(&plain));
    assert_eq!(gate_calls, EVALUATIONS_PER_AXIS);
}

/// An empty plane set sweeps to constant placeholder curves that a "windowing below X"
/// filter would pass; every profile of it is marked not measured, the tuple functions'
/// stone check says the same, and a stepped sweep carries the flag too.
#[test]
fn an_empty_plane_set_is_not_a_measured_profile() {
    let material = GemMaterial::diamond();
    let profiles = evaluate_all_axes_profiles(&[], &material);
    assert_eq!(profiles.len(), PROFILE_AZIMUTHS_DEG.len());
    for profile in &profiles {
        assert!(profile.windowing.iter().all(|&w| w < 20.0));
        assert!(!profile.measured);
    }
    let passing = profiles
        .iter()
        .filter(|profile| profile.measured && profile.windowing.iter().all(|&w| w < 20.0))
        .count();
    assert_eq!(
        passing, 0,
        "a filter that skips unmeasured results passes none"
    );
    let stepped = evaluate_all_axes_profiles_stepped(&[], &material, &mut |_| true)
        .expect("the workers start")
        .expect("never stopped");
    assert!(stepped.iter().all(|profile| !profile.measured));
    assert!(!crate::color::metrics::profile_is_measured(
        StoneGeometry::planes_only(&[])
    ));
    let planes = StandardGemCuts::standard_round_brilliant();
    assert!(crate::color::metrics::profile_is_measured(
        StoneGeometry::planes_only(&planes)
    ));
}

#[test]
fn the_stepped_sweep_reports_every_evaluation_and_stops_when_told() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut seen = Vec::new();
    let stopped = evaluate_all_axes_profiles_stepped(&planes, &material, &mut |p| {
        seen.push(p);
        seen.len() < 190
    })
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(seen.len(), 190, "nothing is asked for after the refusal");
    let first = SweepProgress {
        axis: 0,
        done: 0,
        total: 721,
    };
    assert_eq!(seen[0], first);
    assert_eq!(seen[180].axis, 0);
    assert_eq!(
        seen[181].axis, 1,
        "the second axis starts after the pole and the 180 poses of the first"
    );
    assert_eq!(seen[181].done, 181);
    assert_eq!(total_evaluations(), 721);
}

fn window_of(max_tilt_deg: u16) -> TiltWindow {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    evaluate_tilt_window_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        None,
        max_tilt_deg,
        &AtomicBool::new(false),
    )
    .expect("not cancelled")
}

/// A window of 30 degrees is 244 entries from 241 poses.
#[test]
fn a_window_of_thirty_degrees_traces_241_poses_for_244_entries() {
    let (poses, slots) = window_poses(30);
    assert_eq!(poses.len(), 241);
    assert_eq!(slots.len(), 240);
    let mut entries: Vec<(usize, usize)> = slots;
    entries.extend((0..4).map(|axis| (axis, 90)));
    entries.sort_unstable();
    entries.dedup();
    assert_eq!(entries.len(), 244);
}

/// Each entry of a window is bit-equal to the entry of the whole profile; at 90 it is the
/// whole profile; the means of a whole profile are the means of its window of 90.
#[test]
fn a_window_holds_the_entries_of_the_whole_profile() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let whole = evaluate_all_axes_profiles_finished_threaded(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        &material,
        None,
    );
    let window = window_of(30);
    assert_eq!(window.max_tilt_deg, 30);
    assert_eq!(window.axes.len(), 4);
    for (axis, (cut, full)) in window.axes.iter().zip(&whole).enumerate() {
        for (index, tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            if tilt.abs() > 30.0 {
                continue;
            }
            assert_eq!(
                cut.brilliance[index].to_bits(),
                full.brilliance[index].to_bits()
            );
            assert_eq!(
                cut.extinction[index].to_bits(),
                full.extinction[index].to_bits()
            );
            assert_eq!(
                cut.windowing[index].to_bits(),
                full.windowing[index].to_bits()
            );
        }
        assert_eq!(
            cut.windowing[90].to_bits(),
            window.axes[0].windowing[90].to_bits(),
            "axis {axis}"
        );
        assert!(cut.measured);
    }
    let full_window = window_of(90);
    // A window carries no extras; the whole profile carries them on every axis.
    assert!(whole.iter().all(|profile| profile.extras.is_some()));
    let curves: Vec<AxisProfile> = whole
        .iter()
        .map(|profile| AxisProfile {
            extras: None,
            ..*profile
        })
        .collect();
    assert_eq!(full_window.axes, curves);
    let means = tilt_window_means(&full_window);
    let within = tilt_window_means_within(&full_window, 90).expect("inside the window");
    assert_eq!(means, within);
    let inner = tilt_window_means_within(&full_window, 30).expect("inside the window");
    let own = tilt_window_means(&window);
    assert!((inner.windowing - own.windowing).abs() < 1e-3);
    assert!(tilt_window_means_within(&window, 45).is_none());
}

/// Brilliance, Extinction and Windowing of one entry of a profile, as bits.
fn entry(profile: &AxisProfile, index: usize) -> [u32; 3] {
    [
        profile.brilliance[index],
        profile.extinction[index],
        profile.windowing[index],
    ]
    .map(f32::to_bits)
}

/// The three curves of the pose entry point of the sweep's set, as bits.
fn pose_entry(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    pose: (f32, f32),
    sky: &Sky,
) -> [u32; 3] {
    let value = evaluate_pose_figures(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        pose,
        FACE_GRID,
        sky,
        Head::soft(16.0),
        MetricsWanted::CONSUMED_ONLY,
    )
    .d_line
    .value
    .expect("the pose is measured");
    [
        value.brilliance_pct,
        value.extinction_pct,
        value.windowing_pct,
    ]
    .map(f32::to_bits)
}

/// Index 90 of every axis is the table-up figure of the rating, in all three families.
/// Fails when a family traces the pole at its axis's yaw or at another pitch.
#[test]
fn index_ninety_is_the_table_up_figure_on_every_axis() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let m = evaluate_gem_optical_metrics_finished(
        stone,
        &material,
        0.0,
        FACE_UP_PITCH,
        canonical_environment(),
    );
    let table_up = [m.brilliance_pct, m.extinction_pct, m.windowing_pct].map(f32::to_bits);

    let all = evaluate_all_axes_profiles(&planes, &material);
    assert_eq!(all.len(), 4);
    for profile in &all {
        assert_eq!(entry(profile, 90), table_up);
    }
    for azimuth in PROFILE_AZIMUTHS_DEG {
        let one = AxisProfile::from(evaluate_full_axis_profile_at_azimuth(
            &planes, &material, azimuth,
        ));
        assert_eq!(entry(&one, 90), table_up, "azimuth {azimuth}");
    }
    let window = window_of(10);
    for profile in &window.axes {
        assert_eq!(entry(profile, 90), table_up);
    }
}

/// A round brilliant reads the same along axes a quarter turn apart, which is a symmetry
/// of its eight-fold cut. Fails when the two halves or two axes are laid into each other's
/// slots.
#[test]
fn a_round_brilliant_has_equal_curves_on_axes_zero_and_ninety() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let all = evaluate_all_axes_profiles(&planes, &GemMaterial::diamond());
    let (zero, ninety) = (&all[0], &all[2]);
    for index in 0..TILT_ANGLES_DEG.len() {
        for (name, a, b) in [
            (
                "brilliance",
                zero.brilliance[index],
                ninety.brilliance[index],
            ),
            (
                "extinction",
                zero.extinction[index],
                ninety.extinction[index],
            ),
            ("windowing", zero.windowing[index], ninety.windowing[index]),
        ] {
            assert!((a - b).abs() <= 0.5, "{name} at index {index}: {a} and {b}");
        }
    }
}

/// A tilt is rated as a rocked stone, under the dome that stays with the viewer. Fails
/// when the sweep reads the dome that turns with the stone.
#[test]
fn the_rated_motion_is_the_rocked_stone() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let all = evaluate_all_axes_profiles(&planes, &material);
    // Tilt +40 on the first axis: azimuth 0, pitch 50 degrees.
    let pose = (0.0_f32, 50.0_f32.to_radians());
    let stored = all[0].brilliance[130].to_bits();
    let viewer = pose_entry(&planes, &material, pose, &Sky::even_dome());
    let stone = pose_entry(&planes, &material, pose, &Sky::other_motion());
    assert_eq!(stored, viewer[0]);
    assert_ne!(stored, stone[0]);
}

/// A sweep traces the pole once and each of the 720 other poses once, serial or on
/// workers, stepped or not. Fails when the pole is traced per axis, and when one pose is traced
/// in place of another, which no count shows.
#[test]
fn a_sweep_traces_each_pose_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut wanted = vec![(0.0_f32, FACE_UP_PITCH)];
    for azimuth in [0.0_f32, 45.0, 90.0, 135.0] {
        for pitch in 0..90_u8 {
            let pitch = f32::from(pitch).to_radians();
            wanted.push((azimuth.to_radians(), pitch));
            wanted.push(((azimuth + 180.0).to_radians(), pitch));
        }
    }
    assert_eq!(wanted.len(), 721);
    let key = |frame: PoseFrame| {
        [frame.forward, frame.right].map(|axis| axis.to_array().map(f64::to_bits))
    };
    let mut wanted: Vec<_> = wanted
        .into_iter()
        .map(|(yaw, pitch)| key(PoseFrame::of(yaw, pitch)))
        .collect();
    wanted.sort_unstable();

    for (threads, stepped) in [(1, false), (4, false), (1, true), (4, true)] {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let eval = PreparedEval::new_finished(stone, &material).expect("planes");
        let axes = if stepped {
            evaluate_axes(
                Some(&eval),
                &PROFILE_AZIMUTHS_DEG,
                threads,
                threads,
                &mut |_| true,
            )
            .expect("the workers start")
            .expect("an approving gate completes")
        } else {
            sweep_prepared(Some(&eval), &PROFILE_AZIMUTHS_DEG, threads).axes
        };
        assert_eq!(axes.len(), 4);
        let mut traced: Vec<_> = eval.pose_probe().requests().into_iter().map(key).collect();
        traced.sort_unstable();
        let case = format!("threads {threads}, stepped {stepped}");
        assert_eq!(traced.len(), 721, "{case}");
        assert!(traced == wanted, "{case}: the set of poses");
    }

    // With the extras it is the same 721 traces, one for each pose.
    for (threads, chunk) in [(1, 1), (4, 4)] {
        let stone = FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let eval = PreparedEval::new_finished(stone, &material).expect("planes");
        let rater = ExtrasRater {
            prepared: Some(&eval),
            table: table_surface(stone.geometry()),
        };
        let axes = evaluate_axes(rater, &PROFILE_AZIMUTHS_DEG, threads, chunk, &mut |_| true)
            .expect("the workers start")
            .expect("an approving gate completes");
        assert_eq!(axes.len(), 4);
        assert!(axes[0][90].extras.table_brilliance >= 0.0);
        let mut traced: Vec<_> = eval.pose_probe().requests().into_iter().map(key).collect();
        traced.sort_unstable();
        assert_eq!(traced.len(), 721, "extras on {threads} threads");
        assert!(
            traced == wanted,
            "extras on {threads} threads: the set of poses"
        );
    }
}

/// A sweep pose is the pose entry point with the sweep's set, on both halves. Fails when
/// the sweep sums its trace with another counting rule, sky or head.
#[test]
fn a_sweep_pose_is_the_pose_figure() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let all = evaluate_all_axes_profiles(&planes, &material);
    // The second axis: tilts -30, +15 and +70 degrees.
    for (index, yaw, pitch) in [
        (60_usize, 225.0_f32, 60.0_f32),
        (105, 45.0, 75.0),
        (160, 45.0, 20.0),
    ] {
        let pose = (yaw.to_radians(), pitch.to_radians());
        let want = pose_entry(&planes, &material, pose, &Sky::standard());
        assert_eq!(entry(&all[1], index), want, "index {index}");
    }
}

/// The set of a sweep asks for no Fire and no Scintillation, so no rock is traced.
#[test]
fn the_sweeps_set_asks_for_no_rock_stack() {
    let without_rock = MetricsWanted {
        fire_and_scintillation: false,
    };
    assert_eq!(MetricsWanted::CONSUMED_ONLY, without_rock);
    assert_ne!(MetricsWanted::ALL, without_rock);
}

/// The small-tilt windowing is the mean of the eight entries of each tilt, and a window
/// narrower than 20 degrees has none.
#[test]
fn the_small_tilt_windowing_reads_the_eight_entries() {
    let window = window_of(20);
    let readings = small_tilt_windowing(&window).expect("20 degrees are inside");
    for (reading, &tilt) in readings.iter().zip(&SMALL_TILT_READ_DEG) {
        let mut values = [0.0_f32; SMALL_TILT_POSE_COUNT];
        for (pose, value) in values.iter_mut().enumerate() {
            let signed = if pose % 2 == 0 { -tilt } else { tilt };
            let entry = TILT_ANGLES_DEG
                .iter()
                .position(|&a| a == signed)
                .expect("entry");
            *value = window.axes[pose / 2].windowing[entry];
        }
        assert_eq!(reading.to_bits(), small_tilt_mean(&values).to_bits());
    }
    assert!(small_tilt_windowing(&window_of(15)).is_none());
}

/// A set flag stops the trace before any pose and gives `None`, in a window and at 90.
#[test]
fn a_cancelled_trace_gives_none() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let cancelled = AtomicBool::new(true);
    for range in [30u16, 90] {
        assert!(
            evaluate_tilt_window_finished_threaded(
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                &material,
                Some(1),
                range,
                &cancelled,
            )
            .is_none()
        );
    }
}

/// A flag set while the trace runs (a few milliseconds in, long before any of these traces
/// could finish) stops it too: the flag is read between batches in a window and at every
/// evaluation of a whole profile.
#[test]
fn a_flag_set_mid_trace_gives_none() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    for range in [30u16, 90] {
        let cancelled = AtomicBool::new(false);
        let window = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                cancelled.store(true, Ordering::Relaxed);
            });
            evaluate_tilt_window_finished_threaded(
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                &material,
                Some(1),
                range,
                &cancelled,
            )
        });
        assert!(window.is_none(), "range {range}");
    }
}
