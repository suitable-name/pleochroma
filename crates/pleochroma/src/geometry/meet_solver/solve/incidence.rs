//! Geometric incidence in the published, final arrangement.

use glam::DVec3;

use super::{
    super::{
        EPS_INCIDENT, SolveControl, SolveError,
        candidates::enumerate_candidate_vertices_cancellable,
    },
    context::SolveContext,
    pipeline::{Origin, PipelineResult},
};

impl SolveContext<'_> {
    pub(super) fn final_named_incidence(
        &self,
        result: &PipelineResult,
        control: &SolveControl<'_>,
    ) -> Result<Vec<Vec<usize>>, SolveError> {
        let mut matches = vec![Vec::new(); self.tiers.len()];
        if self.resolved_named.iter().all(Vec::is_empty)
            || result.invalid_anchor_scale
            || result.origin.contains(&Origin::Unset)
            || (0..self.tiers.len()).any(|i| self.physical_mast(result, i).is_none())
        {
            return Ok(matches);
        }
        let planes = self.sweep_planes(&result.mast);
        let candidates = enumerate_candidate_vertices_cancellable(&planes, 6, Some(control))
            .ok_or(SolveError::Cancelled)?;
        #[cfg(test)]
        {
            use crate::geometry::meet_solver::work_probe::{ArenaBytes, rebuild_arena};
            rebuild_arena(ArenaBytes::vec(&planes) + ArenaBytes::vec(&candidates));
        }
        let mut incident = Vec::new();
        for (i, refs) in self
            .resolved_named
            .iter()
            .enumerate()
            .filter(|(_, refs)| !refs.is_empty())
        {
            for (j, point) in candidates.iter().enumerate() {
                if j % 256 == 0 && control.is_cancelled() {
                    return Err(SolveError::Cancelled);
                }
                if point.violated.is_some() || !self.is_incident(i, point.v, &result.mast) {
                    continue;
                }
                incident.clear();
                incident.extend(
                    refs.iter()
                        .copied()
                        .filter(|&tier| self.is_incident(tier, point.v, &result.mast)),
                );
                if incident.len() > matches[i].len() {
                    matches[i].clone_from(&incident);
                    if incident.len() == refs.len() {
                        break;
                    }
                }
            }
        }
        Ok(matches)
    }

    fn is_incident(&self, tier: usize, vertex: DVec3, mast: &[f64]) -> bool {
        self.normals[tier]
            .iter()
            .any(|&normal| (normal.dot(vertex) - mast[tier]).abs() < EPS_INCIDENT)
    }
}

#[cfg(test)]
mod tests;
