//! Transactional writes for the material editor and its side records.

use anyhow::{Context, Result, bail, ensure};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_cut_core::{
    material::{
        built_in_material_by_exact_name,
        pattern::{PATTERN_FORMAT_VERSION, decode_pattern, encode_pattern},
    },
    rough_plan::zoned_plan::{
        ZONING_FORMAT_VERSION, decode_zoned, encode_zoned, make_relative, resolve_relative,
    },
};
use pleochroma_editor::{
    color_pattern::records::column_without_zones,
    material_editor::{
        CarriedMaterial,
        zone_colors::{set_pattern_base_bands, with_base_bands},
    },
};
use pleochroma_vault::{
    db::sqlite::{ColorVariantRows, CustomMaterialParams, Database},
    model::zoning::{MaterialColorVariantRow, MaterialPatternRow, MaterialZoningRow},
};
use rusqlite::{Connection, OptionalExtension, params, types::Value};
use std::sync::Arc;

use crate::gui::{
    optics::{color_variant_store, crystal_optics::library_material},
    rough_colour::material_zones::{SaveZones, built_in_zoning},
    vault_write::{VaultIdentity, VaultWriter, check_table},
};

const MATERIAL_COLUMNS: &str = "name, refractive_index, dispersion, birefringence,
    absorption_r, absorption_g, absorption_b, crystal_system, optical_character,
    biaxial_delta_beta_alpha, per_axis_dispersion_json, specific_gravity, color_recipe_json,
    dispersion_model_json, absorption_bands_json, c_axis_tilt_deg, c_axis_azimuth_deg,
    c_axis_second_azimuth_deg, inclusion_families_json, structure_json, gem_data_json";

const MATERIAL_SCHEMA: &str = "id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE,
    refractive_index REAL NOT NULL, dispersion REAL NOT NULL, birefringence REAL NOT NULL,
    absorption_r REAL NOT NULL, absorption_g REAL NOT NULL, absorption_b REAL NOT NULL,
    crystal_system TEXT, optical_character TEXT, biaxial_delta_beta_alpha REAL,
    per_axis_dispersion_json TEXT, specific_gravity REAL, color_recipe_json TEXT,
    dispersion_model_json TEXT, absorption_bands_json TEXT, c_axis_tilt_deg REAL,
    c_axis_azimuth_deg REAL, c_axis_second_azimuth_deg REAL, inclusion_families_json TEXT,
    structure_json TEXT, gem_data_json TEXT";

const ZONE_SCHEMA: &str = "CREATE TABLE material_zoning (
    material_name TEXT PRIMARY KEY COLLATE NOCASE, relative_to_stone INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL, zoned_json TEXT NOT NULL, adopted INTEGER NOT NULL DEFAULT 0
)";
const PATTERN_SCHEMA: &str = "CREATE TABLE material_pattern (
    material_name TEXT PRIMARY KEY COLLATE NOCASE, version INTEGER NOT NULL, pattern_json TEXT NOT NULL
)";

pub(super) fn check_material_tables(conn: &Connection) -> Result<()> {
    let definition: String = conn.query_row(
        "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'custom_gem_materials'",
        [],
        |row| row.get(0),
    )?;
    let compact: String = definition
        .lines()
        .map(|line| line.split_once("--").map_or(line, |(sql, _)| sql))
        .flat_map(str::split_whitespace)
        .collect::<String>()
        .to_ascii_lowercase();
    let compact = compact.trim_end_matches(';');
    let columns = compact
        .strip_prefix("createtablecustom_gem_materials(")
        .or_else(|| compact.strip_prefix("createtable\"custom_gem_materials\"("))
        .and_then(|columns| columns.strip_suffix(')'))
        .context("This version cannot edit the material table")?;
    let definitions = |sql: &str| {
        let compact: String = sql
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase();
        let mut columns: Vec<_> = compact.split(',').map(str::to_owned).collect();
        columns.sort_unstable();
        columns
    };
    // Nullable columns added by older migrations may be in a different order.
    ensure!(
        definitions(columns) == definitions(MATERIAL_SCHEMA),
        "This version cannot edit the material table"
    );
    check_table(conn, "custom_gem_materials", &definition)?;
    let index: String = conn.query_row(
        "SELECT sql FROM sqlite_schema WHERE type = 'index'
         AND name = 'idx_custom_gem_materials_name_nocase' AND tbl_name = 'custom_gem_materials'",
        [],
        |row| row.get(0),
    )?;
    let index = index
        .split_whitespace()
        .collect::<String>()
        .to_ascii_lowercase();
    ensure!(
        index
            == "createuniqueindexidx_custom_gem_materials_name_nocaseoncustom_gem_materials(namecollatenocase)",
        "This version cannot edit the material name index"
    );
    check_table(conn, "material_zoning", ZONE_SCHEMA)?;
    check_table(conn, "material_pattern", PATTERN_SCHEMA)?;
    check_table(conn, ColorVariantRows::NAME, ColorVariantRows::TABLE_SQL)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct SideRows {
    pub(super) zoning: Option<MaterialZoningRow>,
    pub(super) pattern: Option<MaterialPatternRow>,
}

impl SideRows {
    pub(super) fn read(conn: &Connection, name: &str) -> Result<Self> {
        let zoning = conn
            .query_row(
                "SELECT material_name, relative_to_stone, version, zoned_json
             FROM material_zoning WHERE material_name = ?1",
                [name],
                |row| {
                    Ok(MaterialZoningRow {
                        material_name: row.get(0)?,
                        relative_to_stone: row.get(1)?,
                        version: row.get(2)?,
                        zoned_json: row.get(3)?,
                    })
                },
            )
            .optional()?;
        let pattern = conn.query_row(
            "SELECT material_name, version, pattern_json FROM material_pattern WHERE material_name = ?1",
            [name],
            |row| Ok(MaterialPatternRow {
                material_name: row.get(0)?,
                version: row.get(1)?,
                pattern_json: row.get(2)?,
            }),
        ).optional()?;
        Ok(Self { zoning, pattern })
    }

    /// Brings the side rows and `material`'s zones in line with the save. Returns the zones as
    /// stored when they scale with the stone.
    pub(super) fn update(
        &mut self,
        request: &SaveZones<'_>,
        material: &mut GemMaterial,
    ) -> Result<Option<ZonedAbsorption>> {
        let width = if request.stone_width_mm > 0.0 {
            f64::from(request.stone_width_mm)
        } else {
            f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM)
        };
        let mut stored = match self.zoning.as_ref() {
            Some(row) => {
                ensure!(
                    (1..=ZONING_FORMAT_VERSION).contains(&row.version),
                    "Unsupported color zones"
                );
                Some((decode_zoned(&row.zoned_json)?, row.relative_to_stone))
            }
            None => built_in_zoning(request.source).map(|zoning| (zoning, false)),
        };
        let relative = stored.as_ref().and_then(|(_, relative)| {
            request
                .relative_to_stone
                .filter(|requested| requested != relative)
        });
        if let Some((zoning, relative_now)) = &mut stored {
            let updated = request
                .bands
                .and_then(|bands| with_base_bands(zoning, bands));
            let bands_changed = updated.is_some();
            if let Some(updated) = updated {
                *zoning = updated;
            }
            let relative_changed = relative.is_some();
            if let Some(relative) = relative {
                *zoning = if relative {
                    make_relative(zoning, width)
                } else {
                    resolve_relative(zoning, width)
                }
                .context("The color zones cannot be converted at the current girdle width")?;
                *relative_now = relative;
            }
            if self.zoning.is_none() || bands_changed || relative_changed {
                let text = encode_zoned(zoning)?;
                if let Some(raw) = &self.zoning {
                    // Against the unchanged zones: the edit may change how many bands there are.
                    let original = encode_zoned(&decode_zoned(&raw.zoned_json)?)?;
                    ensure!(
                        super::validation::known_keys(&raw.zoned_json, &original),
                        "The stored color zones contain data this version cannot edit"
                    );
                }
                self.zoning = Some(MaterialZoningRow {
                    material_name: request.name.to_owned(),
                    relative_to_stone: *relative_now,
                    version: ZONING_FORMAT_VERSION,
                    zoned_json: text,
                });
            }
        }
        self.update_pattern(request, width)?;
        let mut unit = None;
        if let Some((zoning, relative)) = stored {
            let zoning = if relative {
                let scaled = resolve_relative(&zoning, width)
                    .context("The color zones cannot be scaled to the current girdle width")?;
                unit = Some(zoning);
                scaled
            } else {
                zoning
            };
            material.absorption = zoning.base.tensor.clone();
            material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
            material.zoning = Some(zoning);
            crate::gui::color_pattern::follow::reframe_material(material);
        }
        Ok(unit)
    }

    fn update_pattern(&mut self, request: &SaveZones<'_>, width: f64) -> Result<()> {
        let Some(row) = &mut self.pattern else {
            return Ok(());
        };
        ensure!(
            (1..=PATTERN_FORMAT_VERSION).contains(&row.version),
            "Unsupported color pattern"
        );
        let mut pattern = decode_pattern(&row.pattern_json)?;
        let recognized =
            super::validation::known_keys(&row.pattern_json, &encode_pattern(&pattern)?);
        let relative = request
            .relative_to_stone
            .filter(|value| *value != pattern.relative_to_stone);
        if let Some(relative) = relative {
            pattern = if relative {
                pattern.to_relative(width)
            } else {
                pattern.to_fixed_mm(width)
            }
            .context("The color pattern cannot be converted at the current girdle width")?;
        }
        let bands_changed = request
            .bands
            .is_some_and(|bands| set_pattern_base_bands(&mut pattern, bands));
        if relative.is_some() || bands_changed {
            ensure!(
                recognized,
                "The stored color pattern contains data this version cannot edit"
            );
            row.version = pattern.format_version();
            row.pattern_json = encode_pattern(&pattern)?;
        }
        Ok(())
    }

    /// Writes the zone row under `name`, or removes it. A material the cutter saves is the
    /// cutter's own: the mark that Use Color made it goes, so Use Color never replaces it.
    pub(super) fn write_zones(&self, conn: &Connection, name: &str) -> Result<()> {
        if let Some(row) = &self.zoning {
            conn.execute(
                "INSERT INTO material_zoning
                 (material_name, relative_to_stone, version, zoned_json, adopted)
                 VALUES (?1, ?2, ?3, ?4, 0) ON CONFLICT(material_name) DO UPDATE SET
                 material_name = excluded.material_name, relative_to_stone = excluded.relative_to_stone,
                 version = excluded.version, zoned_json = excluded.zoned_json, adopted = 0",
                params![name, row.relative_to_stone, row.version, row.zoned_json],
            )?;
        } else {
            conn.execute(
                "DELETE FROM material_zoning WHERE material_name = ?1",
                [name],
            )?;
        }
        Ok(())
    }

    pub(super) fn write_pattern(&self, conn: &Connection, name: &str) -> Result<()> {
        if let Some(row) = &self.pattern {
            conn.execute(
                "INSERT INTO material_pattern (material_name, version, pattern_json)
                 VALUES (?1, ?2, ?3) ON CONFLICT(material_name) DO UPDATE SET
                 material_name = excluded.material_name, version = excluded.version,
                 pattern_json = excluded.pattern_json",
                params![name, row.version, row.pattern_json],
            )?;
        } else {
            conn.execute(
                "DELETE FROM material_pattern WHERE material_name = ?1",
                [name],
            )?;
        }
        Ok(())
    }
}

/// The saved colors of `name`, as they are now. They are no part of a [`Revision`]: the dialog's
/// Color Variants section changes them at once, beside the draft.
pub(super) fn variant_rows(conn: &Connection, name: &str) -> Result<Vec<MaterialColorVariantRow>> {
    ColorVariantRows::new(conn).of_material(name)
}

/// Gives `name` copies of `rows` under new keys, in place of the colors it has.
pub(super) fn copy_variants(
    conn: &Connection,
    rows: &[MaterialColorVariantRow],
    name: &str,
) -> Result<()> {
    let table = ColorVariantRows::new(conn);
    table.delete_of_material(name)?;
    for row in rows {
        table.insert_as_is(&MaterialColorVariantRow {
            key: color_variant_store::fresh_key(),
            material_name: name.to_owned(),
            ..row.clone()
        })?;
    }
    Ok(())
}

/// What the open Material Editor was filled from.
#[derive(Default)]
pub(in crate::gui::optics) enum EditorSource {
    /// The blank form of a new material.
    #[default]
    Blank,
    /// The values of a built-in material, called so. Its color zones go into the copy.
    BuiltIn(String),
    /// A copy of the material the open design's file carries. The library holds none of it.
    Carried(Box<CarriedMaterial>),
    /// A saved material, as the dialog showed it.
    Saved(DraftRevision),
}

impl EditorSource {
    /// The revision of the saved material the dialog showed.
    pub(in crate::gui::optics) const fn saved(&self) -> Option<&DraftRevision> {
        match self {
            Self::Saved(draft) => Some(draft),
            Self::Blank | Self::BuiltIn(_) | Self::Carried(_) => None,
        }
    }

    /// [`Self::saved`], to write through.
    pub(in crate::gui::optics) const fn saved_mut(&mut self) -> Option<&mut DraftRevision> {
        match self {
            Self::Saved(draft) => Some(draft),
            Self::Blank | Self::BuiltIn(_) | Self::Carried(_) => None,
        }
    }

    /// The name of the saved or built-in material, empty for the others.
    pub(super) const fn material_name(&self) -> &str {
        match self {
            Self::Saved(draft) => draft.name.as_str(),
            Self::BuiltIn(name) => name.as_str(),
            Self::Blank | Self::Carried(_) => "",
        }
    }
}

/// The source after the template `name` was picked; `None`: it stays. "Custom" changes no value,
/// and a stored material keeps its zones whatever its numbers become.
pub(in crate::gui::optics) fn source_after_template(
    source: &EditorSource,
    name: &str,
) -> Option<EditorSource> {
    let replaced = name != "Custom" && !matches!(source, EditorSource::Saved(_));
    replaced.then(|| EditorSource::BuiltIn(name.to_owned()))
}

/// What the dialog is filled from when it opens on `name`; `saved` is the revision of the row,
/// if there is one.
pub(super) fn source_of(name: &str, saved: Option<DraftRevision>) -> EditorSource {
    if let Some(draft) = saved.filter(DraftRevision::has_material) {
        return EditorSource::Saved(draft);
    }
    built_in_material_by_exact_name(name.trim()).map_or(EditorSource::Blank, |material| {
        EditorSource::BuiltIn(material.name)
    })
}

/// Whether the dialog opens on the built-in's own numbers: it was named, or its zones go into
/// the copy.
pub(super) fn fills_from_built_in(source: &EditorSource, named: bool) -> bool {
    matches!(source, EditorSource::BuiltIn(name) if named || built_in_zoning(name).is_some())
}

/// What the dialog showed of a material: its row, its zones and its pattern.
#[derive(Clone, PartialEq)]
pub(super) struct Revision {
    pub(super) material: Option<Vec<Value>>,
    pub(super) side: SideRows,
}

impl Revision {
    pub(super) fn read(conn: &Connection, name: &str) -> Result<Self> {
        let material = conn.query_row(
            &format!("SELECT id, {MATERIAL_COLUMNS} FROM custom_gem_materials WHERE name = ?1 COLLATE NOCASE"),
            [name],
            |row| (0..row.as_ref().column_count()).map(|column| row.get::<_, Value>(column)).collect(),
        ).optional()?;
        let side = SideRows::read(conn, name)?;
        Ok(Self { material, side })
    }
}

pub(in crate::gui) struct DraftWitness {
    identity: Arc<VaultIdentity>,
    expected: Revision,
}

/// A guarded revision remains tied to the same database file even if the path is reused.
pub(in crate::gui) struct DraftRevision {
    pub(super) name: String,
    /// Boxed, so that [`EditorSource::Saved`] is not much larger than the other variants.
    writer: Box<VaultWriter>,
    expected: Revision,
}

impl DraftRevision {
    pub(in crate::gui) fn capture(db: &Database, name: &str) -> Result<Self> {
        let writer = Box::new(VaultWriter::bind(db)?);
        let expected = writer.read(db, |conn| {
            check_material_tables(conn)?;
            Revision::read(conn, name)
        })?;
        Ok(Self {
            name: name.to_owned(),
            writer,
            expected,
        })
    }

    pub(super) fn write<T>(
        &mut self,
        db: &Database,
        edit: impl FnOnce(&Connection, &Revision) -> Result<T>,
    ) -> Result<T> {
        let (result, revision) = self.writer.write(db, |conn| {
            check_material_tables(conn)?;
            let current = Revision::read(conn, &self.name)?;
            if current != self.expected {
                bail!(
                    "Material '{}' changed. Reopen the editor before editing it",
                    self.name
                );
            }
            let result = edit(conn, &current)?;
            Ok((result, Revision::read(conn, &self.name)?))
        })?;
        self.expected = revision;
        Ok(result)
    }

    pub(super) const fn has_material(&self) -> bool {
        self.expected.material.is_some()
    }

    /// The zones and the color pattern of the material as the draft holds it.
    pub(super) const fn side(&self) -> &SideRows {
        &self.expected.side
    }

    pub(super) fn identity(&self) -> Arc<VaultIdentity> {
        self.writer.identity()
    }

    pub(super) fn verify_target(
        &self,
        conn: &Connection,
        name: &str,
        identity: &VaultIdentity,
    ) -> Result<()> {
        ensure!(
            self.name.eq_ignore_ascii_case(name)
                && self.writer.identity().as_ref() == identity
                && Revision::read(conn, name)? == self.expected,
            "Material '{name}' changed. Review the name and try saving again"
        );
        Ok(())
    }

    pub(super) fn validate_current(&self, db: &Database) -> Result<()> {
        self.writer.read(db, |conn| {
            ensure!(
                Revision::read(conn, &self.name)? == self.expected,
                "Material '{}' changed. Reopen the editor before editing it",
                self.name
            );
            Ok(())
        })
    }

    /// A draft of its own on the revision `held` witnessed; refused when the material or the
    /// vault changed since.
    pub(in crate::gui) fn capture_like(
        db: &Database,
        name: &str,
        held: &DraftWitness,
    ) -> Result<Self> {
        let draft = Self::capture(db, name)?;
        ensure!(
            draft.writer.identity() == held.identity && draft.expected == held.expected,
            "Material '{name}' changed. Reopen the editor before editing it"
        );
        Ok(draft)
    }

    /// A second draft on this one's revision.
    #[cfg(test)]
    pub(super) fn duplicate_current(&self, db: &Database) -> Result<Self> {
        Self::capture_like(db, &self.name, &self.witness())
    }

    pub(in crate::gui) fn witness(&self) -> DraftWitness {
        DraftWitness {
            identity: self.writer.identity(),
            expected: self.expected.clone(),
        }
    }

    pub(super) fn accept_pattern_revision(
        &mut self,
        original: &DraftWitness,
        accepted: &Self,
    ) -> bool {
        if self.writer.identity() != original.identity || self.expected != original.expected {
            return false;
        }
        self.expected
            .material
            .clone_from(&accepted.expected.material);
        self.expected
            .side
            .zoning
            .clone_from(&accepted.expected.side.zoning);
        self.expected
            .side
            .pattern
            .clone_from(&accepted.expected.side.pattern);
        true
    }
}

pub(in crate::gui) fn write_saved_pattern(
    draft: &mut DraftRevision,
    db: &Database,
    pattern: MaterialPatternRow,
    zoning: Option<MaterialZoningRow>,
    bands_json: Option<&str>,
) -> Result<()> {
    let name = draft.name.clone();
    draft.write(db, |conn, expected| {
        ensure!(
            expected.material.is_some(),
            "The original material '{name}' is no longer saved"
        );
        conn.execute(
            "UPDATE custom_gem_materials SET absorption_r = 0, absorption_g = 0, absorption_b = 0,
             color_recipe_json = NULL, absorption_bands_json = ?2 WHERE name = ?1 COLLATE NOCASE",
            params![name, bands_json],
        )?;
        if let Some(row) = &expected.side.pattern {
            ensure!(
                super::validation::known_keys(
                    &row.pattern_json,
                    &encode_pattern(&decode_pattern(&row.pattern_json)?)?
                ),
                "The stored color pattern contains data this version cannot edit"
            );
        }
        if let Some(row) = &expected.side.zoning {
            ensure!(
                super::validation::known_keys(
                    &row.zoned_json,
                    &encode_zoned(&decode_zoned(&row.zoned_json)?)?
                ),
                "The stored color zones contain data this version cannot edit"
            );
        }
        let mut side = expected.side.clone();
        side.zoning = zoning;
        side.pattern = Some(pattern);
        side.write_pattern(conn, &name)?;
        side.write_zones(conn, &name)
    })
}

/// Removes the pattern and zones of the draft's material and leaves it the base zone's color.
/// Returns the band column it wrote, `None` when the stored one stays.
pub(in crate::gui) fn remove_saved_pattern(
    draft: &mut DraftRevision,
    db: &Database,
) -> Result<Option<String>> {
    let name = draft.name.clone();
    // Read before the guarded write, which refuses a material that changed since.
    let row = db.get_custom_material(&name)?;
    draft.write(db, |conn, expected| {
        ensure!(
            expected.material.is_some(),
            "The original material '{name}' is no longer saved"
        );
        let column = row.as_ref().and_then(|row| {
            column_without_zones(
                &library_material(row),
                expected
                    .side
                    .zoning
                    .as_ref()
                    .map(|zones| zones.zoned_json.as_str()),
            )
        });
        if let Some(column) = &column {
            conn.execute(
                "UPDATE custom_gem_materials SET absorption_r = 0, absorption_g = 0,
                 absorption_b = 0, color_recipe_json = NULL, absorption_bands_json = ?2
                 WHERE name = ?1 COLLATE NOCASE",
                params![name, column],
            )?;
        }
        conn.execute(
            "DELETE FROM material_pattern WHERE material_name = ?1",
            [&name],
        )?;
        conn.execute(
            "DELETE FROM material_zoning WHERE material_name = ?1",
            [&name],
        )?;
        Ok(column)
    })
}

pub(super) fn write_material(conn: &Connection, material: &CustomMaterialParams<'_>) -> Result<()> {
    let name = material.name;
    ensure!(
        material.refractive_index.is_finite() && material.refractive_index > 1.0,
        "The refractive index of '{name}' must be a finite number above 1"
    );
    ensure!(
        material.dispersion.is_finite() && material.dispersion >= 0.0,
        "The dispersion of '{name}' must be a finite number of at least zero"
    );
    let [red, green, blue] = material.absorption_rgb;
    ensure!(
        [
            Some(material.birefringence),
            Some(red),
            Some(green),
            Some(blue),
            material.biaxial_delta_beta_alpha,
            material.specific_gravity,
            material.c_axis_tilt_deg,
            material.c_axis_azimuth_deg,
            material.c_axis_second_azimuth_deg,
        ]
        .into_iter()
        .flatten()
        .all(f32::is_finite),
        "The material '{name}' contains a non-finite value"
    );
    let bindings = params![
        name,
        material.refractive_index,
        material.dispersion,
        material.birefringence,
        red,
        green,
        blue,
        material.crystal_system,
        material.optical_character,
        material.biaxial_delta_beta_alpha,
        material.per_axis_dispersion_json,
        material.specific_gravity,
        material.color_recipe_json,
        material.dispersion_model_json,
        material.absorption_bands_json,
        material.c_axis_tilt_deg,
        material.c_axis_azimuth_deg,
        material.c_axis_second_azimuth_deg,
        material.inclusion_families_json,
        material.structure_json,
        material.gem_data_json,
    ];
    conn.execute(
        &format!("INSERT INTO custom_gem_materials ({MATERIAL_COLUMNS})
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
            ON CONFLICT(name COLLATE NOCASE) DO UPDATE SET ({MATERIAL_COLUMNS}) =
            (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)"),
        bindings,
    )?;
    Ok(())
}
