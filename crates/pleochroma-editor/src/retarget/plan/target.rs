//! Separate optical targets from geometry-only template adaptation.

use crate::material_lookup::{MaterialProblem, StoneMaterial, usable_refractive_index};

pub(in crate::retarget) fn schedule_index(index: f64) -> Result<f64, MaterialProblem> {
    if usable_refractive_index(index) {
        Ok(index)
    } else {
        Err(MaterialProblem::InvalidRefractiveIndex(index))
    }
}

/// The same target through planning, projection and scoring. Only a template
/// without a material may use a schedule index for geometry alone.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanTarget(Target);

#[derive(Debug, Clone, PartialEq)]
enum Target {
    Material(std::sync::Arc<StoneMaterial>),
    TemplateIndex(f64),
}

impl From<StoneMaterial> for PlanTarget {
    fn from(material: StoneMaterial) -> Self {
        Self(Target::Material(material.into()))
    }
}

impl PlanTarget {
    pub(crate) fn template_index(index: f64) -> Result<Self, MaterialProblem> {
        Ok(Self(Target::TemplateIndex(schedule_index(index)?)))
    }

    /// The index used to compute every angle and margin.
    #[must_use]
    pub fn n_d(&self) -> f64 {
        match &self.0 {
            Target::Material(material) => material.n_d(),
            Target::TemplateIndex(index) => *index,
        }
    }

    /// Rate this material separately on each solved geometry. An unnamed template
    /// with no override has no optical comparison to make.
    #[must_use]
    pub fn material(&self) -> Option<&StoneMaterial> {
        match &self.0 {
            Target::Material(material) => Some(material),
            Target::TemplateIndex(_) => None,
        }
    }
}
