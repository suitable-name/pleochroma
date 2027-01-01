//! Project and certify saved transitions using the original episode move space.

use super::{
    ContinuousTierAction, Design, EnvError, MAX_SAFE_CANDIDATE_ANGLE_DEG, MIN_HINGE_MAST,
    MeetConstraint, MoveContract, MoveSpace, angle_is_safe, project, propose, settle_relations,
    step_bounds,
};

impl MoveSpace {
    /// Validate the part of the accepted endpoint a sequence of legal moves may change.
    pub(in crate::env) fn validate_recovery_geometry(
        &self,
        design: &Design,
        steps: usize,
        max_step: f64,
    ) -> Result<(), EnvError> {
        if *design == self.original {
            return Ok(());
        }
        let travel = steps as f64 * max_step;
        for (index, (base, current)) in self.original.tiers.iter().zip(&design.tiers).enumerate() {
            let free = self.is_free(index);
            if current.angle_deg.to_bits() != base.angle_deg.to_bits() {
                if (!free || !self.coordinate(&self.original, index).mobile)
                    && !design.is_tier_driven(index)
                {
                    return Err(EnvError::InvalidConfig(
                        "recovery changed a fixed tier angle",
                    ));
                }
                if !angle_is_safe(base.angle_deg, current.angle_deg) {
                    return Err(EnvError::InvalidConfig(
                        "recovery changed a tier outside safe angles",
                    ));
                }
                // Addition and subtraction can round differently over a sequence of steps.
                let roundoff = steps as f64 * MAX_SAFE_CANDIDATE_ANGLE_DEG * f64::EPSILON;
                if free && (current.angle_deg - base.angle_deg).abs() > travel + roundoff {
                    return Err(EnvError::InvalidConfig(
                        "recovery tier exceeds its episode travel",
                    ));
                }
            }
            if self
                .requested_bounds
                .get(&index)
                .is_some_and(|&(lo, hi)| !(lo..=hi).contains(&current.angle_deg))
            {
                return Err(EnvError::InvalidConfig(
                    "recovery tier exceeds its authored angle bounds",
                ));
            }
            match (&base.constraint, &current.constraint) {
                (MeetConstraint::ScaleReference(a), MeetConstraint::ScaleReference(b))
                    if a.to_bits() != b.to_bits() =>
                {
                    let adjustable = self.vary_anchored
                        && design.tier_target(index).is_none()
                        && self
                            .only_tiers
                            .as_ref()
                            .is_none_or(|tiers| tiers.contains(&index))
                        && base.angle_deg.abs() < 89.999
                        && (self.anchors.contains_key(&index) || base.angle_deg.abs() < 1e-8);
                    if !adjustable || *b <= MIN_HINGE_MAST {
                        return Err(EnvError::InvalidConfig(
                            "recovery changed an invalid anchor mast",
                        ));
                    }
                }
                (a, b) if a != b => {
                    return Err(EnvError::InvalidConfig(
                        "recovery tier constraint kind or names changed",
                    ));
                }
                _ => {}
            }
        }
        let mut related = design.clone();
        settle_relations(&mut related)
            .map_err(|_| EnvError::InvalidConfig("recovery tier relations could not be solved"))?;
        if related != *design {
            return Err(EnvError::InvalidConfig(
                "recovery angles disagree with tier relations",
            ));
        }
        Ok(())
    }

    /// Replay the accepted request on its original projection route when available.
    pub(in crate::env) fn validate_recovery_request(
        &self,
        parent: &Design,
        endpoint: &Design,
        action: &ContinuousTierAction,
        max_step: f64,
        (original_math, active_math): (Option<&str>, &str),
        contract: MoveContract,
    ) -> Result<(), EnvError> {
        let seed = propose(self, parent, action, max_step, contract).map_err(|_| {
            EnvError::InvalidConfig("recovery accepted proposal violates the move space")
        })?;
        if seed == *parent
            || self.free.iter().any(|&i| {
                let previous = parent.tiers[i].angle_deg;
                let next = endpoint.tiers[i].angle_deg;
                let coordinate = self.coordinate(parent, i);
                !step_bounds(previous, max_step).contains(&next)
                    || (contract == MoveContract::Current
                        && if coordinate.mobile {
                            !(coordinate.physical.0..=coordinate.physical.1).contains(&next)
                        } else {
                            previous.to_bits() != next.to_bits()
                        })
            })
        {
            return Err(EnvError::InvalidConfig(
                "recovery accepted transition violates its starting state or step bounds",
            ));
        }
        let cpu;
        let space = match original_math {
            Some("cpu-env-v1") => {
                cpu = Self {
                    gpu_geometry: None,
                    gpu_projection: None,
                    ..self.clone()
                };
                &cpu
            }
            Some(math) if math == active_math => self,
            _ => {
                // A migrated endpoint retains its authenticated request and original CPU
                // certificate. Exact repetition of a retired device search requires that route.
                return Ok(());
            }
        };
        let projected = project(space, parent, &seed, max_step, contract).map_err(|_| {
            EnvError::InvalidConfig(
                "recovery accepted proposal no longer passes its original projection",
            )
        })?;
        if projected != *endpoint {
            return Err(EnvError::InvalidConfig(
                "recovery accepted geometry differs from the original proposal projection",
            ));
        }
        Ok(())
    }

    /// The authoritative CPU gate without mutating a live accelerator's solve cache.
    pub(in crate::env) fn certify_recovery_geometry(
        &self,
        design: &Design,
    ) -> Result<(), EnvError> {
        self.baseline
            .validate(design, self.policy)
            .map(|_| ())
            .map_err(|error| {
                EnvError::UnsupportedDesign(format!("recovery meet-preservation gate: {error}"))
            })
    }
}
