//! The pattern-search polish of one orientation: rotations of shrinking size about the stone's
//! own axes, each kept only when it strictly increases the scale.

use glam::DVec3;

use super::{
    objective::weighted,
    orient::{Quat, diagonal_perturbation, perturbation},
    ruled::PoseLimits,
    support::SupportWorkspace,
};

/// Initial step size in radians for pattern search polishing (6 degrees = 0.105 rad).
pub(super) const POLISH_START_STEP: f64 = 0.105;
/// Lower termination threshold for pattern search step size in radians (about 0.05 degrees).
///
/// The step is halved from [`POLISH_START_STEP`] until it falls below this, so the last step
/// tried is `0.105 / 64 = 0.00164 rad` (0.094 degrees).
pub(super) const POLISH_MIN_STEP: f64 = 0.000_872_5;
/// Steps below this also try moves about two axes at once. With the halving above these are
/// the last two step sizes, `0.00328` and `0.00164 rad`, where a single-axis search stalls on
/// the ridges of the scale function.
pub(super) const POLISH_DIAGONAL_BELOW: f64 = 4.0 * POLISH_MIN_STEP;
/// Most evaluations one single-axis step size may spend.
const POLISH_MAX_EVALS_PER_STEP: usize = 40;
/// Most evaluations one step size with diagonal moves may spend (five passes of 18 moves).
const POLISH_MAX_EVALS_DIAGONAL: usize = 90;

/// The scale, ranking key, centre and orientation a polish is currently at.
struct PolishPose {
    k: f64,
    /// The key of the pose under the polish's objective (`k` for the volume objective).
    key: f64,
    center: [f64; 3],
    quat: Quat,
}

/// The rotations one polish pass tries at `step`, in order: the six single-axis moves and,
/// when `diagonal`, the twelve moves about two axes at once.
pub(super) fn polish_moves(step: f64, diagonal: bool) -> Vec<Quat> {
    let mut moves = Vec::with_capacity(18);
    for axis in 0..3 {
        for sign in [1.0, -1.0] {
            moves.push(perturbation(axis, sign, step));
        }
    }
    if diagonal {
        for (first, second) in [(0, 1), (0, 2), (1, 2)] {
            for sign_first in [1.0, -1.0] {
                for sign_second in [1.0, -1.0] {
                    moves.push(diagonal_perturbation(
                        first,
                        second,
                        sign_first,
                        sign_second,
                        step,
                    ));
                }
            }
        }
    }
    moves
}

/// Applies the best strictly improving move of `moves` again and again until none improves
/// or `cap` evaluations are spent. A move improves when its key is
/// larger: the scale for the volume objective, the scale times the weight of a scored pass.
///
/// With a `guard` a move that improves on the best so far is verified against the mesh
/// (and replaced by the verified pose) before it counts; one that does not improve is
/// never verified.
fn polish_step(
    pose: &mut PolishPose,
    moves: &[Quat],
    cap: usize,
    vertices: &[[f64; 3]],
    region: &[(DVec3, f64)],
    workspace: &mut SupportWorkspace,
    limits: PoseLimits<'_, '_>,
) {
    let guard = limits.guard;
    let mut evals = 0;
    while evals < cap {
        let mut best: Option<(f64, Quat, [f64; 3])> = None;
        let mut best_key = pose.key;
        for delta in moves {
            if evals >= cap {
                break;
            }
            evals += 1;

            let cand_q = pose.quat.mul(*delta).normalize();
            let cand_axes = cand_q.columns();
            // A rule-restricted fit never leaves the rule's cone.
            if !limits.allows(&cand_axes) {
                continue;
            }
            let weight = limits.objective.scored_weight(&cand_axes);
            // A pose the scored rule gives nothing for never improves.
            if weight == Some(0.0) {
                continue;
            }
            let mut found = workspace.evaluate(&cand_axes, region, vertices);
            if let (Some(guard), Some(first)) = (guard, found)
                && weighted(first.0, weight) > best_key
            {
                found = workspace.verify_in_mesh(&cand_axes, vertices, guard, first);
            }
            if let Some((cand_k, cand_t)) = found {
                let cand_key = weighted(cand_k, weight);
                if cand_key > best_key {
                    best_key = cand_key;
                    best = Some((cand_k, cand_q, cand_t));
                }
            }
        }

        let Some((k, quat, center)) = best else {
            break;
        };
        *pose = PolishPose {
            k,
            key: best_key,
            center,
            quat,
        };
    }
}

/// Refines an orientation using pattern search down to a step of about 0.09 degrees.
///
/// The step starts at [`POLISH_START_STEP`] and is halved while it is at least
/// [`POLISH_MIN_STEP`]; the last two step sizes also try moves about two axes at once.
/// A move is only accepted when it strictly increases the scale, so the returned scale is
/// never below `init_k` (for the volume objective; a scored pass keeps its key from falling).
/// With a `guard` (see [`polish_step`]) `init_k` must already be a verified scale, and every
/// pose reached is. Returns the scale, the centre, the orientation and the key of the pose.
pub(super) fn polish_orientation(
    init_quat: Quat,
    init_k: f64,
    init_t: [f64; 3],
    vertices: &[[f64; 3]],
    region: &[(DVec3, f64)],
    workspace: &mut SupportWorkspace,
    limits: PoseLimits<'_, '_>,
) -> (f64, [f64; 3], Quat, f64) {
    let mut pose = PolishPose {
        k: init_k,
        key: limits.objective.key(init_k, &init_quat.columns()),
        center: init_t,
        quat: init_quat,
    };

    let mut step = POLISH_START_STEP;
    loop {
        if step < POLISH_MIN_STEP {
            break;
        }
        let diagonal = step < POLISH_DIAGONAL_BELOW;
        let cap = if diagonal {
            POLISH_MAX_EVALS_DIAGONAL
        } else {
            POLISH_MAX_EVALS_PER_STEP
        };
        let moves = polish_moves(step, diagonal);
        polish_step(&mut pose, &moves, cap, vertices, region, workspace, limits);
        step *= 0.5;
    }

    (pose.k, pose.center, pose.quat, pose.key)
}
