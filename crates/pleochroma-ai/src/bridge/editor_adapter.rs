//! Adapter bridging `pleochroma-ai` retargeting with `pleochroma-editor::retarget`.

use crate::inference::{CertifiedRetargetResult, InferenceError, RlRetargetModel};
use pleochroma_cut_core::{Design, MaterialSelection, ObjectiveWeights, ResolvedMaterial};
use pleochroma_editor::{
    material_lookup::{EditorMaterialLookup, resolve_stone_material},
    retarget::{
        CrownShift, RetargetPlan, anchors::anchored_candidate, build_plan, validity::analyze,
    },
};

/// Runs the RL material retarget and returns results in `pleochroma-editor`'s terms.
#[derive(Debug, Clone)]
pub struct EditorRetargetAdapter {
    model: RlRetargetModel,
}

impl EditorRetargetAdapter {
    /// Construct adapter wrapping an RL retarget model.
    #[must_use]
    pub const fn new(model: RlRetargetModel) -> Self {
        Self { model }
    }

    /// Returns the full result relative to the original design. The policy and its immutable
    /// meet baseline both start from `design`, so shifted geometry never becomes a new baseline.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`RlRetargetModel::retarget_certified`].
    pub fn retarget_certified(
        &self,
        design: &Design,
        target_material: &ResolvedMaterial,
        weights: ObjectiveWeights,
    ) -> Result<CertifiedRetargetResult, InferenceError> {
        self.model
            .retarget_certified(design, target_material, weights)
    }

    /// Compatibility helper for consumers that require the editor's angle-only plan.
    /// It returns a plan only when the editor's re-anchoring reconstructs the certified full
    /// design exactly; otherwise use [`Self::retarget_certified`] to consume exact masts.
    ///
    /// # Errors
    ///
    /// [`InferenceError::Baseline`] when the target material cannot be resolved, the target
    /// plan cannot be built or the original design does not analyze into a closed stone;
    /// [`InferenceError::Roundtrip`] when the re-anchored plan cannot satisfy its relations
    /// or does not reconstruct the certified design; and the errors of
    /// [`RlRetargetModel::retarget_certified`].
    pub fn build_plan_with_rl(
        &self,
        design: &Design,
        target_material: &ResolvedMaterial,
        weights: ObjectiveWeights,
    ) -> Result<RetargetPlan, InferenceError> {
        let selection = MaterialSelection {
            refractive_index_override: Some(target_material.n_d),
            ..MaterialSelection::none()
        };
        let target = resolve_stone_material(
            &selection,
            design.meta.refractive_index,
            &EditorMaterialLookup::new(&[]),
        )
        .map_err(|problem| InferenceError::Baseline(problem.to_string()))?;
        let base_plan = build_plan(design, &target, CrownShift::default(), &[])
            .map_err(|problem| InferenceError::Baseline(problem.to_string()))?;
        let original =
            analyze(design, true).map_err(|reason| InferenceError::Baseline(reason.message()))?;
        let certified = self
            .model
            .retarget_certified(design, target_material, weights)?;
        let angles: Vec<_> = base_plan
            .rows
            .iter()
            .filter(|row| row.moves)
            .map(|row| {
                (
                    row.tier_index,
                    certified.design.tiers[row.tier_index].angle_deg,
                )
            })
            .collect();
        let plan = base_plan.with_angles(design, &angles);
        let (rebuilt, _) = anchored_candidate(design, &plan, &original)
            .map_err(|error| InferenceError::Roundtrip(error.to_string()))?;
        if rebuilt != certified.design {
            return Err(InferenceError::Roundtrip(
                "the legacy RetargetPlan cannot carry the certified solved masts and materialized geometry; use retarget_certified".into(),
            ));
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{inference::InferenceConfig, model::ModelTier};
    use pleochroma_cut_core::{
        BuiltinMaterials, ConstraintTier, MaterialSelection, ObjectivePreset, PreformSpec,
        ScheduleMeta,
    };

    fn brilliant() -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material = MaterialSelection {
            name: Some("Diamond".to_string()),
            ..MaterialSelection::none()
        };
        design
    }

    fn quartz() -> ResolvedMaterial {
        MaterialSelection {
            name: Some("Quartz".to_string()),
            ..MaterialSelection::none()
        }
        .resolve(&BuiltinMaterials)
    }

    #[test]
    fn a_tone_weight_uses_the_certified_scoring_path() {
        let adapter = EditorRetargetAdapter::new(
            RlRetargetModel::new(
                ModelTier::Small.init_network(1),
                InferenceConfig::retarget().with_steps(1),
            )
            .expect("a freshly initialised network fits the layout"),
        );
        for preset in [ObjectivePreset::LightenDark, ObjectivePreset::IntensifyPale] {
            let result = adapter.retarget_certified(&brilliant(), &quartz(), preset.weights());
            assert!(result.is_ok(), "{preset:?}");
            let result = result.expect("tone objective is supported");
            assert!(result.proposal.target_score.is_finite());
            assert!(result.preservation.original_meets > 0);
        }
    }
}
