//! Adopting a planned stone as a custom material: staged first, written when the editor takes it.
//!
//! [`stage_adoption`] works out the material and its zones and checks the destination without
//! writing anything. [`StagedAdoption::commit`] writes them once the editor has approved the
//! change, and [`CommittedAdoption::rollback`] puts the vault back exactly as it was when the
//! editor then refuses. Each compares what the library holds and writes in one transaction, so
//! what another window stored meanwhile is never overwritten: the commit is refused, and the
//! rollback leaves that window's material and says so. Both write to the library, so they run
//! on a worker.
//!
//! A custom material that Use Color did not make, or that the cutter saved since, is never
//! replaced just because its name matches the generated "<plan> - <design> color". What Use Color
//! made is told by the provenance mark the vault keeps with the zone row
//! (`Database::material_zoning_adopted`), which a save of the cutter clears; a cutter's own
//! material may have zones, a library from before the mark has none marked, and a marked material
//! with a color pattern was edited.

use anyhow::{Context, Result, bail};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_cut_core::{
    material::{
        absorption_bands_to_json, built_in_specific_gravity, crystal_system_name,
        optical_character_name, per_axis_dispersion_of_material, per_axis_dispersion_to_json,
    },
    native::dispersion_model_to_json,
    rough_plan::zoned_plan::{
        AdoptedColour, StonePlacement, ZONING_FORMAT_VERSION, adopt_colour, encode_zoned,
    },
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        material::CustomMaterialRow,
        zoning::{MaterialSwap, MaterialZoningRow, StoredMaterial},
    },
};

/// The material the rough was planned with, as the adopted material copies its optics from.
#[derive(Debug, Clone, Copy)]
pub enum HostMaterial<'a> {
    /// A catalogue (custom) material: its row is copied.
    Custom(&'a CustomMaterialRow),
    /// A built-in preset: its optics are read off the material.
    BuiltIn(&'a GemMaterial),
}

/// Everything [`stage_adoption`] needs.
#[derive(Debug, Clone, Copy)]
pub struct AdoptRequest<'a> {
    /// The rough's name (the plan's name), the first stem of the material name.
    pub rough_name: &'a str,
    /// The title of the stone's design, the second stem of the material name (so two designs
    /// adopted from one plan get two materials).
    pub design_title: &'a str,
    /// The rough color's zones in the rough frame.
    pub rough_zoned: &'a ZonedAbsorption,
    /// Where the stone sits, in the pose it is cut in.
    pub placement: StonePlacement,
    /// The stone's girdle width at its planned size, in mm: the design's rotating-caliper
    /// width (`DesignInfo::width_units`, what the editor's girdle width measures) times
    /// `pose.mm_per_unit`.
    pub stone_width_mm: f64,
    /// The rough's host material.
    pub host: HostMaterial<'a>,
}

/// An adoption worked out but not yet written: the rows and what they replace.
#[derive(Debug, Clone, PartialEq)]
pub struct StagedAdoption {
    /// What the commit writes: the material row and its zones, marked as made by Use Color.
    new: StoredMaterial,
    /// What was stored under the name when staging; commit refuses when it changed since.
    previous: Option<StoredMaterial>,
}

/// A written adoption: what [`StagedAdoption::commit`] stored and what it replaced.
#[derive(Debug)]
pub struct CommittedAdoption {
    /// What the commit left under the name.
    written: StoredMaterial,
    /// What it replaced, `None` when the name was free.
    previous: Option<StoredMaterial>,
}

/// The custom-material row of a host material with the base zone's bands.
fn adopted_row(name: &str, host: HostMaterial<'_>, adopted: &AdoptedColour) -> CustomMaterialRow {
    let bands_json = absorption_bands_to_json(&adopted.base_bands);
    match host {
        HostMaterial::Custom(row) => CustomMaterialRow {
            name: name.to_string(),
            absorption_rgb: [0.0; 3],
            // The host's color recipe would take precedence over the bands: dropped.
            color_recipe_json: None,
            absorption_bands_json: bands_json,
            ..row.clone()
        },
        HostMaterial::BuiltIn(material) => {
            let n_d = material.dispersion.n_d();
            let n_f = material.dispersion.evaluate(486.13);
            let n_c = material.dispersion.evaluate(656.27);
            let specific_gravity = built_in_specific_gravity(&material.name)
                .map(|sg| pleochroma::cast::f64_to_f32(sg.representative));
            CustomMaterialRow {
                name: name.to_string(),
                refractive_index: n_d,
                dispersion: n_f - n_c,
                birefringence: material.birefringence_delta,
                absorption_rgb: [0.0; 3],
                crystal_system: Some(crystal_system_name(material.crystal_system).to_string()),
                optical_character: Some(
                    optical_character_name(material.optical_character).to_string(),
                ),
                biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha,
                // The host's own extraordinary / principal-axis curves, so the copy refracts like
                // the species it was adopted from rather than with the constant offset.
                per_axis_dispersion_json: per_axis_dispersion_of_material(material)
                    .and_then(|curves| per_axis_dispersion_to_json(&curves)),
                specific_gravity,
                color_recipe_json: None,
                dispersion_model_json: Some(dispersion_model_to_json(&material.dispersion)),
                absorption_bands_json: bands_json,
                c_axis_tilt_deg: None,
                c_axis_azimuth_deg: None,
                c_axis_second_azimuth_deg: None,
                inclusion_families_json: None,
                structure_json: None,
                gem_data_json: None,
            }
        }
    }
}

/// Whether Use Color made the material and nobody edited it since.
const fn may_replace(stored: &StoredMaterial) -> bool {
    stored.adopted && stored.zoning.is_some() && stored.pattern.is_none()
}

/// What the vault holds under `name`, when Use Color may replace it.
///
/// # Errors
///
/// The vault read fails, or a custom material of that name exists that Use Color did not make or
/// the cutter edited since: it is the cutter's own and is never replaced.
fn destination(db: &Database, name: &str) -> Result<Option<StoredMaterial>> {
    let Some(stored) = db.stored_material(name)? else {
        return Ok(None);
    };
    if !may_replace(&stored) {
        bail!(
            "'{name}' is in the library and was made or edited by you, so Use Color does not replace it. Rename that material, the plan or the design first"
        );
    }
    Ok(Some(stored))
}

/// The message of an adoption's error: the whole chain of `error` as one sentence with one
/// full stop.
#[must_use]
pub fn refusal_text(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    format!("{}.", text.strip_suffix('.').unwrap_or(&text))
}

/// Works out the adoption of one planned stone without writing anything.
///
/// Committing it creates the custom material `"<plan> - <design> color"` (its row holds the BASE
/// zone, so a build that ignores zones still renders it) and its `material_zoning` row (the zones
/// in the stone frame, mm, not relative to stone), replacing both when a material of that name
/// exists that Use Color made and nobody edited.
///
/// # Errors
///
/// The placement or width is unusable, the name belongs to a custom material Use Color did not
/// make or the cutter edited, or the vault cannot be read.
pub fn stage_adoption(db: &Database, request: &AdoptRequest<'_>) -> Result<StagedAdoption> {
    let Some(adopted) = adopt_colour(
        request.rough_name,
        request.design_title,
        request.rough_zoned,
        &request.placement,
        request.stone_width_mm,
    ) else {
        bail!(
            "This stone's color cannot be used: its pose, its size or the color zones of the plan are not usable"
        );
    };
    let name = adopted.material_name.clone();
    let previous = destination(db, &name)?;

    let row = adopted_row(&name, request.host, &adopted);
    let zoning_row = MaterialZoningRow {
        material_name: name.clone(),
        zoned_json: encode_zoned(&adopted.zoning)
            .with_context(|| format!("The color zones of '{name}' could not be saved"))?,
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    };
    Ok(StagedAdoption {
        new: StoredMaterial {
            row,
            zoning: Some(zoning_row),
            pattern: None,
            adopted: true,
        },
        previous,
    })
}

impl StagedAdoption {
    /// The name the material is written under.
    #[must_use]
    pub fn material_name(&self) -> &str {
        &self.new.row.name
    }

    /// Whether an adopted material stands under the name, so the commit replaces it.
    #[must_use]
    pub const fn replaces(&self) -> bool {
        self.previous.is_some()
    }

    /// Writes the material and its zones, only while the library still holds what staging saw.
    /// The comparison and the write are one transaction: on any failure nothing is stored.
    ///
    /// # Errors
    ///
    /// What is stored under the name is no longer what staging saw (another window changed,
    /// created or removed it meanwhile; nothing is written), or the vault write fails.
    pub fn commit(&self, db: &Database) -> Result<CommittedAdoption> {
        let name = &self.new.row.name;
        let swap = db
            .swap_material_if_unchanged(name, self.previous.as_ref(), Some(&self.new))
            .with_context(|| {
                format!("The material '{name}' and its color zones could not be saved")
            })?;
        match swap {
            MaterialSwap::Written(Some(written)) => Ok(CommittedAdoption {
                written: *written,
                previous: self.previous.clone(),
            }),
            MaterialSwap::Written(None) | MaterialSwap::Changed => bail!(
                "The material '{name}' changed while the design was opening, so it was not replaced"
            ),
        }
    }
}

impl CommittedAdoption {
    /// The name of the written material.
    #[must_use]
    pub fn material_name(&self) -> &str {
        &self.written.row.name
    }

    /// Takes the adoption back: puts the replaced material, its zones and its mark back, or
    /// removes the new one when the name was free. Only while the library still holds what the
    /// commit wrote; the comparison and the write are one transaction.
    ///
    /// # Errors
    ///
    /// Another window changed the material meanwhile (it is then left as it is), or the vault
    /// write fails.
    pub fn rollback(self, db: &Database) -> Result<()> {
        let name = &self.written.row.name;
        let swap = db
            .swap_material_if_unchanged(name, Some(&self.written), self.previous.as_ref())
            .with_context(|| format!("The material '{name}' could not be put back"))?;
        if swap == MaterialSwap::Changed {
            bail!("The material '{name}' was changed in another window, so it was left as it is");
        }
        Ok(())
    }
}

#[cfg(test)]
pub(in crate::gui) mod tests;
