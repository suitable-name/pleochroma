//! The solve-and-judge entry points of [`MeetPreservationBaseline`].
//!
//! The geometry gate solves the design it judges itself, and can hand that solve back when the
//! caller needs the tiers of the design it just certified.

use super::{MeetPreservationBaseline, SolvedGeometry, blame_candidate};
use crate::{
    design::Design,
    meet_preservation::{
        PreservationFacts, PreservationPolicy, PreservationViolation, provenance,
        telemetry::PhaseSlot,
    },
};
use pleochroma::geometry::meet_solver::{SolveControl, SolvedTier};

impl MeetPreservationBaseline {
    /// [`Self::validate_with`] that also returns the solve it judged, so a caller that goes on
    /// to measure the certified design does not solve it a second time.
    ///
    /// The tiers are those of `candidate` exactly as passed; the same facts and the same
    /// refusals as [`Self::validate_with`] (bit for bit: it is the same gate on the same solve).
    ///
    /// # Errors
    /// As [`Self::validate_with`].
    pub fn validate_and_solve_with(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<(PreservationFacts, Vec<SolvedTier>), PreservationViolation> {
        self.validate_and_solve_with_geometry(candidate, policy, cancel)
            .map(|certified| (certified.facts, certified.solved))
    }

    /// [`Self::validate_and_solve_with`] that also returns the plane list, the closed mesh and
    /// the metrics of the certified design, all from the one arrangement walk the gate made,
    /// so the caller arranges the design no second time.
    ///
    /// The facts and the refusals are those of [`Self::validate_and_solve_with`].
    ///
    /// # Errors
    /// As [`Self::validate_with`].
    pub fn validate_and_solve_with_geometry(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<SolvedGeometry, PreservationViolation> {
        self.validate_geometry_solved(
            candidate,
            policy,
            &cancel.map_or_else(SolveControl::default, SolveControl::with_cancel),
            true,
        )
        .map_err(|error| self.annotate(error))
    }

    pub(in crate::meet_preservation) fn validate_geometry(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        control: &SolveControl<'_>,
        check_authoring: bool,
    ) -> Result<PreservationFacts, PreservationViolation> {
        self.validate_geometry_solved(candidate, policy, control, check_authoring)
            .map(|certified| certified.facts)
    }

    /// The gate proper: solve `candidate`, judge the solve, return everything it measured.
    fn validate_geometry_solved(
        &self,
        candidate: &Design,
        policy: PreservationPolicy,
        control: &SolveControl<'_>,
        check_authoring: bool,
    ) -> Result<SolvedGeometry, PreservationViolation> {
        if control.is_cancelled() {
            return Err(PreservationViolation::Cancelled);
        }
        if check_authoring && !provenance::same_authoring(self.original(), candidate) {
            return Err(PreservationViolation::StaleCandidate);
        }
        let _validation = self.telemetry.phase_slot(PhaseSlot::Validation);
        let solved = {
            let _solve = self.telemetry.phase_slot(PhaseSlot::Solve);
            crate::meet_preservation::solve_checked_controlled(candidate, control)
                .map_err(blame_candidate)?
        };
        let (planes, schedule) = candidate.planes_and_schedule_from_solved(&solved);
        let (facts, mesh, metrics) =
            self.validate_solved(candidate, &planes, &schedule, policy, control, None)?;
        Ok(SolvedGeometry {
            facts,
            solved,
            planes,
            mesh,
            metrics,
        })
    }
}
