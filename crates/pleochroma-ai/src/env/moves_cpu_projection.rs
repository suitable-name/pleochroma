//! Reuse successful original CPU projections within one immutable move space.

use super::{Design, MoveContract, MoveSpace, ProjectionRefusal, ProjectionRequest};
use crate::gpu_geometry::{
    FallbackCacheBypass, GatePhase, GpuGeometry, ProjectionMissReason, RequestCache,
};
use pleochroma_cut_core::{
    OptimizeOptions,
    meet_preservation::PreservationViolation,
    native::{DesignExtras, design_to_string},
    optimize::project_preserved_design,
};

const ROUTE: ProjectionMissReason = ProjectionMissReason::UnsupportedNetwork;

/// Construction keys baseline, policy, scope, hinges and configured limits by ownership.
/// The cache is process-local, so its entries cannot cross a CPU solver revision.
/// The parent affects only the effective angle box and the request's final checks.
pub(super) type FallbackCache = RequestCache<Design, FallbackKey>;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct FallbackKey {
    authored: String,
    contract: MoveContract,
    max_step_bits: u64,
}

pub(super) fn project_cpu(
    space: &MoveSpace,
    candidate: &Design,
    request: &ProjectionRequest<'_>,
) -> Result<Design, ProjectionRefusal> {
    project_cpu_with_result(space, candidate, request, |_| {})
}

#[cfg(test)]
pub(super) fn project_cpu_returning_uncertified_result(
    space: &MoveSpace,
    candidate: &Design,
    request: &ProjectionRequest<'_>,
) -> Result<Design, ProjectionRefusal> {
    project_cpu_with_result(space, candidate, request, |projected| {
        // Remove a tier so the independent original-policy gate refuses the CPU result.
        let _ = projected.tiers.pop();
    })
}

fn project_cpu_with_result(
    space: &MoveSpace,
    candidate: &Design,
    request: &ProjectionRequest<'_>,
    after_request_limits: impl FnOnce(&mut Design),
) -> Result<Design, ProjectionRefusal> {
    let Some(backend) = &space.gpu_geometry else {
        let projected =
            evaluate(space, candidate, request, None).map_err(ProjectionRefusal::Gate)?;
        request.check(space, &projected)?;
        return Ok(projected);
    };

    check_health(backend)?;
    let key = design_to_string(candidate, None, &DesignExtras::default())
        .ok()
        .map(|authored| FallbackKey {
            authored,
            contract: request.contract,
            max_step_bits: request.max_step_deg.to_bits(),
        });
    if let Some(key) = &key {
        let cached = space
            .fallback_results
            .get_tagged(candidate, &request.angle_bounds, key);
        let hit = cached.filter(|projected| request.check(space, projected).is_ok());
        check_health(backend)?;
        backend.record_fallback_lookup(ROUTE, hit.is_some());
        if let Some(projected) = hit {
            return Ok(projected);
        }
    } else {
        backend.record_fallback_bypass(ROUTE, FallbackCacheBypass::UnencodableProposal);
    }

    let result = evaluate(space, candidate, request, Some(backend));
    check_health(backend)?;
    let mut projected = result
        .inspect_err(|error| {
            let reason = if error.kind() == "cancelled" {
                FallbackCacheBypass::Cancelled
            } else {
                // The search's last error does not prove that the request has no solution.
                FallbackCacheBypass::UncertifiedRefusal
            };
            backend.record_fallback_bypass(ROUTE, reason);
        })
        .map_err(ProjectionRefusal::Gate)?;
    request.check(space, &projected).inspect_err(|_| {
        backend.record_fallback_bypass(ROUTE, FallbackCacheBypass::RequestLimits);
    })?;
    after_request_limits(&mut projected);
    certify_and_admit(space, candidate, request, backend, key, &projected)?;
    Ok(projected)
}

fn evaluate(
    space: &MoveSpace,
    candidate: &Design,
    request: &ProjectionRequest<'_>,
    backend: Option<&GpuGeometry>,
) -> Result<Design, PreservationViolation> {
    let options = OptimizeOptions {
        preservation_baseline: Some(space.baseline.clone()),
        preservation_policy: space.policy,
        vary_anchored: space.vary_anchored,
        only_tiers: space.only_tiers.clone(),
        anchor_hinges: space.anchors.iter().map(|(&i, h)| (i, h.point)).collect(),
        angle_bounds: request.angle_bounds.clone(),
        ..OptimizeOptions::default()
    };
    if let Some(backend) = backend {
        backend.fallback(ROUTE);
    }
    let started = std::time::Instant::now();
    let result = project_preserved_design(&space.original, candidate, &options, None);
    if let Some(backend) = backend {
        backend.record_fallback(started, ROUTE, result.as_ref().err());
    }
    result
}

fn certify_and_admit(
    space: &MoveSpace,
    proposal: &Design,
    request: &ProjectionRequest<'_>,
    backend: &GpuGeometry,
    key: Option<FallbackKey>,
    projected: &Design,
) -> Result<(), ProjectionRefusal> {
    // A distinct request needs an original-policy certificate even if the
    // CPU correction converged. The terminal certification remains independent.
    let started = std::time::Instant::now();
    let certificate = space.baseline.validate(projected, space.policy);
    backend.record_cpu_gate(
        started,
        GatePhase::FallbackCacheCertification,
        certificate.as_ref().err(),
    );
    check_health(backend)?;
    certificate
        .inspect_err(|_| {
            backend.record_fallback_bypass(ROUTE, FallbackCacheBypass::UncertifiedResult);
        })
        .map_err(ProjectionRefusal::Gate)?;
    if let Some(key) = key {
        let evicted = space.fallback_results.insert_tagged(
            proposal,
            &request.angle_bounds,
            key,
            projected.clone(),
        );
        backend.record_fallback_eligible(ROUTE, evicted);
    }
    Ok(())
}

fn check_health(backend: &GpuGeometry) -> Result<(), ProjectionRefusal> {
    backend.check_work().map_err(|error| {
        let reason = if error == crate::gpu_solid::ENUMERATION_CANCELLED {
            FallbackCacheBypass::Cancelled
        } else {
            FallbackCacheBypass::ServiceFailure
        };
        backend.record_fallback_bypass(ROUTE, reason);
        ProjectionRefusal::GpuFailure(error)
    })
}
