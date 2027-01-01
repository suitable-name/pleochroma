//! Residual batch preparation and execution for a projection request.

use super::{
    super::{elapsed, network::Plane},
    Design, Network, Probe, Projection, ProjectionMissReason, scratch_per_probe,
};
use rayon::prelude::*;
use std::sync::atomic::Ordering;

impl Projection {
    pub(super) fn batch(
        &self,
        candidates: &[Design],
        requested_travel: Option<f64>,
    ) -> Result<Vec<Probe>, ProjectionMissReason> {
        self.backend
            .check_work()
            .map_err(|_| ProjectionMissReason::ExecutionFailure)?;
        #[cfg(all(test, feature = "cuda"))]
        let requested_travel = requested_travel.filter(|_| !self.control.unscreened());
        let authored_count = candidates
            .iter()
            .filter(|design| !super::super::network::direct_masts(design))
            .count();
        self.backend
            .counters
            .authoring
            .fetch_add(authored_count as u64, Ordering::Relaxed);
        // The authored solve remains exact and independent per probe. Nested Rayon
        // uses the existing rollout pool instead of creating another thread pool.
        let authoring_started = std::time::Instant::now();
        let valid: Vec<_> = if authored_count == 0 {
            candidates
                .iter()
                .enumerate()
                .filter_map(|(i, d)| Network::surfaces_for_probe(d).map(|p| (i, p)))
                .collect()
        } else {
            candidates
                .par_iter()
                .enumerate()
                .filter_map(|(i, d)| Network::surfaces_for_probe(d).map(|p| (i, p)))
                .collect()
        };
        elapsed(&self.backend.counters.authoring_ns, authoring_started);
        // A fast-path provenance mismatch removes only the numerical rows for
        // that candidate. Its authoritative gate may still accept the design.
        let (indices, planes): (Vec<_>, Vec<_>) = valid
            .into_iter()
            .filter(|(_, planes)| planes.len() == self.network.surfaces)
            .unzip();
        let per = scratch_per_probe(&self.network);
        let capacity = (4 * 1024 * 1024 / per).clamp(1, 64);
        let mut result = vec![
            Probe {
                rows: None,
                possible: true
            };
            candidates.len()
        ];
        for (offset, chunk) in planes.chunks(capacity).enumerate() {
            let start = offset * capacity;
            let limits: Option<Vec<_>> = requested_travel.map(|request| {
                indices[start..start + chunk.len()]
                    .iter()
                    .map(|&i| {
                        self.effective_policy(&candidates[i], request)
                            .max_junction_displacement
                            * self.network.scale
                    })
                    .collect()
            });
            // A residual's fast pinned-mast plane path is only an optimization;
            // reject candidates only when it exactly matches production planes.
            // Authored (non-direct) probes already used the exact solve itself
            // (`surfaces_for_probe`), so solving them again would only repeat it.
            #[cfg(feature = "cuda")]
            let limits = if limits.is_some()
                && indices[start..start + chunk.len()]
                    .iter()
                    .zip(chunk)
                    .any(|(&i, fast)| {
                        super::super::network::direct_masts(&candidates[i])
                            && super::super::network::production_surfaces(&candidates[i])
                                .is_none_or(|exact| !same_plane_bits(&exact, fast))
                    }) {
                None
            } else {
                limits
            };
            for (&i, row) in indices[offset * capacity..].iter().zip(
                self.residual_chunk(chunk, limits.as_deref())
                    .ok_or(ProjectionMissReason::ExecutionFailure)?,
            ) {
                result[i] = row;
            }
        }
        Ok(result)
    }

    fn residual_chunk(&self, planes: &[Vec<Plane>], limits: Option<&[f64]>) -> Option<Vec<Probe>> {
        if self.backend.check_work().is_err() {
            return None;
        }
        #[cfg(feature = "cuda")]
        if !self.failed.load(Ordering::Relaxed) {
            // Residuals can use the GPU-captured network independently. A
            // rejection proof additionally requires exact CPU baseline parity;
            // clustering and slack can change discontinuously at a boundary.
            let limits = limits.filter(|_| {
                self.proof_network
                    .as_ref()
                    .is_some_and(|cpu| self.network.same_proof_metadata(cpu))
            });
            let device = self
                .device
                .get_or_init(|| self.backend.runtime.prepare(&self.network));
            let residual_started = std::time::Instant::now();
            let result = match device {
                Ok(device) => self.backend.runtime.batch(
                    &self.network,
                    device,
                    planes,
                    limits,
                    self.policy.fixed_outline,
                    self.policy.lock_girdle_gauge,
                ),
                Err(error) => Err(error.clone()),
            };
            elapsed(&self.backend.counters.residual_ns, residual_started);
            let failure = match result {
                Ok(rows) => {
                    if self.backend.check_work().is_err() {
                        return None;
                    }
                    self.backend
                        .counters
                        .batches
                        .fetch_add(1, Ordering::Relaxed);
                    self.backend
                        .counters
                        .probes
                        .fetch_add(rows.len() as u64, Ordering::Relaxed);
                    // The first batch with a CPU reference checks its rows against an
                    // independent f64 CPU reference within 2e-12 * (1 + |r|).
                    let parity = self.parity.get().copied().unwrap_or_else(|| {
                        let reference = planes.iter().zip(&rows).find_map(|(p, probe)| {
                            self.network
                                .residuals(p)
                                .map(|cpu| (probe.rows.as_ref(), cpu))
                        });
                        let Some((row, cpu)) = reference else {
                            return true;
                        };
                        *self.parity.get_or_init(|| {
                            row.is_some_and(|row| {
                                row.len() == cpu.len()
                                    && row.iter().zip(cpu).all(|(a, b)| {
                                        a.is_finite() && (a - b).abs() <= 2e-12 * (1.0 + b.abs())
                                    })
                            })
                        })
                    });
                    if parity {
                        // A singular basis is an invalid geometry probe, which the
                        // CPU reference also returns as None. It is not a GPU fault.
                        return Some(rows);
                    }
                    "CUDA geometry residuals failed the f64 CPU parity/finite contract".to_string()
                }
                Err(error) => error,
            };
            if failure != crate::gpu_solid::ENUMERATION_CANCELLED {
                self.failed.store(true, Ordering::Relaxed);
                self.backend.fail(failure);
            }
            return None;
        }
        #[cfg(feature = "cuda")]
        {
            let _ = (planes, limits);
            None
        }
        #[cfg(not(feature = "cuda"))]
        {
            self.backend
                .counters
                .cpu_batches
                .fetch_add(1, Ordering::Relaxed);
            let _ = limits;
            Some(
                planes
                    .iter()
                    .map(|p| Probe {
                        rows: self.network.residuals(p),
                        possible: true,
                    })
                    .collect(),
            )
        }
    }
}

#[cfg(any(feature = "cuda", test))]
pub(super) fn same_plane_bits(left: &[Plane], right: &[Plane]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|((a, ad), (b, bd))| {
            a.x.to_bits() == b.x.to_bits()
                && a.y.to_bits() == b.y.to_bits()
                && a.z.to_bits() == b.z.to_bits()
                && ad.to_bits() == bd.to_bits()
        })
}
