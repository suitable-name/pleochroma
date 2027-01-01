//! Catalog material data captured together for a batch or a staleness scan.

use crate::gui::{
    optics::crystal_optics::{gem_material_from_row, library_material},
    rough_colour::store::apply_zoning_row,
};
use anyhow::{Context, Result};
use pleochroma::optics::{fluorescence::Fluorescence, materials::GemMaterial};
use pleochroma_editor::{
    material_editor::recipe_fluorescence,
    trials::{StoredSections, optics_stamp},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        material::{CustomMaterialRow, material_name_key},
        zoning::{MaterialPatternRow, MaterialZoningRow},
    },
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

/// The custom materials and the stored optical data each was built from.
#[derive(Debug, Clone, Default)]
pub struct StoredMaterials {
    materials: Vec<GemMaterial>,
    facts: BTreeMap<String, Facts>,
}

#[derive(Debug, Clone, Default)]
struct Facts {
    stamp: String,
    zones: Option<MaterialZoningRow>,
    physics_color: Option<Arc<Fluorescence>>,
}

impl StoredMaterials {
    /// Reads the custom materials and their associated rows under one database lock.
    ///
    /// # Errors
    ///
    /// Returns an error if the snapshot or any of its reads fails.
    pub fn read(db: &Mutex<Database>) -> Result<Self> {
        Self::read_from(&db.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Reads the custom materials, zones and patterns from the same database snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error if the snapshot or any of its reads fails.
    pub fn read_from(db: &Database) -> Result<Self> {
        let (rows, zonings, patterns) = db.in_read_snapshot(|db| {
            let rows = db
                .get_custom_materials()
                .context("the library's custom materials could not be read")?;
            let zones = db
                .all_material_zonings()
                .context("the color zones of the library could not be read")?;
            let patterns = db
                .all_material_patterns()
                .context("the Color Patterns of the library could not be read")?;
            Ok::<_, anyhow::Error>((rows, zones, patterns))
        })??;
        let mut zones: BTreeMap<_, _> = zonings
            .into_iter()
            .map(|row| (material_name_key(&row.material_name), row))
            .collect();
        let patterns: BTreeMap<_, _> = patterns
            .iter()
            .map(|row| (material_name_key(&row.material_name), row))
            .collect();
        let mut result = Self::default();
        for row in &rows {
            let key = material_name_key(&row.name);
            let zoning = zones.remove(&key);
            let stamp = row_stamp(row, patterns.get(&key).copied(), zoning.as_ref());
            let physics_color = row_physics_color(row);
            result.materials.push(gem_material_from_row(row));
            result.facts.insert(key, Facts { stamp, zones: zoning, physics_color });
        }
        Ok(result)
    }

    /// The catalog entries before the design's stone width is applied to their zones.
    #[must_use]
    pub fn materials(&self) -> &[GemMaterial] {
        &self.materials
    }

    /// The optics stamp of a stored material, if present in this snapshot.
    #[must_use]
    pub fn stamp(&self, name: Option<&str>) -> Option<&str> {
        let facts = self.facts.get(&material_name_key(name?))?;
        Some(facts.stamp.as_str())
    }

    /// The color data from a stored material's physics recipe, if it has an emitter.
    #[must_use]
    pub fn physics_color(&self, name: &str) -> Option<Arc<Fluorescence>> {
        self.facts.get(&material_name_key(name))?.physics_color.clone()
    }

    /// The names of the stored materials whose physics recipe has color data with an emitter.
    pub fn names_with_physics_color(&self) -> impl Iterator<Item = &str> {
        self.materials
            .iter()
            .map(|material| &*material.name)
            .filter(|name| self.physics_color(name).is_some())
    }

    /// Installs the snapshot zones, scaling relative zones to the design's stone width.
    /// `design_width_mm` of `0.0`, or no valid number, means the default stone width, the width
    /// such a design's stone is sized with. Returns `false` when the material has no stored zones.
    ///
    /// # Errors
    ///
    /// The stored row cannot be used. The message is a sentence; the material is unchanged.
    pub fn install_zones(&self, material: &mut GemMaterial, design_width_mm: f64) -> Result<bool> {
        let Some(row) = self.facts.get(&material_name_key(&material.name))
            .and_then(|facts| facts.zones.as_ref())
        else {
            return Ok(false);
        };
        apply_zoning_row(row, material, design_width_mm)
    }

    #[cfg(test)]
    pub fn empty() -> &'static Self {
        static EMPTY: StoredMaterials = StoredMaterials { materials: Vec::new(), facts: BTreeMap::new() };
        &EMPTY
    }

    #[cfg(test)]
    pub fn of(materials: Vec<GemMaterial>) -> Self {
        let facts = materials.iter().enumerate().map(|(i, material)| {
            (material_name_key(&material.name), Facts {
                stamp: format!("{i:016x}"),
                ..Facts::default()
            })
        }).collect();
        Self { materials, facts }
    }
}

#[cfg(test)]
thread_local! {
    /// How many recipes [`row_physics_color`] read on this thread.
    static RECIPES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The physics color data of `row`'s recipe; `None` for a row without a recipe or without such data.
fn row_physics_color(row: &CustomMaterialRow) -> Option<Arc<Fluorescence>> {
    let json = row.color_recipe_json.as_deref()?;
    #[cfg(test)]
    RECIPES_READ.set(RECIPES_READ.get() + 1);
    recipe_fluorescence(Some(json)).map(Arc::new)
}

/// The stamp of the optical fields and the associated pattern and zones of one row.
pub fn row_stamp(
    row: &CustomMaterialRow,
    pattern: Option<&MaterialPatternRow>,
    zones: Option<&MaterialZoningRow>,
) -> String {
    optics_stamp(&library_material(row), StoredSections {
        pattern_json: pattern.map(|row| row.pattern_json.as_str()),
        zoned_json: zones.map(|row| row.zoned_json.as_str()),
        zoning_relative: zones.is_some_and(|row| row.relative_to_stone),
    })
}

#[cfg(test)]
mod tests;

/// Reads the current optics stamp for a single material from the library.
///
/// # Errors
///
/// Returns a sentence identifying any material, pattern or zoning read that failed.
pub fn stored_stamp(db: &Database, name: Option<&str>) -> Result<Option<String>, String> {
    let Some(name) = name else { return Ok(None) };
    let result = db.in_read_snapshot(|db| {
        let Some(row) = db.get_custom_material(name)
            .map_err(|e| format!("the custom material '{name}' could not be read: {e:#}"))?
        else {
            return Ok(None);
        };
        let pattern = db.load_material_pattern(name)
            .map_err(|e| format!("the Color Pattern of '{name}' could not be read: {e:#}"))?;
        let zones = db.load_material_zoning(name)
            .map_err(|e| format!("the color zones of '{name}' could not be read: {e:#}"))?;
        Ok(Some(row_stamp(&row, pattern.as_ref(), zones.as_ref())))
    });
    result.map_err(|e| format!("the custom material '{name}' could not be read: {e:#}"))?
}
