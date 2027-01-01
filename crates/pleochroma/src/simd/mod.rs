//! Runtime-dispatched SIMD kernels (AVX2 / AVX-512, with a scalar fallback).
//!
//! Covers the two hot loops that dominate CPU time: the meet-solver's
//! candidate-vertex enumeration (`f64`) and the spectral raytracer's
//! plane-intersection and per-channel absorption math (`f32`).
//!
//! # Determinism contract
//!
//! Every kernel is **bit-identical across dispatch levels** (scalar, AVX2,
//! AVX-512) and to the scalar code it replaces, with one exception:
//! [`exp_f32x8`] is a polynomial exponential, bit-identical across its own
//! levels but deliberately **not** identical to `f32::exp` (libm) -- callers
//! switching to it change results by a couple of ULP, once, uniformly.
//! Non-finite inputs are part of that contract: its range clamp follows the
//! `_mm256_min_ps`/`_mm256_max_ps` second-operand rule, so a NaN lane becomes
//! the clamp's upper bound at every level (the scalar lane reproduces this
//! explicitly rather than using `f32::clamp`, which propagates NaN).
//!
//! The `f64`/`f32` geometry kernels replicate the exact operation order of the
//! `glam` scalar code (left-associated dot products, separate multiply and
//! add rather than FMA, per-lane decisions replayed in ascending
//! plane/triple order), so identical operation sequences give identical bits
//! at any vector width. [`exp_f32x8`] is the one FMA user, which is why the
//! dispatch levels also require the `fma` feature.
//!
//! No cross-lane floating-point reductions feed a decision: horizontal steps
//! only *select* existing lane values, ties broken toward the lowest
//! plane/triple index, matching the sequential scans they replace.

mod exp_poly;
mod feasibility;
mod slab;
mod triple_solve;

pub use exp_poly::exp_f32x8;
// The GPU Ray-Traced twin tests compare WGSL `exp_poly` against the scalar lane.
#[cfg(all(test, feature = "gpu", not(target_arch = "wasm32")))]
pub(crate) use exp_poly::exp_lane;
pub use feasibility::{BLANK_OWNER, Feasibility, PlanesSoA64, any_violation, classify_feasibility};
pub use slab::{PlanesSoA32, SlabScan, slab_scan};
pub use triple_solve::{TRIPLE_LANES, TripleBatch, TripleSolution, solve_triple_batch};

use std::sync::OnceLock;

/// Which instruction set the kernels dispatch to on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimdLevel {
    Scalar,
    Avx2,
    Avx512,
}

static LEVEL: OnceLock<SimdLevel> = OnceLock::new();

/// Detected dispatch level, cached for the process lifetime.
///
/// `PLEOCHROMA_SIMD` (read once, at first call) can cap the level below what
/// the CPU supports: `scalar`, `avx2` or `avx512`; never raises it. Since
/// every kernel is bit-identical across levels, capping changes only speed --
/// it exists so PGO training (`scripts/pgo-build.ps1`) can target the scalar
/// kernels on an AVX-capable machine, and so a level can be A/B-timed in place.
pub fn simd_level() -> SimdLevel {
    *LEVEL.get_or_init(|| {
        capped_level(
            std::env::var("PLEOCHROMA_SIMD").ok().as_deref(),
            detect_level(),
        )
    })
}

/// The `PLEOCHROMA_SIMD` cap applied to the detected level: `scalar`, `avx2` or `avx512`
/// (anything else, or no variable, means no cap); never raises the level.
fn capped_level(env: Option<&str>, detected: SimdLevel) -> SimdLevel {
    let cap = match env {
        Some("scalar") => SimdLevel::Scalar,
        Some("avx2") => SimdLevel::Avx2,
        _ => SimdLevel::Avx512,
    };
    if rank(cap) < rank(detected) {
        cap
    } else {
        detected
    }
}

const fn rank(level: SimdLevel) -> u8 {
    match level {
        SimdLevel::Scalar => 0,
        SimdLevel::Avx2 => 1,
        SimdLevel::Avx512 => 2,
    }
}

// Split rather than one function with an internal `#[cfg]`: `is_x86_feature_detected!`
// is a runtime CPUID check, not `const`-compatible, so only the non-x86_64 arm can be `const fn`.
#[cfg(target_arch = "x86_64")]
fn detect_level() -> SimdLevel {
    level_for_features(
        std::arch::is_x86_feature_detected!("avx512f"),
        std::arch::is_x86_feature_detected!("avx2"),
        std::arch::is_x86_feature_detected!("fma"),
    )
}

/// The dispatch level for a CPU feature set. The AVX-512 level also calls `avx2,fma`
/// kernels (`exp_f32x8_avx2`), so it needs AVX2 and FMA as well as AVX-512F.
#[cfg(target_arch = "x86_64")]
const fn level_for_features(avx512f: bool, avx2: bool, fma: bool) -> SimdLevel {
    if avx512f && avx2 && fma {
        SimdLevel::Avx512
    } else if avx2 && fma {
        SimdLevel::Avx2
    } else {
        SimdLevel::Scalar
    }
}

#[cfg(not(target_arch = "x86_64"))]
const fn detect_level() -> SimdLevel {
    SimdLevel::Scalar
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVELS: [SimdLevel; 3] = [SimdLevel::Scalar, SimdLevel::Avx2, SimdLevel::Avx512];

    /// The AVX-512 level is reported only when AVX2 and FMA are present too, because it
    /// calls `avx2,fma` kernels; AVX-512F alone must not select it.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn the_avx512_level_requires_avx2_and_fma() {
        assert_eq!(level_for_features(true, true, true), SimdLevel::Avx512);
        assert_eq!(level_for_features(true, false, true), SimdLevel::Scalar);
        assert_eq!(level_for_features(true, true, false), SimdLevel::Scalar);
        assert_eq!(level_for_features(true, false, false), SimdLevel::Scalar);
        assert_eq!(level_for_features(false, true, true), SimdLevel::Avx2);
        assert_eq!(level_for_features(false, false, false), SimdLevel::Scalar);
    }

    /// The cap table: a named level caps, anything else leaves the detected level, and the
    /// result never exceeds the detected level.
    #[test]
    fn the_simd_cap_never_raises_the_level() {
        for detected in LEVELS {
            assert_eq!(capped_level(None, detected), detected);
            assert_eq!(capped_level(Some("garbage"), detected), detected);
            assert_eq!(capped_level(Some(""), detected), detected);
            assert_eq!(capped_level(Some("avx512"), detected), detected);
            assert_eq!(capped_level(Some("scalar"), detected), SimdLevel::Scalar);
            let avx2 = capped_level(Some("avx2"), detected);
            assert_eq!(
                avx2,
                if detected == SimdLevel::Scalar {
                    SimdLevel::Scalar
                } else {
                    SimdLevel::Avx2
                }
            );
            for env in [
                None,
                Some("scalar"),
                Some("avx2"),
                Some("avx512"),
                Some("x"),
            ] {
                assert!(rank(capped_level(env, detected)) <= rank(detected));
            }
        }
    }
}
