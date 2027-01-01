//! The custom-material data of the open design: the one answer every reader takes.
//!
//! A design's material name is one of four things ([`MaterialData`]): the material its file
//! carries (`pleochroma_editor::embedded_material`), a material of the browser's library, a
//! name nobody here holds, or nothing custom (a built-in, or no name). Saves, sheets,
//! readouts, Cutting Mode, Paths and the trial keys all read it here, from the document and the
//! library's records as they are now, so no copy of a material's data goes stale.

use crate::{
    custom_material::{builtin_name_conflict, stored_default_orientation},
    custom_material_store::StoredCustomMaterial,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    CrystalOrientation, Design,
    material::decode_pattern,
    native::{CustomMaterialSnapshot, load_notes_suffix, unused_snapshot_curves_sentence},
};
use pleochroma_editor::{
    color_pattern::records::stored_zones_pattern,
    embedded_material::{
        EmbeddedMaterial, RestoredEmbedded, apply_snapshot_pattern, held_with, material_snapshot,
        normalize_export_material, restore_embedded,
    },
    trials::{StoredSections, optics_stamp},
};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::Arc,
};

/// The material a design file carries, as the open document holds it.
#[derive(Debug, Clone)]
pub struct CarriedMaterial {
    /// Its names and data.
    pub embedded: EmbeddedMaterial,
    /// The catalogue material under the selection name; `None` for data this build cannot use.
    pub optics: Option<GemMaterial>,
}

/// Where the data of a design's material name comes from.
#[derive(Debug, Clone, Copy)]
pub enum MaterialData<'a> {
    /// A built-in material or no name: there is no custom data.
    Plain,
    /// The material the design file carries.
    Embedded(&'a EmbeddedMaterial),
    /// A material of the library.
    Library(&'a StoredCustomMaterial),
    /// A custom name neither the document nor the library holds.
    Missing(&'a str),
}

/// The data of the material `name` of a document that carries `embedded`, beside the library's
/// `records`.
#[must_use]
pub fn material_data<'a>(
    name: Option<&'a str>,
    embedded: Option<&'a EmbeddedMaterial>,
    records: &'a [StoredCustomMaterial],
) -> MaterialData<'a> {
    let Some(name) = name else {
        return MaterialData::Plain;
    };
    if let Some(embedded) = embedded.filter(|embedded| embedded.selection_name == name) {
        return MaterialData::Embedded(embedded);
    }
    if builtin_name_conflict(name).is_some() {
        return MaterialData::Plain;
    }
    record_of(records, name).map_or(MaterialData::Missing(name), MaterialData::Library)
}

impl MaterialData<'_> {
    /// The data a file carries for the material; `None` when there is none to carry.
    ///
    /// # Errors
    ///
    /// The sentence for a library material whose color or pattern cannot be written.
    pub fn snapshot(&self) -> Result<Option<CustomMaterialSnapshot>, String> {
        match self {
            Self::Plain | Self::Missing(_) => Ok(None),
            Self::Embedded(embedded) => Ok(Some(embedded.snapshot.as_ref().clone())),
            Self::Library(stored) => record_snapshot(stored).map(Some),
        }
    }

    /// The material's stored default Crystal Axis.
    #[must_use]
    pub fn default_orientation(&self) -> Option<CrystalOrientation> {
        stored_default_orientation(self.snapshot().ok().flatten().as_ref())
    }

    /// What tells this material's optics apart in a trial key: the editor's [`optics_stamp`]
    /// of a library record with its Color Pattern and color zones, or a digest of a file's data.
    #[must_use]
    pub fn optics_stamp(&self) -> Option<String> {
        match self {
            Self::Plain | Self::Missing(_) => None,
            Self::Embedded(embedded) => {
                let mut hasher = DefaultHasher::new();
                format!("{:?}", embedded.snapshot).hash(&mut hasher);
                Some(format!("{:016x}", hasher.finish()))
            }
            Self::Library(stored) => Some(optics_stamp(
                &stored.record.as_library(),
                StoredSections {
                    pattern_json: stored.pattern_json.as_deref(),
                    zoned_json: stored.zoning_json.as_deref(),
                    zoning_relative: stored.zoning_relative,
                },
            )),
        }
    }
}

/// The record of the library material called `name`, ignoring ASCII case.
fn record_of<'a>(
    records: &'a [StoredCustomMaterial],
    name: &str,
) -> Option<&'a StoredCustomMaterial> {
    records
        .iter()
        .find(|stored| stored.record.name.eq_ignore_ascii_case(name))
}

/// The data a file carries for the library material `stored`, with its Color Pattern.
///
/// # Errors
///
/// The sentence for a color or pattern that cannot be read or written.
pub fn record_snapshot(stored: &StoredCustomMaterial) -> Result<CustomMaterialSnapshot, String> {
    let name = &stored.record.name;
    let mut pattern = stored
        .pattern_json
        .as_deref()
        .map(decode_pattern)
        .transpose()
        .map_err(|error| format!("The pattern for '{name}' could not be read: {error}"))?;
    // Zones stored without a pattern (a copy of Ametrine) travel as one.
    if pattern.is_none()
        && let Some(zoned) = stored.zoning_json.as_deref()
    {
        pattern = Some(stored_zones_pattern(name, zoned, stored.zoning_relative)?);
    }
    material_snapshot(name, &stored.record.as_library(), pattern.as_ref())
}

/// Whether the library holds `embedded`'s native name with the very data the file carries.
#[must_use]
pub fn library_holds(records: &[StoredCustomMaterial], embedded: &EmbeddedMaterial) -> bool {
    record_of(records, &embedded.native_name).is_some_and(|stored| {
        record_snapshot(stored).is_ok_and(|snapshot| snapshot == *embedded.snapshot)
    })
}

/// The `(name, specific gravity)` pairs a carat estimate of a design in the open document takes:
/// the carried material's under its selection name, then the library's.
#[must_use]
pub fn specific_gravities(
    embedded: Option<&EmbeddedMaterial>,
    records: &[StoredCustomMaterial],
) -> Vec<(String, f64)> {
    let carried = embedded.and_then(|embedded| {
        let gravity = embedded.snapshot.specific_gravity?;
        Some((embedded.selection_name.clone(), gravity))
    });
    carried
        .into_iter()
        .chain(records.iter().filter_map(|stored| {
            let gravity = record_snapshot(stored).ok()?.specific_gravity?;
            Some((stored.record.name.clone(), gravity))
        }))
        .collect()
}

/// Whether the open design's autosave carries the data of the library material `name`.
///
/// The design then names that material, so storing the material has to write the autosave
/// again: a reload would otherwise take the data from before as the design's own copy. A
/// design with a copy of its own selects it under another name and is not concerned.
#[must_use]
pub fn autosave_follows(design: &Design, name: &str) -> bool {
    design
        .material
        .name
        .as_deref()
        .is_some_and(|held| held.eq_ignore_ascii_case(name))
}

/// A design as a file is written from it.
#[derive(Debug, Clone)]
pub struct FileMaterial {
    /// The design, naming its material as files do.
    pub design: Design,
    /// The material data the file carries.
    pub snapshot: Option<CustomMaterialSnapshot>,
    /// The custom name the file holds without data, since nobody here has it.
    pub missing: Option<String>,
}

/// What a `.psdd` file of `design` names and carries.
///
/// # Errors
///
/// The sentence for a library material whose color or pattern cannot be written.
pub fn file_material(
    design: &Design,
    embedded: Option<&EmbeddedMaterial>,
    records: &[StoredCustomMaterial],
) -> Result<FileMaterial, String> {
    let data = material_data(design.material.name.as_deref(), embedded, records);
    let snapshot = data.snapshot()?;
    let missing = match data {
        MaterialData::Missing(name) => Some(name.to_owned()),
        _ => None,
    };
    let mut written = design.clone();
    if let Some(embedded) = embedded {
        embedded.restore_native_name(&mut written);
    }
    Ok(FileMaterial {
        design: written,
        snapshot,
        missing,
    })
}

/// The "Notes: one; two." sentence of the open message in the browser and on the phone, for
/// what the loader set aside or repaired (`LoadedDesign::load_notes`).
///
/// A note `said` already states (the carried material's sentence) is left out. `None` when
/// nothing is left to tell.
#[must_use]
pub fn load_notes_sentence(load_notes: &[String], said: Option<&str>) -> Option<String> {
    let rest: Vec<String> = load_notes
        .iter()
        .filter(|note| said.is_none_or(|said| !said.contains(note.as_str())))
        .cloned()
        .collect();
    let suffix = load_notes_suffix(&rest);
    (!suffix.is_empty()).then(|| suffix.trim_start().to_owned())
}

/// The sentence a save adds when the material `name` has no data on this device, in the
/// browser and on the phone.
#[must_use]
pub fn missing_data_sentence(name: &str) -> String {
    format!(
        "The material data of '{name}' is not on this device, so the file names the material \
         without it."
    )
}

/// A design as a `.asc`, `.gcs`, cutting sheet or Cutting Mode reads it.
#[derive(Debug, Clone)]
pub struct PrintedMaterial {
    /// The design, naming its material as printed.
    pub design: Design,
    /// The catalogue, with the carried material under that name.
    pub custom: Arc<Vec<GemMaterial>>,
    /// The specific gravities for the carat estimate.
    pub specific_gravity: Vec<(String, f64)>,
    /// The material's stored default Crystal Axis.
    pub default_orientation: Option<CrystalOrientation>,
}

/// What is printed of `design`, with the page's catalogue `custom`.
///
/// # Errors
///
/// The design names a carried material whose data this build cannot use.
pub fn printed_material(
    design: &Design,
    embedded: Option<&EmbeddedMaterial>,
    records: &[StoredCustomMaterial],
    custom: &[GemMaterial],
) -> Result<PrintedMaterial, String> {
    let selected = embedded.filter(|embedded| embedded.is_selected_by(design));
    let default_orientation =
        material_data(design.material.name.as_deref(), selected, records).default_orientation();
    let specific_gravity = selected.map_or_else(
        || specific_gravities(None, records),
        |embedded| {
            // The file's own figure or none: never that of a library material of the name.
            embedded
                .snapshot
                .specific_gravity
                .map(|gravity| (embedded.native_name.clone(), gravity))
                .into_iter()
                .collect()
        },
    );
    let mut printed = design.clone();
    let mut custom = Arc::new(custom.to_vec());
    normalize_export_material(&mut printed, &mut custom, selected)?;
    Ok(PrintedMaterial {
        design: printed,
        custom,
        specific_gravity,
        default_orientation,
    })
}

/// A file's material data taken into the document, with what the open message says of it.
#[derive(Debug, Clone)]
pub struct Carried {
    /// What the document keeps.
    pub material: CarriedMaterial,
    /// The sentence for the open message.
    pub note: String,
    /// Whether the message is a warning.
    pub problem: bool,
}

/// Takes the data `snapshot` a design file carries for the material `name`; `None` when the
/// library holds that name with equal data, so the design uses the library's material.
///
/// `catalogue` is what the new selection name must not collide with. An older version's edit of
/// the color beside the recipe keeps the recipe, as the desktop does without its color dialog.
pub fn carry_file_material(
    name: String,
    snapshot: CustomMaterialSnapshot,
    records: &[StoredCustomMaterial],
    catalogue: &[GemMaterial],
    design_width_mm: Option<f64>,
    fresh_id: impl FnMut() -> String,
) -> Option<Carried> {
    if record_of(records, &name)
        .is_some_and(|stored| record_snapshot(stored).is_ok_and(|held| held == snapshot))
    {
        return None;
    }
    let restored = restore_embedded(name, snapshot, catalogue, design_width_mm, fresh_id);
    let mut note = restored.note();
    let unused_curves = unused_snapshot_curves_sentence(&restored.embedded.snapshot);
    if let Some(sentence) = &unused_curves {
        note.push(' ');
        note.push_str(sentence);
    }
    let RestoredEmbedded {
        mut embedded,
        optics,
        pattern_note,
    } = restored;
    let mut optics = optics.ok();
    if optics.is_some() && embedded.resolve_color_conflict(true) {
        optics = pleochroma_cut_core::native::try_gem_material_from_custom_snapshot(
            &embedded.selection_name,
            &embedded.snapshot,
        )
        .ok()
        .map(|plain| apply_snapshot_pattern(plain, &embedded.snapshot, design_width_mm).0);
    }
    let problem = optics.is_none() || pattern_note.is_some() || unused_curves.is_some();
    Some(Carried {
        material: CarriedMaterial { embedded, optics },
        note,
        problem,
    })
}

/// Takes the material data a stored design (a variant) carries into the open document.
///
/// The document already holds `carried`. Names `design`'s material as the document selects it
/// and returns the entry to add. `None` when nothing is to be added: no `snapshot`, the
/// library holds it with equal data, or the document holds it already.
pub fn adopt_stored_material(
    design: &mut Design,
    snapshot: Option<CustomMaterialSnapshot>,
    records: &[StoredCustomMaterial],
    carried: &[CarriedMaterial],
    catalogue: &[GemMaterial],
    fresh_id: impl FnMut() -> String,
) -> Option<Carried> {
    let snapshot = snapshot?;
    let name = design.material.name.clone()?;
    let held = carried.iter().map(|carried| &carried.embedded);
    if let Some(held) = held_with(held, &name, &snapshot) {
        design.material.name = Some(held.selection_name.clone());
        return None;
    }
    let width = design.girdle_diameter_mm;
    let taken = carry_file_material(name, snapshot, records, catalogue, width, fresh_id)?;
    design.material.name = Some(taken.material.embedded.selection_name.clone());
    Some(taken)
}

/// The materials two compared designs bring that `catalogue` does not hold.
///
/// Names each design's material as the comparison selects it. The open document, which holds
/// `carried`, is not changed.
#[must_use]
pub fn brought_materials(
    sides: [(&mut Design, Option<CustomMaterialSnapshot>); 2],
    records: &[StoredCustomMaterial],
    carried: &[CarriedMaterial],
    catalogue: &[GemMaterial],
    mut fresh_id: impl FnMut() -> String,
) -> Vec<GemMaterial> {
    let mut known = carried.to_vec();
    let mut all = catalogue.to_vec();
    let mut brought = Vec::new();
    for (design, data) in sides {
        let taken = adopt_stored_material(design, data, records, &known, &all, &mut fresh_id);
        if let Some(taken) = taken {
            if let Some(optics) = &taken.material.optics {
                all.push(optics.clone());
                brought.push(optics.clone());
            }
            known.push(taken.material);
        }
    }
    brought
}

#[cfg(test)]
mod tests;
