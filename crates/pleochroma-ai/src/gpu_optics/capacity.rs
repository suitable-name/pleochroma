//! Source-based capacity sizing, not measured occupancy or autotuning.
#[cfg(any(test, feature = "cuda"))]
use super::OpticalError;
#[cfg(feature = "cuda")]
use cudarc::driver::{CudaContext, sys::CUdevice_attribute_enum as Attribute};

/// Device properties and calculated optical batching limits captured at service creation.
///
/// Limits are based on hardware and memory capacity, not measured throughput or occupancy.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct OpticalCapacity {
    /// Device name reported by CUDA.
    pub device_name: String,
    /// Zero-based CUDA device index shared with the neural training backend.
    pub device_ordinal: usize,
    /// Major component of the device's CUDA compute capability.
    pub compute_major: i32,
    /// Minor component of the device's CUDA compute capability.
    pub compute_minor: i32,
    /// Number of streaming multiprocessors reported by CUDA.
    pub multiprocessors: usize,
    /// Hardware maximum resident threads per streaming multiprocessor, not measured occupancy.
    pub threads_per_multiprocessor: usize,
    /// Free device memory in bytes at sizing time; not a reservation or a live reading.
    pub free_bytes_at_creation: usize,
    /// Total device memory in bytes reported by CUDA.
    pub total_bytes: usize,
    /// Scratch budget requested at startup via the operator setting or its default.
    pub requested_scratch_bytes: usize,
    /// Effective budget after capping the request to one eighth of device free memory.
    /// Includes the fixed spectral reserve and the variable ray/input arenas.
    pub scratch_budget_bytes: usize,
    /// Maximum Fast candidates combined into one native optical batch.
    pub max_fast_candidates: usize,
    /// Maximum Full-fidelity poses processed in one native ray-tracing tile.
    pub max_pose_tile: usize,
    /// Capacity of the bounded request channel, excluding work already held by the worker.
    pub queue_capacity: usize,
}
#[cfg(any(test, feature = "cuda"))]
const MIB: usize = 1024 * 1024;
#[cfg(any(test, feature = "cuda"))]
const FIXED_BYTES: usize = 64 * MIB;
#[cfg(any(test, feature = "cuda"))]
const MIN_SCRATCH_MIB: usize = 68;
#[cfg(any(test, feature = "cuda"))]
const MAX_SCRATCH_MIB: usize = 8192;
#[cfg(any(test, feature = "cuda"))]
const MAX_FAST_BATCH: usize = 256;
#[cfg(any(test, feature = "cuda"))]
pub(super) const TONE_CHUNK: usize = 128;
#[cfg(any(test, feature = "cuda"))]
pub(super) const MAX_BANDS_PER_AXIS: usize = 4096;
#[cfg(any(test, feature = "cuda"))]
pub(super) const MAX_TONE_PATHS: usize = 4096;

#[cfg(feature = "cuda")]
fn scratch_budget_mib() -> Result<usize, OpticalError> {
    match std::env::var("PLEOCHROMA_AI_OPTICS_SCRATCH_MIB") {
        Ok(value) => value.trim().parse().map_err(|_| {
            OpticalError::Unavailable(format!(
                "invalid PLEOCHROMA_AI_OPTICS_SCRATCH_MIB value {value:?}"
            ))
        }),
        Err(std::env::VarError::NotPresent) => Ok(512),
        Err(error) => Err(OpticalError::Unavailable(format!(
            "invalid PLEOCHROMA_AI_OPTICS_SCRATCH_MIB: {error}"
        ))),
    }
}

#[cfg(any(test, feature = "cuda"))]
const MIN_FAST_CANDIDATES: usize = 16;
#[cfg(any(test, feature = "cuda"))]
const DEFAULT_FAST_CANDIDATES: usize = 128;

/// Parses one `PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES` value. Mirrors `scratch_budget_mib` and
/// `scratch_budget`: an unparseable or out-of-range setting is refused with a diagnostic.
#[cfg(any(test, feature = "cuda"))]
fn candidate_ceiling_value(setting: Option<&str>) -> Result<usize, OpticalError> {
    let Some(value) = setting else {
        return Ok(DEFAULT_FAST_CANDIDATES);
    };
    let requested: usize = value.trim().parse().map_err(|_| {
        OpticalError::Unavailable(format!(
            "invalid PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES value {value:?}"
        ))
    })?;
    if !(MIN_FAST_CANDIDATES..=MAX_FAST_BATCH).contains(&requested) {
        return Err(OpticalError::Unavailable(format!(
            "PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES requested {requested}; expected {MIN_FAST_CANDIDATES}..={MAX_FAST_BATCH}"
        )));
    }
    Ok(requested)
}

#[cfg(feature = "cuda")]
fn candidate_ceiling() -> Result<usize, OpticalError> {
    match std::env::var("PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES") {
        Ok(value) => candidate_ceiling_value(Some(&value)),
        Err(std::env::VarError::NotPresent) => candidate_ceiling_value(None),
        Err(error) => Err(OpticalError::Unavailable(format!(
            "invalid PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES: {error}"
        ))),
    }
}

#[cfg(any(test, feature = "cuda"))]
fn scratch_budget(requested_mib: usize, free: usize) -> Result<(usize, usize), OpticalError> {
    if !(MIN_SCRATCH_MIB..=MAX_SCRATCH_MIB).contains(&requested_mib) {
        return Err(OpticalError::Unavailable(format!(
            "PLEOCHROMA_AI_OPTICS_SCRATCH_MIB requested {requested_mib} MiB; expected {MIN_SCRATCH_MIB}..={MAX_SCRATCH_MIB} MiB"
        )));
    }
    let requested = requested_mib.checked_mul(MIB).ok_or_else(|| {
        OpticalError::Unavailable("requested CUDA optical scratch exceeds addressable size".into())
    })?;
    let budget = (free / 8).min(requested);
    if budget < MIN_SCRATCH_MIB * MIB {
        return Err(OpticalError::Unavailable(format!(
            "CUDA optical scratch requested {requested_mib} MiB, but one eighth of {free} free device bytes gives only {budget} bytes; need at least {MIN_SCRATCH_MIB} MiB"
        )));
    }
    Ok((requested, budget))
}

#[cfg(any(test, feature = "cuda"))]
fn batch_limits(
    budget: usize,
    resident_threads: usize,
    requested_poses: usize,
    cells: usize,
    candidate_ceiling: usize,
) -> Result<(usize, usize, usize), OpticalError> {
    let overflow =
        || OpticalError::Unavailable("CUDA optical capacity calculation overflow".into());
    let cells_rays = cells
        .checked_mul(5)
        .filter(|&n| n > 0)
        .ok_or_else(overflow)?;
    let pose_rays = cells_rays.checked_mul(2).ok_or_else(overflow)?;
    if pose_rays > MAX_TONE_PATHS {
        return Err(OpticalError::Unavailable(
            "one face-up pose exceeds native tone path capacity".into(),
        ));
    }
    let rays = resident_threads.checked_mul(3).ok_or_else(overflow)?.max(1);
    let variable = budget.checked_sub(FIXED_BYTES).ok_or_else(overflow)?;
    let planes = crate::gpu_solid::REAL_PLANE_LIMIT;
    let tools = pleochroma::geometry::tool::MAX_TOOL_PRIMITIVES;
    // Geometric growth can hold a new arena of <2x the requested size and
    // the old arena of <1x during allocation. Reserve separate high-water
    // allowances for Full and Fast because their buffers remain resident.
    let pose_bytes = 3
        * (pose_rays * 12 * std::mem::size_of::<f32>()
            + (12 + 12 + 5) * std::mem::size_of::<u32>());
    let candidate_bytes = pose_bytes
        + 3 * (MAX_TONE_PATHS * 5 * std::mem::size_of::<f64>()
            + planes * 4 * std::mem::size_of::<f32>()
            + tools * 85 * std::mem::size_of::<f32>()
            + (planes + tools + 31) * std::mem::size_of::<u32>()
            + 3 * MAX_BANDS_PER_AXIS * 4 * std::mem::size_of::<f32>()
            + (6 + 7) * std::mem::size_of::<f64>()
            + 6 * std::mem::size_of::<u32>());
    let remaining = variable.checked_sub(pose_bytes).ok_or_else(overflow)?;
    let fast = rays
        .div_ceil(cells_rays)
        .clamp(16, candidate_ceiling.clamp(16, MAX_FAST_BATCH))
        .min(remaining / candidate_bytes);
    if fast == 0 {
        return Err(OpticalError::Unavailable(
            "CUDA optical scratch cannot fit both request routes".into(),
        ));
    }
    let poses = requested_poses
        .clamp(1, 512)
        .min(rays.div_ceil(pose_rays))
        .min((variable - fast * candidate_bytes) / pose_bytes);
    let queue = (fast * 2).clamp(16, MAX_FAST_BATCH);
    Ok((fast, poses, queue))
}

#[cfg(feature = "cuda")]
pub(super) fn size(
    context: &CudaContext,
    requested_poses: usize,
    cells: usize,
) -> Result<OpticalCapacity, OpticalError> {
    let error = |e| OpticalError::Unavailable(format!("CUDA capacity query: {e}"));
    let attribute = |name| context.attribute(name).map_err(error);
    let sm = attribute(Attribute::CU_DEVICE_ATTRIBUTE_MULTIPROCESSOR_COUNT)? as usize;
    let threads =
        attribute(Attribute::CU_DEVICE_ATTRIBUTE_MAX_THREADS_PER_MULTIPROCESSOR)? as usize;
    let major = attribute(Attribute::CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MAJOR)?;
    let minor = attribute(Attribute::CU_DEVICE_ATTRIBUTE_COMPUTE_CAPABILITY_MINOR)?;
    let (free, total) = context.mem_get_info().map_err(error)?;
    let (requested_scratch_bytes, scratch_budget_bytes) =
        scratch_budget(scratch_budget_mib()?, free)?;
    let resident_threads = sm
        .checked_mul(threads)
        .ok_or_else(|| OpticalError::Unavailable("CUDA resident thread count overflow".into()))?;
    let (max_fast_candidates, max_pose_tile, queue_capacity) = batch_limits(
        scratch_budget_bytes,
        resident_threads,
        requested_poses,
        cells,
        candidate_ceiling()?,
    )?;
    Ok(OpticalCapacity {
        device_name: context.name().map_err(error)?,
        device_ordinal: context.ordinal(),
        compute_major: major,
        compute_minor: minor,
        multiprocessors: sm,
        threads_per_multiprocessor: threads,
        free_bytes_at_creation: free,
        total_bytes: total,
        requested_scratch_bytes,
        scratch_budget_bytes,
        max_fast_candidates,
        max_pose_tile,
        queue_capacity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_rejects_small_settings_and_insufficient_effective_budget() {
        for setting in [16, 67, usize::MAX] {
            assert!(scratch_budget(setting, 600 * MIB).is_err());
        }
        let minimum = 68 * MIB;
        assert!(scratch_budget(68, minimum * 8 - 1).is_err());
        assert_eq!(scratch_budget(68, minimum * 8).unwrap(), (minimum, minimum));
        let (fast, poses, queue) = batch_limits(minimum, 300_000, 512, 224, 256).unwrap();
        assert!(fast > 0 && poses > 0);
        assert!(queue >= fast);
    }

    #[test]
    fn checked_capacity_can_admit_more_than_one_tone_chunk() {
        let limits = batch_limits(512 * MIB, 300_000, 512, 224, 256).unwrap();
        assert_eq!(limits.0, 256);
        assert!(limits.0 > TONE_CHUNK);
        assert!(batch_limits(512 * MIB, 300_000, 512, usize::MAX, 256).is_err());
        assert!(batch_limits(512 * MIB, usize::MAX, 512, 224, 256).is_err());
        assert!(batch_limits(512 * MIB, 300_000, 512, 0, 256).is_err());
    }

    /// P2-17 missed defect (A6): an invalid `PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES` setting is
    /// reported like the sibling scratch-budget setting; valid values keep their meaning.
    #[test]
    fn candidate_ceiling_reports_invalid_settings_and_honours_valid_ones() {
        assert_eq!(candidate_ceiling_value(None).unwrap(), 128);
        for value in [
            "",
            "  ",
            "many",
            "12.5",
            "-16",
            "99999999999999999999999999",
        ] {
            let error = candidate_ceiling_value(Some(value)).unwrap_err();
            assert!(
                matches!(&error, OpticalError::Unavailable(reason)
                    if reason.contains("invalid PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES")),
                "{value:?}: {error}"
            );
        }
        for value in ["0", "15", "257", "500"] {
            let error = candidate_ceiling_value(Some(value)).unwrap_err();
            assert!(
                matches!(&error, OpticalError::Unavailable(reason)
                    if reason.contains("PLEOCHROMA_AI_OPTICS_MAX_CANDIDATES requested")
                        && reason.contains("expected 16..=256")),
                "{value:?}: {error}"
            );
        }
        for (value, expected) in [("16", 16), ("64", 64), (" 40 ", 40), ("256", 256)] {
            assert_eq!(candidate_ceiling_value(Some(value)).unwrap(), expected);
        }
    }
}
