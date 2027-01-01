//! The small decisions of `pgo_train` that depend on `PGO_SCALE` and `PLEOCHROMA_SAMPLES`.
//!
//! They are pure functions. The example and `tests/pgo_train_estimator.rs` both use this module, so the values
//! are tested where they are used.

/// The tracer's samples per pixel: the `PLEOCHROMA_SAMPLES` text when it parses, else
/// `from_scale`, and never less than 1, so no frame is divided by zero samples.
#[must_use]
pub fn sample_count(env: Option<&str>, from_scale: u32) -> u32 {
    env.and_then(|text| text.trim().parse::<u32>().ok())
        .unwrap_or(from_scale)
        .max(1)
}

/// The share of the stepped tilt sweep that runs: `scale` limited to `0.0..=1.0`.
#[must_use]
pub const fn sweep_share(scale: f32) -> f32 {
    scale.clamp(0.0, 1.0)
}

/// Whether the parallel tilt sweep, which has no progress hook to stop it through, runs at
/// `scale`.
#[must_use]
pub const fn runs_parallel_sweep(scale: f32) -> bool {
    scale >= 0.25
}

/// Whether the stepped sweep goes on after `done` of `total` evaluations at `share`: always at
/// a full share, else until `ceil(total * share)` evaluations (at least one) are done.
#[must_use]
pub fn sweep_continues(done: usize, total: usize, share: f32) -> bool {
    if share >= 1.0 {
        return true;
    }
    let wanted = total as f32 * share;
    let limit = (0..=total).find(|&n| n as f32 >= wanted).unwrap_or(total);
    done < limit.max(1)
}
