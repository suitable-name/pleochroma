//! The browser's custom-material library as it is stored in `IndexedDB`: the record shape, its
//! key, the JSON encoding, the catalogue build and the reserved-name renames.
//!
//! It also describes the `pleochroma` database store table that an upgrade creates.
//!
//! The desktop keeps its custom materials in the vault (`custom_gem_materials`,
//! `material_pattern`, `material_zoning`). The browser keeps one JSON record per material in the
//! `custom_materials` object store, encoded by [`encode`] and read back by [`decode`]: the
//! material's [`LibraryMaterialRecord`], its Color Pattern and its color zones, and when it was
//! last written. The record's key is the lower-cased material name ([`store_key`]), so two
//! spellings of one name cannot coexist in the store.
//!
//! A stored name that collides with a built-in material's name or a combo sentinel label is
//! renamed once on load ([`with_renames`], the editor's `reserved_name_renames`), the
//! materials the library builds for the browser catalogue are [`catalogue_of`], and [`commit`]
//! holds what a write may replace and how the page's lists follow it. The `IndexedDB` calls
//! and the clock live in the app
//! (`apps/pleochroma-web/src/storage/custom_materials.rs`); everything here is pure and tested
//! natively.

use crate::{
    plan_heads::STORE_PLAN_HEADS,
    still_queue::record::{
        STORE_STILL_IDS, STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::{
    color_pattern::records::{PatternSaveRecords, install_zoning},
    material::{MaterialRename, custom_material_name_problem, reserved_name_renames},
    material_editor::LibraryMaterialRecord,
};
use serde::{Deserialize, Serialize};

pub mod commit;

/// The format version written into every stored record.
pub const STORED_CUSTOM_MATERIAL_VERSION: u32 = 1;

/// The schema version of the browser's `pleochroma` `IndexedDB` database.
///
/// Version 1 creates the `designs` store; 2 the design library's stores (`entries`, `files`,
/// `thumbs`, `side`, `meta`); 3 the `color_variants` store; 4 the `custom_materials` store;
/// 5 the `pattern_presets` store; 6 the `rough_plans` store; 7 the still queue's stores
/// (`still_jobs`, `still_scenes`, `still_maps`, `still_ids`); 8 the `plan_heads` store.
pub const DB_VERSION: u32 = 8;

/// The object stores the database gains at each schema version, in creation order.
const VERSIONED_STORES: [(u32, &str); 15] = [
    (1, "designs"),
    (2, "files"),
    (2, "thumbs"),
    (2, "entries"),
    (2, "side"),
    (2, "meta"),
    (3, "color_variants"),
    (4, "custom_materials"),
    (5, "pattern_presets"),
    (6, "rough_plans"),
    (7, STORE_STILL_JOBS),
    (7, STORE_STILL_SCENES),
    (7, STORE_STILL_MAPS),
    (7, STORE_STILL_IDS),
    (8, STORE_PLAN_HEADS),
];

/// One custom material as the browser's library stores it: the material's
/// [`LibraryMaterialRecord`], its Color Pattern and color zones, and when it was last written.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StoredCustomMaterial {
    /// [`STORED_CUSTOM_MATERIAL_VERSION`] at write time.
    pub version: u32,
    /// The material's library record.
    pub record: LibraryMaterialRecord,
    /// The Color Pattern as JSON text, or `None` when the material has none.
    #[serde(default)]
    pub pattern_json: Option<String>,
    /// The zoned absorption as JSON text (the desktop vault's `material_zoning.zoned_json`),
    /// or `None` when the material is not zoned.
    #[serde(default)]
    pub zoning_json: Option<String>,
    /// Whether the zone geometry scales with the stone's width rather than being fixed in
    /// millimetres.
    #[serde(default)]
    pub zoning_relative: bool,
    /// When the record was last written, milliseconds since the Unix epoch (`Date.now()`).
    pub updated_ms: f64,
}

/// The store key of a custom material called `name`: the name in ASCII lower case, the
/// comparison every material-name lookup uses, so two spellings of one name cannot coexist.
#[must_use]
pub fn store_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

/// The object stores an upgrade of the `pleochroma` database from `old_version` to
/// [`DB_VERSION`] creates, in creation order.
///
/// A fresh database opens at version 0 and so gets every store; an upgrade from any older
/// version gets the store of each later version, so the still queue's stores are created
/// from every version before [`DB_VERSION`].
#[must_use]
pub fn stores_for_upgrade(old_version: u32) -> Vec<&'static str> {
    VERSIONED_STORES
        .iter()
        .filter(|(version, _)| *version > old_version)
        .map(|(_, name)| *name)
        .collect()
}

/// The JSON text of `stored`.
///
/// The derived serialization of these plain fields writes every field (a non-finite number as
/// `null`) and cannot fail; an empty text, should it ever occur, is refused by [`decode`].
#[must_use]
pub fn encode(stored: &StoredCustomMaterial) -> String {
    serde_json::to_string(stored).unwrap_or_default()
}

/// The record `text` holds.
///
/// # Errors
///
/// The text is not a stored custom material, or its version is newer than
/// [`STORED_CUSTOM_MATERIAL_VERSION`]: the caller leaves that record in the store unread.
pub fn decode(text: &str) -> Result<StoredCustomMaterial, String> {
    let stored: StoredCustomMaterial = serde_json::from_str(text)
        .map_err(|error| format!("The custom material record could not be read: {error}"))?;
    if stored.version > STORED_CUSTOM_MATERIAL_VERSION {
        return Err(
            "This custom material was saved by a newer version and is not loaded.".to_string(),
        );
    }
    Ok(stored)
}

/// The browser catalogue materials the stored library builds, and one sentence per record that
/// could not be built.
///
/// Each material is built with `record.as_library().gem_material()`. A record whose name is
/// refused by `custom_material_name_problem` or whose material does not pass
/// `GemMaterial::validate` builds no material and becomes the sentence
/// `The custom material '<name>' could not be loaded: <error>`. A record with stored color
/// zones (`zoning_json`) has them installed at the default stone width ([`install_zoning`]),
/// as the desktop's list load does; zones that cannot be used leave the material in its base
/// color and add the sentence
/// `The zones of '<name>' could not be used; it renders in its base color. (<error>)`.
/// Stored per-axis curves in the wrong order add `LibraryMaterial::unused_curves_sentence`.
#[must_use]
pub fn catalogue_of(stored: &[StoredCustomMaterial]) -> (Vec<GemMaterial>, Vec<String>) {
    let mut materials = Vec::new();
    let mut problems = Vec::new();
    for item in stored {
        match build_catalogue_material(item) {
            Ok(mut material) => {
                if let Some(zoning_json) = &item.zoning_json {
                    let default_width =
                        f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM);
                    if let Err(error) = install_zoning(
                        &mut material,
                        zoning_json,
                        item.zoning_relative,
                        default_width,
                    ) {
                        problems.push(format!(
                            "The zones of '{}' could not be used; it renders in its base color. ({error})",
                            item.record.name
                        ));
                    }
                }
                materials.push(material);
                problems.extend(item.record.as_library().unused_curves_sentence());
            }
            Err(error) => problems.push(format!(
                "The custom material '{}' could not be loaded: {error}",
                item.record.name
            )),
        }
    }
    (materials, problems)
}

/// The catalogue material `stored` describes.
fn build_catalogue_material(stored: &StoredCustomMaterial) -> Result<GemMaterial, String> {
    if let Some(problem) = custom_material_name_problem(&stored.record.name) {
        return Err(problem);
    }
    let material = stored.record.as_library().gem_material();
    material.validate().map_err(|problem| problem.to_string())?;
    Ok(material)
}

/// The stored library with its reserved names renamed, and the renames made.
///
/// The renames are the editor's `reserved_name_renames` over the stored names; each renamed
/// record's name is set to its new name. A record whose name is free stays as it is, in place.
/// `unavailable` are the names of stored records this build cannot read: no rename takes one.
#[must_use]
pub fn with_renames(
    stored: Vec<StoredCustomMaterial>,
    unavailable: &[String],
) -> (Vec<StoredCustomMaterial>, Vec<MaterialRename>) {
    let mut names: Vec<String> = stored.iter().map(|item| item.record.name.clone()).collect();
    names.extend_from_slice(unavailable);
    let mut renames = reserved_name_renames(&names);
    let mut records = Vec::with_capacity(stored.len());
    let mut next_rename = 0;
    for mut item in stored {
        if let Some(rename) = renames
            .get(next_rename)
            .filter(|rename| rename.old == item.record.name)
        {
            item.record.name.clone_from(&rename.new);
            next_rename += 1;
        }
        records.push(item);
    }
    // Renames past the readable records belong to unreadable ones, which stay as they are.
    renames.truncate(next_rename);
    (records, renames)
}

/// `stored` with `records` stored as its Color Pattern and color zones.
///
/// The material record becomes `records.record` (the base zone's band rows in the band column,
/// so a build that knows no zones shows the base color), `pattern_json` the stored pattern
/// text, and `zoning_json` and `zoning_relative` the stored zones (`None` and `false` for a
/// pattern that stores no zoning row). `updated_ms` stays as `stored` had it; the caller
/// stamps the record when it writes it.
#[must_use]
pub fn stored_with_pattern(
    stored: &StoredCustomMaterial,
    records: PatternSaveRecords,
) -> StoredCustomMaterial {
    let (zoning_json, zoning_relative) = match records.zoning {
        Some((json, relative, _version)) => (Some(json), relative),
        None => (None, false),
    };
    StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record: records.record,
        pattern_json: Some(records.pattern_json),
        zoning_json,
        zoning_relative,
        updated_ms: stored.updated_ms,
    }
}

/// `stored` with its Color Pattern and color zones cleared: the material shows the base zone's
/// color again, per ray where that zone has more than one
/// ([`column_without_zones`](pleochroma_editor::color_pattern::records::column_without_zones)).
#[must_use]
pub fn stored_without_pattern(stored: &StoredCustomMaterial) -> StoredCustomMaterial {
    let column = pleochroma_editor::color_pattern::records::column_without_zones(
        &stored.record.as_library(),
        stored.zoning_json.as_deref(),
    );
    let mut record = stored.record.clone();
    if column.is_some() {
        record.absorption_bands_json = column;
        record.color_recipe_json = None;
        record.absorption_rgb = [0.0; 3];
    }
    StoredCustomMaterial {
        record,
        pattern_json: None,
        zoning_json: None,
        zoning_relative: false,
        ..stored.clone()
    }
}

/// Whether the Color Pattern section offers the "Zone Geometry Relative to Stone Size"
/// checkbox for `stored`, which a save then reads.
///
/// The rule is [`pleochroma_editor::color_pattern::section::shows_relative_to_stone`].
#[must_use]
pub const fn shows_relative_to_stone(stored: &StoredCustomMaterial) -> bool {
    pleochroma_editor::color_pattern::section::shows_relative_to_stone(
        stored.pattern_json.is_some(),
        stored.zoning_json.is_some(),
    )
}

#[cfg(test)]
mod tests {
    mod upgrades;

    use super::{
        commit::{register_stored, stored_for_save},
        *,
    };
    use pleochroma_editor::material_editor::ResolvedSave;

    /// The page's lists after the save `resolved` over what `records` holds of its name.
    fn save(
        catalogue: &mut Vec<GemMaterial>,
        records: &mut Vec<StoredCustomMaterial>,
        resolved: ResolvedSave,
        zoning_relative: Option<bool>,
    ) {
        let name = resolved.record.name.clone();
        let kept = records
            .iter()
            .find(|stored| stored.record.name.eq_ignore_ascii_case(&name));
        let stored = stored_for_save(resolved.record, kept, zoning_relative);
        let _ = register_stored(catalogue, records, &name, Some(&stored));
    }

    /// A record with every kind of field set, so a round trip covers the whole shape.
    fn sample_record(name: &str) -> LibraryMaterialRecord {
        LibraryMaterialRecord {
            name: name.to_string(),
            refractive_index: 1.76,
            dispersion: 0.014,
            birefringence: 0.009,
            absorption_rgb: [0.1, 0.2, 0.3],
            specific_gravity: Some(3.7),
            crystal_system: Some("Trigonal".to_string()),
            c_axis_tilt_deg: Some(12.0),
            c_axis_azimuth_deg: Some(45.0),
            ..LibraryMaterialRecord::default()
        }
    }

    fn sample_stored(name: &str) -> StoredCustomMaterial {
        StoredCustomMaterial {
            version: STORED_CUSTOM_MATERIAL_VERSION,
            record: sample_record(name),
            pattern_json: None,
            zoning_json: None,
            zoning_relative: false,
            updated_ms: 1_234.5,
        }
    }

    /// A stored material keeps every field through the JSON and builds the catalogue material
    /// its record describes, with its stored zones installed.
    #[test]
    fn a_stored_material_round_trips_and_builds_the_same_material() {
        use pleochroma::optics::{
            absorption::{AbsorptionBand, AbsorptionTensor},
            materials::AbsorptionUnit,
            zoning::{ZoneAbsorption, ZonedAbsorption},
        };
        let zoning =
            ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
                AbsorptionBand::new(500.0, 40.0, 0.2),
            ])));
        let zoning_json = pleochroma_cut_core::rough_plan::zoned_plan::encode_zoned(&zoning)
            .expect("the zones encode");
        let zoning = pleochroma_cut_core::rough_plan::zoned_plan::decode_zoned(&zoning_json)
            .expect("the zones decode");
        let stored = StoredCustomMaterial {
            pattern_json: Some(r#"{"version":1}"#.to_string()),
            zoning_json: Some(zoning_json),
            zoning_relative: false,
            ..sample_stored("My Garnet")
        };
        let text = encode(&stored);
        let decoded = decode(&text).expect("a stored record decodes");
        assert_eq!(decoded, stored);
        let mut expected = stored.record.as_library().gem_material();
        expected.absorption = zoning.base.tensor.clone();
        expected.absorption_unit = AbsorptionUnit::PerMm;
        expected.zoning = Some(zoning);
        let (materials, problems) = catalogue_of(&[stored]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(materials, vec![expected]);
    }

    /// A record written by a newer build is refused, and the sentence says so.
    #[test]
    fn a_newer_record_is_refused_with_a_sentence() {
        let mut stored = sample_stored("Future Material");
        stored.version = STORED_CUSTOM_MATERIAL_VERSION + 1;
        let text = encode(&stored);
        assert_eq!(
            decode(&text),
            Err("This custom material was saved by a newer version and is not loaded.".to_string())
        );
    }

    /// A stored material named after a built-in is renamed once on load and builds under the
    /// new name.
    #[test]
    fn a_stored_built_in_name_is_renamed_on_load() {
        let stored = vec![sample_stored("Quartz")];
        let (records, renames) = with_renames(stored, &[]);
        assert_eq!(
            renames,
            vec![MaterialRename {
                old: "Quartz".to_string(),
                new: "Quartz 2".to_string(),
            }]
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].record.name, "Quartz 2");
        let (materials, problems) = catalogue_of(&records);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(materials.len(), 1);
        assert_eq!(materials[0].name, "Quartz 2");
    }

    /// Two spellings of one material name share one store key.
    #[test]
    fn a_store_key_ignores_ascii_letter_case() {
        assert_eq!(store_key("My Garnet"), "my garnet");
        assert_eq!(store_key("MY GARNET"), store_key("my garnet"));
    }

    /// A record that cannot be loaded builds no material and becomes one sentence naming it.
    #[test]
    fn a_record_that_cannot_be_loaded_becomes_a_sentence() {
        let (materials, problems) = catalogue_of(&[sample_stored("")]);
        assert_eq!(materials.len(), 0);
        assert_eq!(
            problems,
            vec![
                "The custom material '' could not be loaded: A material name is required."
                    .to_string()
            ]
        );
    }

    /// A record whose per-axis curves lie in the wrong order builds its material and says that
    /// the curves are not used.
    #[test]
    fn unused_curves_become_a_sentence() {
        let mut stored = sample_stored("Crossed");
        // The record is uniaxial positive: a curve far below its main curve is out of order.
        stored.record.per_axis_dispersion_json =
            Some(r#"{"e":{"kind":"cauchy","a":1.5,"b":0.004,"c":0.0}}"#.to_string());
        let (materials, problems) = catalogue_of(&[stored]);
        assert_eq!(materials.len(), 1);
        assert_eq!(
            problems,
            vec![
                "The per-axis curves of 'Crossed' are not used. At 380 nm the ordinary-ray \
                 index is not below the extraordinary-ray index."
                    .to_string()
            ]
        );
    }

    /// The custom-material store is created by every upgrade from an older schema version.
    #[test]
    fn the_custom_material_store_is_created_on_upgrade() {
        assert!(stores_for_upgrade(3).contains(&"custom_materials"));
        for old_version in 0..4 {
            assert!(
                stores_for_upgrade(old_version).contains(&"custom_materials"),
                "an upgrade from version {old_version} creates the store"
            );
        }
        assert_eq!(stores_for_upgrade(DB_VERSION).len(), 0);
        assert_eq!(stores_for_upgrade(0).first(), Some(&"designs"));
    }

    /// The rough-plans store is created by every upgrade from a version before it existed,
    /// and an upgrade from the pattern-presets version creates only that store.
    #[test]
    fn the_rough_plans_store_is_created_on_upgrade() {
        assert_eq!(
            stores_for_upgrade(5),
            vec![
                "rough_plans",
                "still_jobs",
                "still_scenes",
                "still_maps",
                "still_ids",
                "plan_heads"
            ],
            "the upgrade from the pattern-presets version creates the later stores"
        );
        for old_version in 0..6 {
            assert!(
                stores_for_upgrade(old_version).contains(&"rough_plans"),
                "an upgrade from version {old_version} creates the store"
            );
        }
        assert_eq!(stores_for_upgrade(DB_VERSION).len(), 0);
        assert_eq!(stores_for_upgrade(0).first(), Some(&"designs"));
    }

    /// A resolved save reaches the catalogue and the library, and a second save under the
    /// same name in other letter case replaces both entries, never duplicates them, and keeps
    /// the stored Color Pattern the save did not carry.
    #[test]
    fn a_saved_material_reaches_the_catalogue_and_the_library() {
        let mut form = pleochroma_editor::material_editor::prefill(None).form;
        form.name = "My Garnet".to_string();
        form.refractive_index = 1.76;
        let first = pleochroma_editor::material_editor::resolve_material_save(&form, None)
            .expect("the new material saves");
        let first_material = first.material.clone();
        let mut catalogue = Vec::new();
        let mut records = Vec::new();
        save(&mut catalogue, &mut records, first, None);
        assert_eq!(records.len(), 1, "the library holds the saved material");
        assert_eq!(records[0].record.name, "My Garnet");
        assert_eq!(records[0].version, STORED_CUSTOM_MATERIAL_VERSION);
        assert_eq!(catalogue.len(), 1, "the catalogue holds the saved material");
        assert_eq!(catalogue[0], first_material);
        assert_eq!(catalogue[0].name, "My Garnet");

        let pattern = Some(r#"{"version":1}"#.to_string());
        records[0].pattern_json.clone_from(&pattern);
        let mut same_name = form;
        same_name.name = "MY GARNET".to_string();
        same_name.refractive_index = 1.82;
        let second = pleochroma_editor::material_editor::resolve_material_save(&same_name, None)
            .expect("the second save resolves");
        let second_material = second.material.clone();
        save(&mut catalogue, &mut records, second, None);
        assert_eq!(
            records.len(),
            1,
            "the other case replaces the record, never duplicates it"
        );
        assert_eq!(records[0].record.name, "MY GARNET");
        assert_eq!(records[0].pattern_json, pattern);
        assert_eq!(
            catalogue.len(),
            1,
            "the other case replaces the catalogue material"
        );
        assert_eq!(catalogue[0], second_material);
        assert_ne!(catalogue[0], first_material);
    }

    /// A stored material with color zones builds a zoned catalogue material, the zones installed
    /// at the default stone width.
    #[test]
    fn a_stored_material_with_zones_builds_a_zoned_catalogue_material() {
        use pleochroma::optics::materials::AbsorptionUnit;
        use pleochroma_cut_core::{
            material::pattern::{PatternAxis, TemplateId, template},
            rough_plan::zoned_plan::encode_zoned,
        };

        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
        }
        let zoned = pattern.to_zoned().expect("zones").expect("zoned");
        let stored = StoredCustomMaterial {
            zoning_json: Some(encode_zoned(&zoned).expect("encodes")),
            zoning_relative: true,
            ..sample_stored("Zoned Garnet")
        };
        let (materials, problems) = catalogue_of(&[stored]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(materials.len(), 1);
        let expected = pleochroma_cut_core::rough_plan::zoned_plan::resolve_relative(
            &zoned,
            f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM),
        )
        .expect("scales to the default width");
        assert_eq!(materials[0].zoning, Some(expected));
        assert_eq!(materials[0].absorption_unit, AbsorptionUnit::PerMm);
    }

    /// Zones that cannot be used leave the material in its base color and say so.
    #[test]
    fn a_damaged_zoning_row_keeps_the_material_unzoned_and_reports_it() {
        let stored = StoredCustomMaterial {
            zoning_json: Some("not zones".to_string()),
            ..sample_stored("Damaged Zones")
        };
        let (materials, problems) = catalogue_of(&[stored]);
        assert_eq!(materials.len(), 1);
        assert!(materials[0].zoning.is_none());
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].starts_with(
                "The zones of 'Damaged Zones' could not be used; it renders in its base color. ("
            ),
            "{}",
            problems[0]
        );
    }

    #[test]
    fn relative_zones_that_do_not_fit_are_reported_as_unusable() {
        use pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM;
        use pleochroma_cut_core::rough_plan::zoned_plan::{encode_zoned, resolve_relative};

        let mut zones = solved_watermelon().to_zoned().expect("zones").expect("zoned");
        zones.boundary_softness_mm = 200.0;
        let width = f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM);
        let mut stored = sample_stored("Oversoft Zones");
        let base = stored.record.as_library().gem_material();
        stored.zoning_json = Some(encode_zoned(&zones).expect("valid as stored"));
        stored.zoning_relative = true;
        assert!(resolve_relative(&zones, width).is_none());
        let (materials, problems) = catalogue_of(&[stored]);
        assert_eq!(materials, [base]);
        assert_eq!(
            problems,
            [format!(
                "The zones of 'Oversoft Zones' could not be used; it renders in its base color. (The zones of 'Oversoft Zones' cannot be scaled to a stone {width} mm wide)"
            )],
        );
    }

    /// A Watermelon pattern with every color solved.
    fn solved_watermelon() -> pleochroma_cut_core::material::pattern::ColorPattern {
        use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
        }
        pattern
    }

    /// A saved pattern lands in the material's library record: the pattern text, the zones as
    /// stored, and a catalogue material that carries the zones.
    #[test]
    fn a_saved_pattern_lands_in_the_material_record() {
        use pleochroma::optics::materials::AbsorptionUnit;
        use pleochroma_cut_core::material::pattern::decode_pattern;
        use pleochroma_editor::color_pattern::records::pattern_save_records;

        let pattern = solved_watermelon();
        let base = sample_stored("Zoned Garnet");
        let records = pattern_save_records(&base.record, &pattern, 7.0).expect("the pattern saves");
        let (expected_zoning, expected_relative) = records
            .zoning
            .clone()
            .map(|(json, relative, _version)| (json, relative))
            .expect("a Watermelon pattern stores zones");
        let stored = stored_with_pattern(&base, records);
        assert_eq!(stored.version, STORED_CUSTOM_MATERIAL_VERSION);
        assert_eq!(stored.record.name, "Zoned Garnet");
        let pattern_json = stored
            .pattern_json
            .as_deref()
            .expect("the pattern text is set");
        assert_eq!(decode_pattern(pattern_json).expect("decodes"), pattern);
        assert_eq!(
            stored.zoning_json.as_deref(),
            Some(expected_zoning.as_str())
        );
        assert_eq!(stored.zoning_relative, expected_relative);
        assert!(
            !shows_relative_to_stone(&stored),
            "a stored pattern keeps its own size setting"
        );
        let (materials, problems) = catalogue_of(&[stored]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(materials.len(), 1);
        assert!(
            materials[0].zoning.is_some(),
            "the catalogue material carries the pattern's zones"
        );
        assert_eq!(materials[0].absorption_unit, AbsorptionUnit::PerMm);
    }

    /// Removing the pattern keeps the material record's base color and drops the zones, so the
    /// catalogue material is unzoned and still colored by the base rows.
    #[test]
    fn removing_the_pattern_keeps_the_base_color() {
        use pleochroma_editor::color_pattern::records::pattern_save_records;

        let pattern = solved_watermelon();
        let base = sample_stored("Zoned Garnet");
        let records = pattern_save_records(&base.record, &pattern, 7.0).expect("the pattern saves");
        let saved = stored_with_pattern(&base, records);
        let cleared = stored_without_pattern(&saved);
        assert_eq!(cleared.pattern_json, None);
        assert_eq!(cleared.zoning_json, None);
        assert!(!cleared.zoning_relative);
        assert_eq!(
            cleared.record, saved.record,
            "the record keeps the base color"
        );
        assert!(cleared.record.absorption_bands_json.is_some());
        let (materials, problems) = catalogue_of(&[cleared]);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(materials.len(), 1);
        assert!(materials[0].zoning.is_none(), "the zones are gone");
        assert!(!materials[0].absorption.is_pleochroic);
        assert!(
            !materials[0].absorption.o_ray.is_empty(),
            "the base color stays"
        );
    }

    /// Stored zones without a stored pattern offer the relative checkbox; a stored pattern
    /// keeps its own size setting in the Color Pattern window.
    #[test]
    fn the_relative_checkbox_is_offered_only_for_zones_without_a_pattern() {
        let plain = sample_stored("Plain");
        assert!(!shows_relative_to_stone(&plain));
        let zoned = StoredCustomMaterial {
            zoning_json: Some("zones".to_string()),
            ..sample_stored("Zoned")
        };
        assert!(shows_relative_to_stone(&zoned));
        let patterned = StoredCustomMaterial {
            pattern_json: Some("pattern".to_string()),
            ..zoned
        };
        assert!(!shows_relative_to_stone(&patterned));
    }

    /// Saving a zoned material again keeps its stored zones on the catalogue material: the
    /// save carries the base color, and the zones are installed at the default stone width.
    #[test]
    fn saving_a_zoned_material_keeps_its_stored_zones_in_the_catalogue() {
        use pleochroma_editor::color_pattern::records::pattern_save_records;

        let pattern = solved_watermelon();
        let base = sample_stored("Zoned Garnet");
        let records = pattern_save_records(&base.record, &pattern, 7.0).expect("the pattern saves");
        let zoned = stored_with_pattern(&base, records);
        let expected = catalogue_of(std::slice::from_ref(&zoned)).0.remove(0);
        let mut form = pleochroma_editor::material_editor::prefill(Some(&zoned.record)).form;
        form.name = "Zoned Garnet".to_string();
        let resolved =
            pleochroma_editor::material_editor::resolve_material_save(&form, Some(&zoned.record))
                .expect("the saved material resolves");
        let mut catalogue = Vec::new();
        let mut records = vec![zoned];
        save(&mut catalogue, &mut records, resolved, None);
        assert!(
            catalogue[0].zoning.is_some(),
            "the zones stay on the catalogue material"
        );
        assert_eq!(catalogue[0].zoning, expected.zoning);
        assert_eq!(catalogue[0].absorption, expected.absorption);
    }

    /// Toggling the relative checkbox and saving installs the kept zones on the catalogue
    /// material with the new setting: the catalogue material has the zones `catalogue_of`
    /// builds from the updated record, not those of the old setting.
    #[test]
    fn changing_the_relative_checkbox_is_used_by_the_next_save() {
        use pleochroma_editor::color_pattern::records::pattern_save_records;

        let mut pattern = solved_watermelon();
        pattern.relative_to_stone = false;
        let base = sample_stored("Zoned Garnet");
        let saved = pattern_save_records(&base.record, &pattern, 7.0).expect("the pattern saves");
        let mut existing = stored_with_pattern(&base, saved);
        existing.pattern_json = None;
        assert!(shows_relative_to_stone(&existing));
        assert!(!existing.zoning_relative);
        let old = catalogue_of(std::slice::from_ref(&existing)).0.remove(0);
        let mut form = pleochroma_editor::material_editor::prefill(Some(&existing.record)).form;
        form.name = "Zoned Garnet".to_string();
        let resolved = pleochroma_editor::material_editor::resolve_material_save(
            &form,
            Some(&existing.record),
        )
        .expect("the saved material resolves");
        let mut catalogue = Vec::new();
        let mut records = vec![existing];
        save(&mut catalogue, &mut records, resolved, Some(true));
        assert!(
            records[0].zoning_relative,
            "the save stores the new setting"
        );
        let expected = catalogue_of(&records).0.remove(0);
        assert_eq!(catalogue[0].zoning, expected.zoning);
        assert_eq!(catalogue[0].absorption, expected.absorption);
        assert_ne!(
            catalogue[0].zoning, old.zoning,
            "the zones are scaled with the new setting, not the old one"
        );
    }
}
