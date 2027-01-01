//! Tests of the pose batch: the tilt-slot map, the threaded and gated sweeps against the
//! serial loop, the single worker team of a gated sweep, and the axis the gate is asked with.

use super::*;
use crate::geometry::tool::StoneGeometry;

/// The slot map is a bijection onto the 181 tilt indices, with the pole at 90 and the
/// two edge-on poses at the ends.
#[test]
fn every_pose_lands_in_its_own_tilt_slot() {
    let mut seen = [false; EVALUATIONS_PER_AXIS];
    for job in 0..EVALUATIONS_PER_AXIS {
        let slot = tilt_slot(job);
        assert!(!seen[slot], "slot {slot} taken twice");
        seen[slot] = true;
    }
    assert!(seen.iter().all(|&taken| taken));
    assert_eq!(tilt_slot(0), 90);
    // Pitch 0 at the positive azimuth is tilt +90 (index 180), at the negative -90.
    assert_eq!(tilt_slot(1), 180);
    assert_eq!(tilt_slot(91), 0);
    // Pitch 89 is one degree off table-up: tilt +1 / -1.
    assert_eq!(tilt_slot(90), 91);
    assert_eq!(tilt_slot(180), 89);
}

/// The threaded split returns what the serial loop does, bit for bit, for any thread
/// count (including more threads than poses).
#[test]
fn the_threaded_batch_is_the_serial_batch() {
    use crate::geometry::cuts::StandardGemCuts;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let prepared = PreparedEval::new(StoneGeometry::planes_only(&planes), &material);
    let poses: Vec<(f32, f32)> = (0..23u8)
        .map(|i| (f32::from(i) * 0.3, f32::from(i) * 0.06))
        .collect();
    let serial = run_poses(prepared.as_ref(), &poses, 1);
    for threads in [2, 3, 7, 64] {
        let threaded = run_poses(prepared.as_ref(), &poses, threads);
        let bits = |rows: &[PoseReading]| -> Vec<u32> {
            rows.iter()
                .filter_map(|row| row.value)
                .flatten()
                .map(f32::to_bits)
                .collect()
        };
        assert_eq!(bits(&serial), bits(&threaded), "threads = {threads}");
        assert_eq!(serial, threaded, "pose coverage for {threads} threads");
    }
}

/// The gated parallel sweep returns the serial loop's results bit for bit, asks the gate
/// for every pose once, and stops at the first refusal.
#[test]
fn the_gated_parallel_sweep_is_the_serial_batch() {
    use crate::geometry::cuts::StandardGemCuts;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let prepared = PreparedEval::new(StoneGeometry::planes_only(&planes), &material);
    let poses: Vec<(f32, f32)> = (0..23u8)
        .map(|i| (f32::from(i) * 0.3, f32::from(i) * 0.06))
        .collect();
    let serial = run_poses(prepared.as_ref(), &poses, 1);
    for (threads, chunk) in [(2, 1), (3, 5), (4, 100)] {
        let mut asked = 0;
        let gated = run_gated_parallel(prepared.as_ref(), &poses, threads, chunk, &mut |_| {
            asked += 1;
            true
        })
        .expect("the workers start")
        .expect("a gate that never refuses does not stop the sweep");
        assert_eq!(asked, poses.len());
        let bits = |rows: &[PoseReading]| -> Vec<u32> {
            rows.iter()
                .filter_map(|row| row.value)
                .flatten()
                .map(f32::to_bits)
                .collect()
        };
        assert_eq!(bits(&serial), bits(&gated), "threads = {threads}");
        assert_eq!(serial, gated, "gated coverage for {threads} threads");
    }
    let mut asked = 0;
    let stopped = run_gated_parallel(prepared.as_ref(), &poses, 3, 4, &mut |_| {
        asked += 1;
        asked <= 6
    })
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(asked, 7);
}

/// One thread team serves the whole gated sweep. With 3 threads and 23 poses in
/// chunks of 4 (six approval rounds) exactly 3 workers start, not 3 per round, and
/// together they claim every pose once; a refusal still leaves the same 3 workers.
#[test]
fn a_gated_sweep_starts_its_workers_once() {
    use crate::geometry::cuts::StandardGemCuts;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let prepared = PreparedEval::new(StoneGeometry::planes_only(&planes), &material);
    let poses: Vec<(f32, f32)> = (0..23u8)
        .map(|i| (f32::from(i) * 0.3, f32::from(i) * 0.06))
        .collect();
    let (swept, (started, claims)) =
        gated_sweep(prepared.as_ref(), &poses, 3, 4, &mut |_| true).expect("the workers start");
    assert!(swept.is_some());
    assert_eq!(started, 3, "one team for all six approval rounds");
    assert_eq!(claims.len(), 3);
    assert_eq!(claims.iter().sum::<usize>(), poses.len());

    let mut asked = 0;
    let (stopped, (started, _)) = gated_sweep(prepared.as_ref(), &poses, 3, 4, &mut |_| {
        asked += 1;
        asked <= 9
    })
    .expect("the workers start");
    assert!(stopped.is_none());
    assert_eq!(started, 3);
}

/// The ungated sweep returns one curve set per azimuth, the very readings of a gated
/// sweep whose gate approves everything, serial or parallel (it never falls back to an
/// empty default).
#[test]
fn the_ungated_sweep_has_every_azimuth_and_equals_the_approving_gated_sweep() {
    use crate::geometry::cuts::StandardGemCuts;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    for threads in [Some(1), Some(3)] {
        let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
        let ungated = sweep_axes(stone(), &material, &[0.0, 45.0], threads);
        assert_eq!(ungated.axes.len(), 2, "threads {threads:?}");
        let gated = sweep_axes_gated(stone(), &material, &[0.0, 45.0], threads, &mut |_| true)
            .expect("the workers start")
            .expect("an approving gate does not stop the sweep");
        assert!(ungated.axes == gated.axes, "threads {threads:?}");
    }
}

/// Job 0 is the pole, which is the rating's own pose and belongs to axis 0; job `j >= 1`
/// belongs to axis `(j - 1) / 180`. Fails when the pole is counted to the first axis's 180.
#[test]
fn the_first_job_is_the_pole_and_belongs_to_axis_zero() {
    assert_eq!([0, 1, 180, 181, 720].map(axis_of_job), [0, 0, 0, 1, 3]);
    assert_eq!([360, 361, 540, 541].map(axis_of_job), [1, 2, 2, 3]);
    let poses = sweep_poses(&[45.0, 90.0]);
    assert_eq!(poses[0], (0.0, FACE_UP_PITCH));
    // The first pose of each axis: pitch 0 at its positive azimuth.
    assert_eq!(poses[1], (45.0_f32.to_radians(), 0.0));
    assert_eq!(poses[181], (90.0_f32.to_radians(), 0.0));
}

/// The jobs of a sweep are exactly the pole and 180 poses of each axis, 721 in all, and
/// they fill 724 slots, the pole four of them; one axis alone is 181. Fails when a pose is
/// missing, also when another stands in its place so that the count is right.
#[test]
fn job_membership_matches_slots() {
    let bits = |poses: &[(f32, f32)]| {
        let mut bits: Vec<(u32, u32)> = poses
            .iter()
            .map(|&(yaw, pitch)| (yaw.to_bits(), pitch.to_bits()))
            .collect();
        bits.sort_unstable();
        bits
    };
    let mut wanted = vec![(0.0_f32, FACE_UP_PITCH)];
    for azimuth in [0.0_f32, 45.0, 90.0, 135.0] {
        for pitch in 0..90_u8 {
            let pitch = f32::from(pitch).to_radians();
            wanted.push((azimuth.to_radians(), pitch));
            wanted.push(((azimuth + 180.0).to_radians(), pitch));
        }
    }
    let jobs = sweep_poses(&[0.0, 45.0, 90.0, 135.0]);
    assert_eq!(jobs.len(), 721);
    assert_eq!(sweep_jobs(4), 721);
    assert_eq!(bits(&jobs), bits(&wanted));
    // Control: one job twice and another not at all keeps the count and is told apart.
    let mut doubled = jobs;
    doubled[5] = doubled[6];
    assert_eq!(doubled.len(), 721);
    assert_ne!(bits(&doubled), bits(&wanted));
    assert_eq!(sweep_poses(&[45.0]).len(), 181);

    // Each job's number lands in the slot of its pose.
    let tagged = |job: usize| {
        let value = f32::from(u16::try_from(job).expect("a job of a sweep"));
        Observation::new(
            Some([value; 3]),
            crate::observation::ObservationCoverage::new(
                crate::observation::ObservationStatus::Measured,
                1,
                1,
            ),
        )
    };
    let readings: Vec<PoseReading> = (0..721).map(tagged).collect();
    let axes = assemble_axes(&readings);
    assert_eq!(axes.len(), 4);
    for (axis, slots) in axes.iter().enumerate() {
        let first = 1 + 180 * axis;
        assert_eq!(slots[90], tagged(0), "axis {axis}");
        for pitch in 0..90 {
            assert_eq!(
                slots[180 - pitch],
                tagged(first + pitch),
                "axis {axis} {pitch}"
            );
            assert_eq!(
                slots[pitch],
                tagged(first + 90 + pitch),
                "axis {axis} {pitch}"
            );
        }
    }
}

/// The gate of a sweep over two azimuths gets axis 0 for the pole and the 180 poses of the
/// first and axis 1 from the 182nd job, in order, serial or parallel, and the first refusal
/// stops the asking.
#[test]
fn the_gate_is_asked_with_the_axis_of_each_pose() {
    use crate::geometry::cuts::StandardGemCuts;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    for threads in [Some(1), Some(3)] {
        let mut axes_asked: Vec<usize> = Vec::new();
        let swept = sweep_axes_gated(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &material,
            &[0.0, 45.0],
            threads,
            &mut |axis| {
                axes_asked.push(axis);
                axes_asked.len() < 190
            },
        )
        .expect("the workers start");
        assert!(swept.is_none(), "threads {threads:?}");
        assert_eq!(axes_asked.len(), 190, "threads {threads:?}");
        assert!(
            axes_asked[..EVALUATIONS_PER_AXIS]
                .iter()
                .all(|&axis| axis == 0),
            "threads {threads:?}"
        );
        assert!(
            axes_asked[EVALUATIONS_PER_AXIS..]
                .iter()
                .all(|&axis| axis == 1),
            "threads {threads:?}"
        );
    }
}
