//! Many poses of one stone, evaluated across threads.
//!
//! A tilt sweep is 724 independent pure evaluations (4 axes x 181 poses) of the same
//! prepared stone ([`PreparedEval`]). The functions here
//! spread them over `std::thread::scope` workers (a fixed split, or, for a stepped sweep,
//! workers pulling approved poses in order) and write every result to the slot its pose
//! owns, so the output arrays are bit-identical to the serial loop's whatever the thread
//! count. Nothing is reduced across threads: the callers' f64 means still run serially, in
//! the original order, over the finished arrays.
//!
//! Only the Fire-less pass is used ([`MetricsWanted::CONSUMED_ONLY`]): the sweeps read
//! brilliance, extinction and windowing only.

use std::{
    num::NonZeroUsize,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use super::{
    evaluate::{MetricsWanted, evaluate_pose, placeholder_metrics},
    finished::FinishedStone,
    prepared::PreparedEval,
    profile::{EVALUATIONS_PER_AXIS, HALF_AXIS_PITCH_DEG},
};
use crate::optics::{materials::GemMaterial, raytracer::EnvironmentSource};

/// Most worker threads one sweep uses. Past ~16 the 181-pose axes run out of work to split
/// and the fixed cost of a scoped thread stops paying back.
pub(super) const MAX_SWEEP_THREADS: usize = 16;

/// Gate checks made ahead of one batch of evaluations, per worker thread, when a stepped
/// sweep runs in parallel: a cancel is honoured within about this many evaluations per
/// thread (a few milliseconds), and the progress callback runs on the calling thread only.
const GATE_CHUNK_PER_THREAD: usize = 4;

/// One axis's curves, `[brilliance, extinction, windowing]`, each indexed like
/// `TILT_ANGLES_DEG` (181 points, -90 to +90 degrees).
pub(super) type AxisCurves = [[f32; EVALUATIONS_PER_AXIS]; 3];

/// The curves of a sweep, one [`AxisCurves`] per azimuth, and whether they were measured:
/// `false` when the stone has no planes and every value is the neutral placeholder.
#[derive(Default)]
pub(super) struct AxesSweep {
    pub(super) axes: Vec<AxisCurves>,
    pub(super) measured: bool,
}

/// How many threads a sweep uses: `max_threads` (or the machine's parallelism when `None`),
/// at least 1 and at most [`MAX_SWEEP_THREADS`]; always 1 on `wasm32`, which cannot spawn.
pub(super) fn resolve_threads(max_threads: Option<usize>) -> usize {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    let available = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    max_threads.unwrap_or(available).clamp(1, MAX_SWEEP_THREADS)
}

/// `[brilliance, extinction, windowing]` of one pose, Fire-less. `None` (no planes) reports
/// the neutral placeholder values for every pose, like the full entry points.
fn consumed_at(prepared: Option<&PreparedEval<'_>>, cam_yaw: f32, cam_pitch: f32) -> [f32; 3] {
    let metrics = prepared.map_or_else(placeholder_metrics, |prepared| {
        evaluate_pose(
            prepared,
            cam_yaw,
            cam_pitch,
            MetricsWanted::CONSUMED_ONLY,
            None,
        )
    });
    [
        metrics.brilliance_pct,
        metrics.extinction_pct,
        metrics.windowing_pct,
    ]
}

/// Evaluates every `(yaw, pitch)` pose (radians) and returns `[brilliance, extinction,
/// windowing]` for each, in pose order.
///
/// With `threads > 1` worker `t` takes poses `t, t + threads, t + 2 * threads, ...`: a
/// static interleaved split (the cost of a pose varies with how much of the stone it
/// sees, so interleaving balances better than contiguous ranges) with no shared state and
/// no scheduling dependence. The worker results are scattered back to their pose slots by
/// the calling thread.
pub(super) fn run_poses(
    prepared: Option<&PreparedEval<'_>>,
    poses: &[(f32, f32)],
    threads: usize,
) -> Vec<[f32; 3]> {
    let threads = threads.clamp(1, poses.len().max(1));
    if threads == 1 {
        return poses
            .iter()
            .map(|&(yaw, pitch)| consumed_at(prepared, yaw, pitch))
            .collect();
    }
    let per_thread: Vec<Vec<[f32; 3]>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(threads);
        for first in 0..threads {
            handles.push(scope.spawn(move || {
                poses
                    .iter()
                    .skip(first)
                    .step_by(threads)
                    .map(|&(yaw, pitch)| consumed_at(prepared, yaw, pitch))
                    .collect::<Vec<_>>()
            }));
        }
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    let mut out = vec![[0.0f32; 3]; poses.len()];
    for (first, values) in per_thread.iter().enumerate() {
        for (k, value) in values.iter().enumerate() {
            out[first + k * threads] = *value;
        }
    }
    out
}

/// The 181 `(yaw, pitch)` poses of one axis in evaluation order: the shared table-up pole,
/// then pitches `0..=89` at the positive azimuth, then at `positive + 180` degrees (see
/// `evaluate_full_axis_profile_at_azimuth` for the geometry).
fn axis_poses(positive_azimuth_deg: f32) -> [(f32, f32); EVALUATIONS_PER_AXIS] {
    let positive = positive_azimuth_deg.to_radians();
    let negative = (positive_azimuth_deg + 180.0).to_radians();
    let mut poses = [(positive, 90.0f32.to_radians()); EVALUATIONS_PER_AXIS];
    for (index, &deg) in HALF_AXIS_PITCH_DEG.iter().enumerate() {
        let pitch = deg.to_radians();
        poses[1 + index] = (positive, pitch);
        poses[1 + HALF_AXIS_PITCH_DEG.len() + index] = (negative, pitch);
    }
    poses
}

/// Where pose `job` of [`axis_poses`] lands in the 181-point tilt-indexed curve: the pole
/// at tilt 0 (index 90), the positive half reversed into tilt `1..=90` (pitch `p` at index
/// `180 - p`), the negative half laid down directly at tilt `-90..=-1` (pitch `p` at `p`).
const fn tilt_slot(job: usize) -> usize {
    let half = HALF_AXIS_PITCH_DEG.len();
    if job == 0 {
        half
    } else if job <= half {
        2 * half - (job - 1)
    } else {
        job - 1 - half
    }
}

/// Lays one axis's `EVALUATIONS_PER_AXIS` per-pose results out as its three curves.
fn assemble_axis(triples: &[[f32; 3]]) -> AxisCurves {
    let mut curves = [[0.0f32; EVALUATIONS_PER_AXIS]; 3];
    for (job, triple) in triples.iter().enumerate() {
        let slot = tilt_slot(job);
        for (curve, &value) in curves.iter_mut().zip(triple) {
            curve[slot] = value;
        }
    }
    curves
}

/// What the workers of one gated parallel sweep share: how many poses the gate has approved,
/// how many the workers have claimed, and whether the sweep was stopped.
struct GateState {
    approved: usize,
    next: usize,
    stop: bool,
}

/// The state of a gated parallel sweep and the condition variable its threads wait on.
struct GateShared {
    state: Mutex<GateState>,
    wake: Condvar,
}

impl GateShared {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One worker of [`run_gated_parallel`]: claims approved pose indices in order until every
/// pose is claimed or the sweep is stopped, and returns `(pose index, result)` pairs.
fn gated_worker(
    shared: &GateShared,
    prepared: Option<&PreparedEval<'_>>,
    poses: &[(f32, f32)],
) -> Vec<(usize, [f32; 3])> {
    let mut results = Vec::new();
    loop {
        let job = {
            let mut state = shared.lock();
            loop {
                if state.stop || state.next >= poses.len() {
                    return results;
                }
                if state.next < state.approved {
                    let job = state.next;
                    state.next += 1;
                    break job;
                }
                state = shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // The calling thread may be waiting for this claim.
        shared.wake.notify_all();
        let (yaw, pitch) = poses[job];
        results.push((job, consumed_at(prepared, yaw, pitch)));
    }
}

/// [`run_poses`] for a stepped sweep on `threads` workers that live for the whole sweep.
/// Before each pose `gate(axis)` is asked on the calling thread, `chunk` poses at a time; the
/// workers pull approved poses in order, and the next chunk is approved once the poses before
/// the current chunk are claimed, so progress runs about `chunk` poses ahead of the work. The
/// first `false` stops the whole sweep (`None`, nothing further is asked). Every result lands
/// in the slot its pose owns, so the output equals the serial loop's, bit for bit.
fn run_gated_parallel(
    prepared: Option<&PreparedEval<'_>>,
    poses: &[(f32, f32)],
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Option<Vec<[f32; 3]>> {
    let total = poses.len();
    let shared = GateShared {
        state: Mutex::new(GateState {
            approved: 0,
            next: 0,
            stop: false,
        }),
        wake: Condvar::new(),
    };
    let shared = &shared;
    let (per_thread, cancelled) = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| scope.spawn(move || gated_worker(shared, prepared, poses)))
            .collect();
        let mut cancelled = false;
        for start in (0..total).step_by(chunk) {
            let end = (start + chunk).min(total);
            if !(start..end).all(|job| gate(job / EVALUATIONS_PER_AXIS)) {
                cancelled = true;
                break;
            }
            shared.lock().approved = end;
            shared.wake.notify_all();
            // Wait until every pose before this chunk is claimed; give up if the workers are
            // gone (a worker panicked), the join below reports it.
            let mut state = shared.lock();
            while state.next < start
                && !handles
                    .iter()
                    .all(std::thread::ScopedJoinHandle::is_finished)
            {
                state = shared
                    .wake
                    .wait_timeout(state, Duration::from_millis(20))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            drop(state);
        }
        if cancelled {
            shared.lock().stop = true;
            shared.wake.notify_all();
        }
        let per_thread: Vec<Vec<(usize, [f32; 3])>> = handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect();
        (per_thread, cancelled)
    });
    if cancelled {
        return None;
    }
    let mut out = vec![[0.0f32; 3]; total];
    for (job, value) in per_thread.into_iter().flatten() {
        out[job] = value;
    }
    Some(out)
}

/// Full-axis profiles for every azimuth of `azimuths_deg`, evaluated `chunk` poses at a
/// time. Before each pose `gate(axis)` is asked on the calling thread; the first `false`
/// stops the whole sweep (`None`, nothing further is asked), exactly the cancel semantics
/// of the serial stepped sweep. With several threads the poses after a batch of approvals are
/// evaluated by workers that live for the whole sweep (see [`run_gated_parallel`]), so
/// progress runs about `chunk` poses ahead of the work.
fn evaluate_axes(
    prepared: Option<&PreparedEval<'_>>,
    azimuths_deg: &[f32],
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Option<Vec<AxisCurves>> {
    let poses: Vec<(f32, f32)> = azimuths_deg
        .iter()
        .flat_map(|&azimuth_deg| axis_poses(azimuth_deg))
        .collect();
    let total = poses.len();
    let chunk = chunk.clamp(1, total.max(1));
    let triples = if threads > 1 && total > 0 {
        run_gated_parallel(prepared, &poses, threads, chunk, gate)?
    } else {
        let mut triples = vec![[0.0f32; 3]; total];
        let mut start = 0;
        while start < total {
            let end = (start + chunk).min(total);
            for job in start..end {
                if !gate(job / EVALUATIONS_PER_AXIS) {
                    return None;
                }
            }
            triples[start..end].copy_from_slice(&run_poses(prepared, &poses[start..end], 1));
            start = end;
        }
        triples
    };
    Some(
        triples
            .as_chunks::<EVALUATIONS_PER_AXIS>()
            .0
            .iter()
            .map(|chunk| assemble_axis(chunk))
            .collect(),
    )
}

/// The full-axis profile of each azimuth in `azimuths_deg`, with no cancel hook: one
/// prepared stone, every pose in one parallel batch. `max_threads` caps the workers
/// (`None` = the machine's parallelism, at most [`MAX_SWEEP_THREADS`]).
pub(super) fn sweep_axes(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
) -> AxesSweep {
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment);
    // The gate never answers `false`, so the sweep is never stopped.
    let axes = evaluate_axes(
        prepared.as_ref(),
        azimuths_deg,
        resolve_threads(max_threads),
        usize::MAX,
        &mut |_| true,
    )
    .unwrap_or_default();
    AxesSweep {
        axes,
        measured: prepared.is_some(),
    }
}

/// [`sweep_axes`] with `gate(axis)` asked before every pose (see [`evaluate_axes`]); `None`
/// when the gate stopped the sweep.
pub(super) fn sweep_axes_gated(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Option<AxesSweep> {
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment);
    let threads = resolve_threads(max_threads);
    // Serial (wasm, or one thread): ask, evaluate, ask, ... exactly as before. Parallel:
    // ask a few evaluations per thread ahead, then run that batch across the workers.
    let chunk = if threads > 1 {
        threads * GATE_CHUNK_PER_THREAD
    } else {
        1
    };
    let axes = evaluate_axes(prepared.as_ref(), azimuths_deg, threads, chunk, gate)?;
    Some(AxesSweep {
        axes,
        measured: prepared.is_some(),
    })
}

#[cfg(test)]
mod tests {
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
        use crate::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let prepared =
            PreparedEval::new(StoneGeometry::planes_only(&planes), &material, environment);
        let poses: Vec<(f32, f32)> = (0..23u8)
            .map(|i| (f32::from(i) * 0.3, f32::from(i) * 0.06))
            .collect();
        let serial = run_poses(prepared.as_ref(), &poses, 1);
        for threads in [2, 3, 7, 64] {
            let threaded = run_poses(prepared.as_ref(), &poses, threads);
            let bits = |rows: &[[f32; 3]]| -> Vec<u32> {
                rows.iter().flatten().map(|v| v.to_bits()).collect()
            };
            assert_eq!(bits(&serial), bits(&threaded), "threads = {threads}");
        }
    }

    /// The gated parallel sweep returns the serial loop's results bit for bit, asks the gate
    /// for every pose once, and stops at the first refusal.
    #[test]
    fn the_gated_parallel_sweep_is_the_serial_batch() {
        use crate::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let prepared =
            PreparedEval::new(StoneGeometry::planes_only(&planes), &material, environment);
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
            .expect("a gate that never refuses does not stop the sweep");
            assert_eq!(asked, poses.len());
            let bits = |rows: &[[f32; 3]]| -> Vec<u32> {
                rows.iter().flatten().map(|v| v.to_bits()).collect()
            };
            assert_eq!(bits(&serial), bits(&gated), "threads = {threads}");
        }
        let mut asked = 0;
        let stopped = run_gated_parallel(prepared.as_ref(), &poses, 3, 4, &mut |_| {
            asked += 1;
            asked <= 6
        });
        assert!(stopped.is_none());
        assert_eq!(asked, 7);
    }

    /// The gate of a sweep over two azimuths gets axis 0 for the first 181 poses and axis 1 from
    /// the 182nd, in order, serial or parallel, and the first refusal stops the asking.
    #[test]
    fn the_gate_is_asked_with_the_axis_of_each_pose() {
        use crate::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        for threads in [Some(1), Some(3)] {
            let mut axes_asked: Vec<usize> = Vec::new();
            let swept = sweep_axes_gated(
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                &material,
                environment,
                &[0.0, 45.0],
                threads,
                &mut |axis| {
                    axes_asked.push(axis);
                    axes_asked.len() < 190
                },
            );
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
}
