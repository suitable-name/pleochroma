//! [`MaterialSpec::custom_material_zoning`]: the color zones a custom MATERIAL carries, as wire
//! data.
//!
//! `GemMaterial::zoning` is `#[serde(skip)]`, so the built custom materials of
//! [`MaterialSpec::custom_materials`](super::MaterialSpec::custom_materials) reach a Worker
//! without their stored zones. This parallel list carries them beside the materials, one entry
//! per material (empty when none is zoned), and
//! [`resolve_scene_material`](super::resolve_scene_material) puts them back on the traced
//! material unless the linked design's own color pattern replaced them.

use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};

use super::{MaterialSpec, MaterialSpecProblem};

/// The list for `MaterialSpec::custom_material_zoning`: one entry per material of `materials`,
/// or an empty list when none of them carries zones.
#[must_use]
pub fn zoning_list_of(materials: &[GemMaterial]) -> Vec<Option<ZonedAbsorption>> {
    let list: Vec<Option<ZonedAbsorption>> = materials
        .iter()
        .map(|material| material.zoning.clone())
        .collect();
    if list.iter().all(Option::is_none) {
        Vec::new()
    } else {
        list
    }
}

impl MaterialSpec {
    /// Rejects a zoning list whose length is neither zero nor the number of custom materials,
    /// or an entry whose zones fail `ZonedAbsorption::validate`.
    ///
    /// # Errors
    ///
    /// The first problem, as a sentence.
    pub(super) fn validate_zoning(&self) -> Result<(), MaterialSpecProblem> {
        let zoning = &self.custom_material_zoning;
        if !zoning.is_empty() && zoning.len() != self.custom_materials.len() {
            return Err(MaterialSpecProblem::Zoning(format!(
                "custom_material_zoning has {} entries for {} custom materials",
                zoning.len(),
                self.custom_materials.len()
            )));
        }
        for (index, zones) in zoning.iter().enumerate() {
            if let Some(zones) = zones {
                zones.validate().map_err(|error| {
                    MaterialSpecProblem::Zoning(format!(
                        "custom_material_zoning[{index}] is implausible: {error}"
                    ))
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::materials::GemMaterial;

    #[test]
    fn a_list_of_unzoned_materials_is_empty() {
        let plain = GemMaterial::new_custom("Plain", 1.6, 0.01, 0.0, [0.0; 3]);
        assert_eq!(zoning_list_of(std::slice::from_ref(&plain)), Vec::new());
        assert_eq!(zoning_list_of(&[]), Vec::new());
    }

    #[test]
    fn a_zoned_material_is_listed_at_its_index() {
        let zoned = GemMaterial::ametrine();
        let plain = GemMaterial::new_custom("Plain", 1.6, 0.01, 0.0, [0.0; 3]);
        let list = zoning_list_of(&[plain, zoned.clone()]);
        assert_eq!(list.len(), 2);
        assert!(list[0].is_none());
        assert_eq!(list[1], zoned.zoning);
    }
}
