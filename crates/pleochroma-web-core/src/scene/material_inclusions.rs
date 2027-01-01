//! [`MaterialInclusionsSpec`]: the oriented inclusions and play-of-color a custom MATERIAL
//! carries, as plain wire data.
//!
//! The inclusion families and play-of-color structure of a custom material live in
//! `GemMaterial::inclusions`, which is `#[serde(skip)]`, so the built materials of
//! [`MaterialSpec::custom_materials`](super::MaterialSpec::custom_materials) reach a Worker
//! without them. The design's own choice ([`EffectsSpec`](super::EffectsSpec)) is looked up
//! by the material NAME, which a custom name does not match. This record carries the
//! resolved set beside the material instead (`MaterialSpec::custom_material_inclusions`,
//! parallel to `custom_materials`), so a Worker traces the same silk and structure as the
//! page.
//!
//! `InclusionSet` has private fields, among them a length that indexes a fixed array, so it is
//! not read straight off the wire: the families and the structure travel as plain values, are
//! checked by [`MaterialInclusionsSpec::validate`], and the set is rebuilt with
//! [`MaterialInclusionsSpec::to_set`] (which sanitises every family again).
//!
//! # Twin of the net record
//!
//! This is the web twin of `pleochroma_net::scene::material_inclusions::MaterialInclusions`
//! (`crates/pleochroma-net/src/scene/material_inclusions.rs`), which web-core cannot depend on:
//! same shape, and the structure's limits are one rule: both records call
//! `BraggStructure::validate`, which is also what the structure's own decoder applies. The
//! family limits are still a copy, kept in lock-step with that file. `pleochroma-net` is not a
//! dev-dependency of this crate, so the tests in `scene/material_inclusions_tests.rs` pin the
//! family rules by example and the structure rule against the structure's own decode.
//!
//! One difference in what is recorded: the net record is taken from the RESOLVED material (after
//! the design's Crystal Axis turned the families), the web record from the page's custom
//! material as stored. An `InclusionSet`'s crystal frame is not part of the wire form, so a
//! Worker cannot turn these families with a design's own Crystal Axis override; they render in
//! the frame the material stored them in.

use pleochroma::optics::{
    inclusions::{InclusionSet, MAX_FAMILIES, ResolvedFamily, bragg::BraggStructure},
    materials::GemMaterial,
};
use serde::{Deserialize, Serialize};

use super::{MaterialSpec, MaterialSpecProblem};

/// The families (in the stone frame) and the Bragg domain structure of one material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialInclusionsSpec {
    /// The families, at most [`MAX_FAMILIES`], in the frame the material stored them in.
    pub families: Vec<ResolvedFamily>,
    /// The play-of-color structure (opal, labradorite), when the material has one.
    pub structure: Option<BraggStructure>,
}

impl MaterialInclusionsSpec {
    /// The record of `set`; `None` for a set that scatters nothing.
    #[must_use]
    pub fn of_set(set: &InclusionSet) -> Option<Self> {
        set.is_active().then(|| Self {
            families: set.families().to_vec(),
            structure: set.structure().copied(),
        })
    }

    /// The record of the inclusions `material` traces with (`GemMaterial::inclusions`), or
    /// `None` when it has none or they are not valid on the wire ([`Self::validate`]).
    #[must_use]
    pub fn of_material(material: &GemMaterial) -> Option<Self> {
        Self::of_set(material.oriented_inclusions()?).filter(|record| record.validate().is_ok())
    }

    /// The list for `MaterialSpec::custom_material_inclusions`: one entry per material of
    /// `materials`, or an empty list when none of them carries inclusions.
    #[must_use]
    pub fn list_of(materials: &[GemMaterial]) -> Vec<Option<Self>> {
        let list: Vec<Option<Self>> = materials.iter().map(Self::of_material).collect();
        if list.iter().all(Option::is_none) {
            Vec::new()
        } else {
            list
        }
    }

    /// The set this record describes. The families are sanitised again, so a record that passed
    /// [`Self::validate`] cannot put an unusable family into the tracer.
    #[must_use]
    pub fn to_set(&self) -> InclusionSet {
        let set = InclusionSet::new(&self.families);
        // At most one structure: the fold applies it when present and leaves the set otherwise.
        self.structure
            .into_iter()
            .fold(set, InclusionSet::with_structure)
    }

    /// Rejects a record with too many families or implausible values.
    ///
    /// # Errors
    ///
    /// The first problem, as a sentence.
    pub fn validate(&self) -> Result<(), String> {
        if self.families.len() > MAX_FAMILIES {
            return Err(format!(
                "custom_material_inclusions has {} families (at most {MAX_FAMILIES})",
                self.families.len()
            ));
        }
        for family in &self.families {
            let finite = family.dir.is_finite()
                && family.sigma.is_finite()
                && family.lobe.is_finite()
                && family.rho.is_finite();
            if !finite || family.sigma < 0.0 {
                return Err(format!(
                    "custom_material_inclusions has an implausible family: {family:?}"
                ));
            }
        }
        self.structure.as_ref().map_or(Ok(()), validate_structure)
    }
}

impl MaterialSpec {
    /// Rejects an inclusion list whose length is neither zero nor the number of custom
    /// materials, or an entry that fails [`MaterialInclusionsSpec::validate`], and the same for
    /// the color-zone list ([`MaterialSpec::validate_zoning`]).
    ///
    /// # Errors
    ///
    /// The first problem, as a sentence.
    pub fn validate(&self) -> Result<(), MaterialSpecProblem> {
        let inclusions = &self.custom_material_inclusions;
        if !inclusions.is_empty() && inclusions.len() != self.custom_materials.len() {
            return Err(MaterialSpecProblem::Inclusions(format!(
                "custom_material_inclusions has {} entries for {} custom materials",
                inclusions.len(),
                self.custom_materials.len()
            )));
        }
        inclusions
            .iter()
            .flatten()
            .try_for_each(MaterialInclusionsSpec::validate)
            .map_err(MaterialSpecProblem::Inclusions)?;
        self.validate_zoning()
    }
}

/// The limits of a structure are `BraggStructure::validate`, the one rule its own decoder
/// applies (the same one the net record calls).
fn validate_structure(structure: &BraggStructure) -> Result<(), String> {
    structure.validate().map_err(|reason| {
        format!("custom_material_inclusions.structure is implausible ({reason}): {structure:?}")
    })
}
