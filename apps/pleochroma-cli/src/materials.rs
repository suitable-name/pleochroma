//! Materials: the catalogue a command resolves names against, and the one material a command
//! scores a design in.
//!
//! The catalogue is the built-in presets plus, when `--db` names a design library, its custom
//! materials (opened read-only) and the one custom material a `.psdd` file may carry as
//! its own snapshot. A design names its material by name; `--material` and `--ri` replace it.
//!
//! # Library rows are read as the desktop reads them
//!
//! [`gem_from_row`] builds a library row's `GemMaterial` with `LibraryMaterial::gem_material`
//! of `pleochroma-cut-core`, the same code the desktop editor runs. That restores the
//! refractive index, dispersion (or its Sellmeier/Cauchy curve), birefringence, body color,
//! the stored crystal system, optical character, biaxial delta, per-axis dispersion and the
//! physics color recipe.
//!
//! # Library materials are saved as the desktop saves them
//!
//! The catalogue also keeps each library row's [`CustomMaterialSnapshot`], built with
//! `LibraryMaterial::try_snapshot`, the code the desktop's Save runs. A `.psdd` file that names
//! a library material embeds it ([`Catalogue::library_snapshot`]), so the file opens on a machine
//! without the library, and without `--db`.

use crate::{args::MaterialArg, outcome::CliError};
use pleochroma::{geometry::GpuFacetPlane, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    CrystalOrientation, Design, MaterialSelection,
    material::{
        ColorModeError, LibraryMaterial, built_in_material_by_exact_name, crystal_system_from_name,
    },
    native::CustomMaterialSnapshot,
};
use pleochroma_editor::{
    material::sort_material_names,
    material_lookup::{
        EditorMaterialLookup, MaterialProblem, StoneMaterial, design_stone_material,
        resolve_stone_material,
    },
    material_reference::CustomGemData,
};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use std::path::Path;

mod gravity;

/// The words for a library whose material table cannot be read.
///
/// A table or a column that is missing means the library was last written by an older version.
/// This tool opens a library read-only and so cannot bring it up to date; the desktop app does
/// that when it opens one.
fn unreadable_library(path: &Path, error: &str) -> String {
    let older = error.contains("no such column") || error.contains("no such table");
    let hint = if older {
        " The library was last written by an older version of Pleochroma. Open it once in \
         Pleochroma Cut, which brings it up to date; this tool only reads a library."
    } else {
        ""
    };
    format!(
        "cannot read the custom materials of {}: {error}.{hint}",
        path.display()
    )
}

/// The built-in materials plus the custom ones a command may name.
#[derive(Debug, Clone, Default)]
pub struct Catalogue {
    custom: Vec<GemMaterial>,
    /// Recorded crystal systems, kept separate from the renderer's inferred systems.
    reference_data: Vec<(String, CustomGemData)>,
    /// The snapshot of each library row, by the row's name.
    snapshots: Vec<(String, CustomMaterialSnapshot)>,
    /// The stored default Crystal Axis of each library row that has one, by the row's name.
    defaults: Vec<(String, CrystalOrientation)>,
    /// The sentence for each library row whose per-axis curves are not used, by the row's name.
    curve_notes: Vec<(String, String)>,
}

impl Catalogue {
    /// The catalogue for a command: the custom materials of the library at `db` (read-only),
    /// and `from_file`, the custom material the design file itself carries, unless the library
    /// already has one of that name.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when the library cannot be opened or its material table cannot be read.
    pub fn open(db: Option<&Path>, from_file: Option<GemMaterial>) -> Result<Self, CliError> {
        let rows = match db {
            Some(path) => {
                let database =
                    Database::open_read_only(&path.to_string_lossy()).map_err(|error| {
                        CliError::io(format!(
                            "cannot open the design library {}: {error:#}",
                            path.display()
                        ))
                    })?;
                database.get_custom_materials().map_err(|error| {
                    CliError::io(unreadable_library(path, &format!("{error:#}")))
                })?
            }
            None => Vec::new(),
        };
        Self::from_rows(&rows, from_file)
    }

    /// The catalogue of the library rows `rows` and, unless a row has the same name, `from_file`.
    ///
    /// # Errors
    ///
    /// [`CliError::io`] when the color of a library material cannot be written into its
    /// snapshot (see [`row_snapshot`]): the command stops and says which material, instead of
    /// saving designs that lose the color.
    pub fn from_rows(
        rows: &[CustomMaterialRow],
        from_file: Option<GemMaterial>,
    ) -> Result<Self, CliError> {
        let mut custom: Vec<GemMaterial> = rows.iter().map(gem_from_row).collect();
        let snapshots = rows
            .iter()
            .map(|row| {
                row_snapshot(&row.name, library_material(row).try_snapshot())
                    .map(|snapshot| (row.name.clone(), snapshot))
            })
            .collect::<Result<Vec<_>, CliError>>()?;
        if let Some(gem) = from_file
            && !custom
                .iter()
                .any(|known| known.name.eq_ignore_ascii_case(&gem.name))
        {
            custom.push(gem);
        }
        let defaults = rows
            .iter()
            .filter_map(|row| {
                library_material(row)
                    .default_orientation()
                    .map(|found| (row.name.clone(), found))
            })
            .collect();
        // The system is a column of its own, even for rows without gem data JSON.
        let reference_data = rows
            .iter()
            .map(|row| {
                let data = CustomGemData {
                    crystal_system: row
                        .crystal_system
                        .as_deref()
                        .and_then(crystal_system_from_name),
                    ..CustomGemData::default()
                };
                (row.name.clone(), data)
            })
            .collect();
        let curve_notes = rows
            .iter()
            .filter_map(|row| {
                library_material(row)
                    .unused_curves_sentence()
                    .map(|sentence| (row.name.clone(), sentence))
            })
            .collect();
        Ok(Self {
            custom,
            reference_data,
            snapshots,
            defaults,
            curve_notes,
        })
    }

    /// The stored default Crystal Axis of the library material `design` names, read from its
    /// row (the axes baked into the material cannot show a default of tilt 0): what the cutting
    /// sheet needs to print its Orientation block. `None` for a built-in material, a design that
    /// names none, and a row with no stored default.
    #[must_use]
    pub fn stored_default(&self, design: &Design) -> Option<CrystalOrientation> {
        let name = design.material.name.as_deref()?;
        self.defaults
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, orientation)| *orientation)
    }

    /// The sentence saying that the per-axis curves of the library material `name` are not
    /// used; `None` for every other material.
    fn curve_note(&self, name: &str) -> Option<&str> {
        self.curve_notes
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, sentence)| sentence.as_str())
    }

    /// The library's recorded systems for the Material Reference table and detail header.
    #[must_use]
    pub fn reference_data(&self) -> &[(String, CustomGemData)] {
        &self.reference_data
    }

    /// The custom materials, library first.
    #[must_use]
    pub fn custom(&self) -> &[GemMaterial] {
        &self.custom
    }

    /// The snapshot a saved design on the library material `name` carries, as the desktop's Save
    /// writes it. `None` for a built-in material name (any build knows those: the desktop
    /// embeds nothing for them either) and for a name the library does not have.
    #[must_use]
    pub fn library_snapshot(&self, name: &str) -> Option<&CustomMaterialSnapshot> {
        if built_in_material_by_exact_name(name).is_some() {
            return None;
        }
        self.snapshots
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, snapshot)| snapshot)
    }

    /// The material named exactly `name` (any letter case): a custom material first, then a
    /// built-in one, then the built-in a second name stands for ("Sphene" is "Titanite
    /// (Sphene)", [`GemMaterial::alias_target`]). Unlike a design's own lookup this never
    /// matches part of a name.
    #[must_use]
    pub fn lookup_exact(&self, name: &str) -> Option<GemMaterial> {
        self.custom
            .iter()
            .find(|known| known.name.eq_ignore_ascii_case(name))
            .cloned()
            .or_else(|| built_in_material_by_exact_name(name))
            .or_else(|| GemMaterial::alias_target(name).and_then(built_in_material_by_exact_name))
    }

    /// Every name a command may use, built-ins and custom materials in one case-insensitive
    /// alphabetical list (what the "unknown material" error shows).
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = GemMaterial::all_materials()
            .into_iter()
            .map(|gem| gem.name)
            .chain(self.custom.iter().map(|gem| gem.name.clone()))
            .collect();
        sort_material_names(&mut names);
        names
    }
}

/// The snapshot of the library material `name`, or the error saying that its color cannot be
/// saved and why (the [`ColorModeError`]'s own words). Never dropped: a design saved with the
/// snapshot without its color would open without it.
fn row_snapshot(
    name: &str,
    snapshot: Result<CustomMaterialSnapshot, ColorModeError>,
) -> Result<CustomMaterialSnapshot, CliError> {
    snapshot.map_err(|error| {
        CliError::io(format!(
            "the color of the library material {name:?} cannot be saved with a design: {error}"
        ))
    })
}

/// The shared [`LibraryMaterial`] of a library row. The row's fields are copied into it, because
/// the vault crate that owns the row cannot name that type.
fn library_material(row: &CustomMaterialRow) -> LibraryMaterial<'_> {
    LibraryMaterial {
        name: &row.name,
        refractive_index: row.refractive_index,
        dispersion: row.dispersion,
        birefringence: row.birefringence,
        absorption_rgb: row.absorption_rgb,
        crystal_system: row.crystal_system.as_deref(),
        optical_character: row.optical_character.as_deref(),
        biaxial_delta_beta_alpha: row.biaxial_delta_beta_alpha,
        specific_gravity: row.specific_gravity,
        color_recipe_json: row.color_recipe_json.as_deref(),
        dispersion_model_json: row.dispersion_model_json.as_deref(),
        absorption_bands_json: row.absorption_bands_json.as_deref(),
        c_axis_tilt_deg: row.c_axis_tilt_deg,
        c_axis_azimuth_deg: row.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: row.c_axis_second_azimuth_deg,
        per_axis_dispersion_json: row.per_axis_dispersion_json.as_deref(),
        inclusion_families_json: row.inclusion_families_json.as_deref(),
        structure_json: row.structure_json.as_deref(),
        gem_data_json: row.gem_data_json.as_deref(),
    }
}

/// The `GemMaterial` of a library row: the very material the desktop editor builds from the same
/// row (see the module documentation).
#[must_use]
pub fn gem_from_row(row: &CustomMaterialRow) -> GemMaterial {
    library_material(row).gem_material()
}

/// The material a command scores a design in.
#[derive(Debug, Clone)]
pub struct Scoring {
    /// The selection that produced it (what `retarget` saves as the design's material).
    pub selection: MaterialSelection,
    /// The catalog decision: the material, its refractive index at the sodium D line and its
    /// critical angle. Rate it on a stone with [`Scoring::sized_gem`].
    pub resolved: StoneMaterial,
    /// How to say it in a report: `Diamond`, `refractive index 1.7600`.
    pub label: String,
    /// What is worth saying aloud: an assumption (the design names no material, or only an
    /// index), and per-axis curves of a library material that are not used.
    pub note: Option<String>,
}

impl Scoring {
    /// The refractive index scoring is done at.
    #[must_use]
    pub const fn n_d(&self) -> f64 {
        self.resolved.n_d()
    }

    /// The material rated on `design`'s stone, sized by the girdle width
    /// ([`StoneMaterial::rated`]), the same material the live render and `optimize` score.
    /// Every command that scores optics (`metrics`, `validate`, `sweep`, `optimize`) takes this,
    /// so its figures match the render. A design with no girdle width is scored as the
    /// render shows it at Stone Size "not set".
    #[must_use]
    pub fn sized_gem(&self, design: &Design, planes: &[GpuFacetPlane]) -> GemMaterial {
        self.resolved.rated(design, planes)
    }
}

/// The selection naming `canonical`. The specific gravity override and the color stay only
/// while the material does, as in the editor's Retarget: a figure typed for one species does
/// not weigh another.
#[must_use]
pub fn named_selection(base: &MaterialSelection, canonical: &str) -> MaterialSelection {
    let same = base
        .name
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case(canonical));
    MaterialSelection {
        name: Some(canonical.to_string()),
        specific_gravity_override: base.specific_gravity_override.filter(|_| same),
        refractive_index_override: None,
        body_color_override: if same { base.body_color_override } else { None },
        body_color_bands_override: if same {
            base.body_color_bands_override.clone()
        } else {
            None
        },
        absorption_path_scale_override: if same {
            base.absorption_path_scale_override
        } else {
            None
        },
        color_pattern_override: base.color_pattern_override.clone().filter(|_| same),
        color_variant_override: base.color_variant_override.clone().filter(|_| same),
    }
}

/// The selection of a bare refractive index `ri`, keeping the specific gravity override and the
/// body color only when the design had no name either.
#[must_use]
pub fn ri_selection(base: &MaterialSelection, ri: f64) -> MaterialSelection {
    let nameless = base.name.is_none();
    MaterialSelection {
        name: None,
        specific_gravity_override: base.specific_gravity_override.filter(|_| nameless),
        refractive_index_override: Some(ri),
        body_color_override: base.body_color_override.filter(|_| nameless),
        // The bands are dropped with a name change (a bare-RI selection recolors nothing).
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// How a selection reads in a report: `Diamond`, `Quartz, refractive index 1.7000`,
/// `refractive index 1.7600`.
#[must_use]
pub fn label_of(selection: &MaterialSelection, n_d: f64) -> String {
    match (&selection.name, selection.refractive_index_override) {
        (Some(name), Some(_)) => format!("{name}, refractive index {n_d:.4}"),
        (Some(name), None) => name.clone(),
        (None, Some(_)) => format!("refractive index {n_d:.4}"),
        (None, None) => "none".to_string(),
    }
}

/// The error for a material name nothing answers to, naming what is available.
fn unknown_material(name: &str, catalogue: &Catalogue) -> CliError {
    let hint = if catalogue.custom().is_empty() {
        " (custom materials need --db)"
    } else {
        ""
    };
    CliError::usage(format!(
        "unknown material {name:?}: it is not a built-in material{hint}. Available: {}",
        catalogue.names().join(", ")
    ))
}

/// The refusal for a selection the editor's catalog cannot prepare. A problem of `--material`
/// or `--ri` is a usage error; one of the design's own material is a design error that says
/// how to choose another.
fn scoring_error(problem: &MaterialProblem, from_arg: bool) -> CliError {
    if from_arg {
        return CliError::usage(problem.sentence());
    }
    CliError::design(match problem {
        MaterialProblem::MissingTarget => problem.sentence(),
        MaterialProblem::NotInCatalog(name) => format!(
            "the design's material {name:?} is not a built-in material or a custom material of \
             the library: give --db FILE with that library, or choose one with --material NAME \
             or --ri N"
        ),
        MaterialProblem::NoMaterial(index) => format!(
            "the design names no material and its refractive index {index:.4} matches no \
             listed material: choose one with --material NAME or --ri N"
        ),
        MaterialProblem::InvalidRefractiveIndex(_) | MaterialProblem::IndexDoesNotFit { .. } => {
            format!(
                "{} Or choose one with --material NAME or --ri N.",
                problem.sentence()
            )
        }
    })
}

/// The material to score `design` in: `arg` when given, else the design's own.
///
/// A design that names no material is scored as the built-in material its schedule's refractive
/// index matches, and the result's `note` says so; when none matches it is refused, and so is a
/// design that names a material the catalogue does not have. Nothing is scored as diamond or as
/// a flat index nobody chose.
///
/// # Errors
///
/// [`CliError::usage`] for an unknown `--material` or an unusable `--ri`; [`CliError::design`]
/// for a design whose own material cannot be resolved.
pub fn resolve_scoring(
    design: &Design,
    catalogue: &Catalogue,
    arg: Option<&MaterialArg>,
) -> Result<Scoring, CliError> {
    let selection = match arg {
        Some(MaterialArg::Named(name)) => {
            let gem = catalogue
                .lookup_exact(name)
                .ok_or_else(|| unknown_material(name, catalogue))?;
            named_selection(&design.material, &gem.name)
        }
        Some(MaterialArg::Ri(ri)) => ri_selection(&design.material, *ri),
        None => design.material.clone(),
    };
    let resolved = resolve_stone_material(
        &selection,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(catalogue.custom()),
    )
    .map_err(|problem| scoring_error(&problem, arg.is_some()))?;
    // What the person typed on the command line needs no note back.
    let source = resolved.source_note().filter(|_| arg.is_none());
    // Curves that are not used are said also for a material named on the command line.
    let curves = selection
        .name
        .as_deref()
        .and_then(|name| catalogue.curve_note(name));
    let notes: Vec<String> = source
        .into_iter()
        .chain(curves.map(str::to_owned))
        .collect();
    let note = (!notes.is_empty()).then(|| notes.join(" "));
    let label = if selection.name.is_none() && selection.refractive_index_override.is_none() {
        resolved.name().to_string()
    } else {
        label_of(&selection, resolved.n_d())
    };
    Ok(Scoring {
        selection,
        resolved,
        label,
        note,
    })
}

/// The design's own material, resolved once against the catalogue: the "current material"
/// column of the retarget metrics. `None` when the design's material cannot be resolved, which
/// leaves that column empty (the plan itself refuses a material the catalogue lacks).
#[must_use]
pub fn current_gem(design: &Design, catalogue: &Catalogue) -> Option<StoneMaterial> {
    design_stone_material(design, catalogue.custom()).ok()
}

#[cfg(test)]
mod tests;
