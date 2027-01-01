//! Catalogue records and assertions shared by the preview and tilt batch tests.
//!
//! They cover the design-file-first geometry rule (`super::record_planes_with_frosting_for_batch`)
//! and the material and size a design file records (`super::catalogue_material`).

use crate::gui::library::local::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem};
use pleochroma::geometry::{GpuFacetPlane, cuts::FacetSpec};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    material::MaterialSelection,
    native::{CustomMaterialSnapshot, DesignExtras, design_to_string},
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        angle::AngleSetting,
        detail::FacetingDiagramDetail,
        entry::{FacetingDiagramEntry, FullDiagramRecord},
        file::AttachedFile,
        tilt_curves::{
            AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS,
            TiltPerformanceCurves,
        },
    },
};

/// Curves whose every sample is `value`.
#[must_use]
pub const fn flat_curves(value: f32) -> TiltPerformanceCurves {
    let samples = [value; TILT_CURVE_POINTS_PER_AXIS];
    TiltPerformanceCurves {
        axes: [AxisTiltCurves {
            brilliance_pct: samples,
            extinction_pct: samples,
            windowing_pct: samples,
        }; TILT_CURVE_AXIS_COUNT],
    }
}

/// The entry id every record here carries.
pub const ENTRY_ID: i64 = 7;

/// A one-tier `.asc` whose pavilion mast (`0.64991234`) the angle table below
/// cannot know.
pub const ASC_TEXT: &str =
    "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.000000 0.64991234 92 n 1 84\n";

/// [`ASC_TEXT`]'s one recorded mast.
pub const ASC_MAST: f32 = 0.649_912_34;

/// A record with the synthetic design's angle table and no attachment -- a
/// scraped catalogue detail with no design file.
pub fn angle_table_record() -> FullDiagramRecord {
    let angle_settings = SYNTHETIC_GEM_TIERS
        .iter()
        .zip(0..)
        .map(
            |(&(name, angle, _mast, indices), order_index)| AngleSetting {
                order_index,
                facet: name.to_string(),
                angle: format!("{}", angle.abs()),
                index: indices
                    .iter()
                    .map(|i| format!("{i:02}"))
                    .collect::<Vec<_>>()
                    .join("-"),
                notes: String::new(),
                ..Default::default()
            },
        )
        .collect();
    FullDiagramRecord {
        entry_id: ENTRY_ID,
        title: "Synthetic".to_string(),
        url: "local://synthetic.asc".to_string(),
        design_id: None,
        page_url: String::new(),
        diagram_image_name: None,
        diagram_image_data: None,
        competition_diagram: None,
        lw_ratio: None,
        refractive_index: Some("1.54".to_string()),
        index_gear: Some("96".to_string()),
        volume: None,
        facets_count: None,
        shape: None,
        designer_info: None,
        hw_ratio: None,
        tw_ratio: None,
        uw_ratio: None,
        pw_ratio: None,
        cw_ratio: None,
        symmetry_order: None,
        mirror_symmetry: None,
        designer: None,
        source_citation: None,
        pdf_file: None,
        gem_file: None,
        shape_category: None,
        angle_settings,
        attached_files: Vec::new(),
        frosting: Vec::new(),
        hand_edits: pleochroma_vault::model::FieldSet::EMPTY,
        file_fields: pleochroma_vault::model::FieldSet::EMPTY,
    }
}

/// [`angle_table_record`] plus one attachment.
pub fn record_with(name: &str, content: Vec<u8>) -> FullDiagramRecord {
    let mut full = angle_table_record();
    full.attached_files.push(AttachedFile {
        name: name.to_string(),
        url: String::new(),
        content,
    });
    full
}

/// [`angle_table_record`] plus the synthetic design as its only design file, a
/// `.gem`.
pub fn gem_record() -> FullDiagramRecord {
    record_with(
        "Synthetic.GEM",
        encode_gem(SYNTHETIC_GEM_TIERS, 96, "Synthetic"),
    )
}

/// The text of a native design file for a standard round brilliant in `material` at
/// `girdle_diameter_mm`, carrying `snapshot` as its custom-material snapshot.
pub fn design_file_text(
    material: MaterialSelection,
    girdle_diameter_mm: Option<f64>,
    snapshot: Option<&CustomMaterialSnapshot>,
) -> String {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = material;
    design.girdle_diameter_mm = girdle_diameter_mm;
    design_to_string(
        &design,
        None,
        &DesignExtras {
            custom_material: snapshot,
            ..DesignExtras::default()
        },
    )
    .expect("the design serializes")
}

/// The angle-table rows a library import writes for `design`'s concave tiers
/// (`apply_concave_rows`): the facet cells and the tool's two texts.
pub fn concave_rows(design: &Design) -> Vec<AngleSetting> {
    design
        .concave_tiers
        .iter()
        .map(|tier| AngleSetting {
            facet: tier.name.clone(),
            angle: format!("{}\u{b0}", tier.angle_deg),
            index: tier
                .indices
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            notes: tier.instructions.clone(),
            tool: Some(tier.tool.code().to_owned()),
            tool_line: Some(tier.second_line_fields().join("  ")),
            ..Default::default()
        })
        .collect()
}

/// Stores a catalogue entry in `db` whose only attachment is `content` named `name`, and
/// returns its entry id -- a design the batch engines can resolve by id.
pub fn store_design_file(db: &Database, name: &str, content: Vec<u8>) -> i64 {
    store_titled_design_file(db, "Stored Design", name, content)
}

/// [`store_design_file`] under `title`, for a test that tells its designs apart by it.
pub fn store_titled_design_file(db: &Database, title: &str, name: &str, content: Vec<u8>) -> i64 {
    store_file_with_index(db, title, name, content, Some("1.54"))
}

pub fn store_design_with_index(
    db: &Database,
    name: &str,
    selection: MaterialSelection,
    index: Option<&str>,
) -> i64 {
    let filename = format!("{name}.psdd");
    let text = design_file_text(selection, Some(9.0), None);
    store_file_with_index(db, name, &filename, text.into_bytes(), index)
}

fn store_file_with_index(
    db: &Database,
    title: &str,
    name: &str,
    content: Vec<u8>,
    index: Option<&str>,
) -> i64 {
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{name}"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    db.save_diagram_detail(
        &FacetingDiagramDetail {
            refractive_index: index.map(str::to_owned),
            attached_files: vec![AttachedFile {
                name: name.to_string(),
                url: String::new(),
                content,
            }],
            ..FacetingDiagramDetail::default()
        },
        entry_id,
    )
    .expect("the detail saves");
    entry_id
}

/// The planes the angle table alone builds for `full` -- the batches' geometry
/// before design files were read.
pub fn angle_table_planes(full: &FullDiagramRecord) -> Vec<GpuFacetPlane> {
    let facet_specs: Vec<FacetSpec> = full
        .angle_settings
        .iter()
        .map(|a| FacetSpec {
            facet: a.facet.clone(),
            angle: a.angle.clone(),
            index: a.index.clone(),
            notes: a.notes.clone(),
        })
        .collect();
    crate::gui::library::detail::reconstruct_planes(
        full.shape.as_deref(),
        full.index_gear.as_deref(),
        &facet_specs,
    )
}

/// Whether some plane lies at distance `mast` from the origin.
pub fn has_plane_at(planes: &[GpuFacetPlane], mast: f64) -> bool {
    planes.iter().any(|p| (f64::from(p.d) + mast).abs() < 1e-4)
}

/// Asserts `planes` are the synthetic `.gem`'s real geometry: every plane keeps
/// the origin strictly inside (no zero-mast placeholder) and every tier's
/// recorded mast is present.
pub fn assert_gem_geometry(planes: &[GpuFacetPlane]) {
    assert!(!planes.is_empty(), "the .gem must yield planes");
    assert!(
        planes.iter().all(|p| p.d < -1e-6),
        "every plane must have a non-zero mast"
    );
    for &(name, _angle, mast, _indices) in SYNTHETIC_GEM_TIERS {
        assert!(
            has_plane_at(planes, mast),
            "tier {name}'s mast {mast} must be among the planes"
        );
    }
}

/// The color recipe of a physics ruby, whose color data has an emitter, as a custom material
/// stores it.
pub fn glow_ruby_recipe() -> String {
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    use pleochroma_cut_core::material::ColorMode;
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("the recipe serializes")
}

/// Saves the custom material "Glow Ruby" with `color_recipe_json`, replacing one saved before.
pub fn save_glow_ruby(db: &Database, color_recipe_json: Option<&str>) {
    db.save_custom_material(&pleochroma_vault::db::sqlite::CustomMaterialParams {
        name: "Glow Ruby",
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [0.1, 1.2, 0.9],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("the material saves");
}

/// Saves the physics ruby and one design cut in it that states a body color of its own, and
/// returns the design's entry id.
pub fn store_recolored_glowing_design(db: &Database) -> i64 {
    save_glow_ruby(db, Some(&glow_ruby_recipe()));
    let selection = MaterialSelection {
        name: Some("Glow Ruby".to_string()),
        body_color_override: Some([0.2, 0.4, 2.8]),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    store_design_file(db, "glow.psdd", text.into_bytes())
}

/// An in-memory library holding [`store_recolored_glowing_design`].
pub fn library_with_recolored_glowing_design() -> (std::sync::Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let entry_id = store_recolored_glowing_design(&db);
    (std::sync::Mutex::new(db), entry_id)
}

pub const UNTRACEABLE_SUMMARY: &str =
    " Skipped 1 design: 1 without a material or a refractive index.";

/// A marked design is offered after a material or index edit or after replacing its file.
pub fn assert_material_marks_follow_changes(
    scan: impl Fn(&Database) -> Result<Vec<i64>, super::frosting_scan::Unread>,
) {
    use super::{
        catalogue_material::{CheckedMaterial, RiPick, Untraceable, catalogue_material_checked},
        stored_materials::StoredMaterials,
    };

    let file_name = "Missing Stone";
    let selection = MaterialSelection { name: Some(file_name.to_owned()), ..MaterialSelection::none() };
    for change in ["material", "index", "file", "unreadable"] {
        let directory = tempfile::tempdir().expect("test directory");
        let path = directory.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("UTF-8 path"))).expect("database");
        let id = store_design_with_index(&db, file_name, selection.clone(), None);
        let full = db.get_diagram_full(id).expect("read design").expect("stored design");
        let resolved = crate::gui::editor::resolve_catalogue_planes(&full);
        let before = db.entry_updated_at(id).expect("entry stamp");
        let db = std::sync::Arc::new(std::sync::Mutex::new(db));
        let result = catalogue_material_checked(
            &db, id, before, &resolved, StoredMaterials::empty(),
            RiPick { candidates: &[], target_ri: None, cancel: &|| false },
        ).expect("mark material");
        assert!(matches!(result, CheckedMaterial::Untraceable(Untraceable::NotInLibrary(name)) if name == file_name));
        assert_eq!(
            scan(&db.lock().expect("database")).expect("scan marked design"),
            [] as [i64; 0]
        );

        match change {
            "material" => save_optics_material(&db, |m| m.name = file_name),
            "index" => {
                use pleochroma_vault::model::metadata_update::MetadataUpdate;

                let guard = db.lock().expect("database");
                let before = guard.unresolved_preview_materials().expect("original mark");
                guard.update_diagram_metadata(id, &MetadataUpdate {
                    refractive_index: Some("1.54".to_owned()),
                    ..MetadataUpdate::clear_all()
                }).expect("only edit stored index");
                let after = guard.unresolved_preview_materials().expect("kept mark");
                drop(guard);
                assert_eq!(after.len(), 1);
                assert_eq!(after[0].entry_id, id);
                assert_eq!(after[0].name, before[0].name);
                assert_eq!(after[0].fingerprint, before[0].fingerprint);
                assert_eq!(after[0].refractive_index.as_deref(), Some("1.54"));
            }
            "file" => {
                let original = std::str::from_utf8(&full.attached_files[0].content)
                    .expect("original design text");
                let mut design = pleochroma_cut_core::native::design_from_str(original)
                    .expect("original design").design;
                assert_eq!(design.girdle_diameter_mm, Some(9.0));
                design.girdle_diameter_mm = Some(10.0);
                let changed = design_to_string(&design, None, &DesignExtras::default())
                    .expect("changed design file");
                assert_ne!(changed, original);
                let replaced = crate::gui::library::local::import_native_for_test(
                    &db, &format!("{file_name}.psdd"), &changed,
                ).expect("replace the original library file");
                assert_eq!(replaced, id);
                let guard = db.lock().expect("database");
                let full = guard.get_diagram_full(id).expect("read replacement").expect("same row");
                let native = full.attached_files.iter()
                    .find(|file| file.name.eq_ignore_ascii_case("Missing Stone.psdd"))
                    .expect("replacement attachment");
                let text = std::str::from_utf8(&native.content).expect("native design text");
                let loaded = pleochroma_cut_core::native::design_from_str(text).expect("native design");
                assert_eq!(loaded.design.girdle_diameter_mm, Some(10.0));
                let marks = guard.unresolved_preview_materials().expect("marks after import");
                drop(guard);
                assert_eq!(
                    marks,
                    [] as [pleochroma_vault::model::preview::UnresolvedMaterial; 0]
                );
            }
            _ => {
                let second = rusqlite::Connection::open(&path).expect("second connection");
                pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
                second
                    .execute_batch("ALTER TABLE diagram_previews RENAME COLUMN preview_material_source TO damaged;")
                    .expect("damage the marks");
                let error = scan(&db.lock().expect("database")).expect_err("scan must report marks");
                let line = error.summary_line("designs");
                assert!(line.contains("listed nothing"));
                assert_eq!(line.matches("the skipped designs could not be read").count(), 1, "{line}");
                continue;
            }
        }
        assert_eq!(scan(&db.lock().expect("database")).expect("scan changed design"), [id], "{change}");
    }
}

pub const OPTICS_MATERIAL: &str = "My Garnet";

pub fn save_optics_material(
    db: &std::sync::Mutex<Database>,
    edit: impl FnOnce(&mut pleochroma_vault::db::sqlite::CustomMaterialParams<'_>),
) {
    let mut params = pleochroma_vault::db::sqlite::CustomMaterialParams {
        name: OPTICS_MATERIAL,
        refractive_index: 1.75,
        dispersion: 0.02,
        birefringence: 0.0,
        absorption_rgb: [0.1, 0.4, 0.8],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    };
    edit(&mut params);
    db.lock().expect("database").save_custom_material(&params).expect("save material");
}

pub struct OpticsEdit {
    pub label: &'static str,
    pub before_render: fn(&std::sync::Mutex<Database>),
    pub after_render: fn(&std::sync::Mutex<Database>),
    pub stale: bool,
}

impl OpticsEdit {
    const fn row(
        label: &'static str,
        edit: fn(&std::sync::Mutex<Database>),
        stale: bool,
    ) -> Self {
        Self { label, before_render: |_| {}, after_render: edit, stale }
    }
}

pub const OPTICS_EDITS: [OpticsEdit; 23] = [
    OpticsEdit::row("index", |db| save_optics_material(db, |m| m.refractive_index = 1.89), true),
    OpticsEdit::row("dispersion", |db| save_optics_material(db, |m| m.dispersion = 0.03), true),
    OpticsEdit::row("birefringence", |db| save_optics_material(db, |m| m.birefringence = 0.01), true),
    OpticsEdit::row("absorption", |db| save_optics_material(db, |m| m.absorption_rgb = [0.8, 0.4, 0.1]), true),
    OpticsEdit::row("system", |db| save_optics_material(db, |m| m.crystal_system = Some("Trigonal")), true),
    OpticsEdit::row("character", |db| save_optics_material(db, |m| m.optical_character = Some("UniaxialPositive")), true),
    OpticsEdit::row("biaxial index", |db| save_optics_material(db, |m| m.biaxial_delta_beta_alpha = Some(0.01)), true),
    OpticsEdit::row("per-axis dispersion", |db| save_optics_material(db, |m| m.per_axis_dispersion_json = Some("{}")), true),
    OpticsEdit::row("dispersion model", |db| save_optics_material(db, |m| m.dispersion_model_json = Some("{}")), true),
    OpticsEdit::row("absorption bands", |db| save_optics_material(db, |m| m.absorption_bands_json = Some("[[550.0,45.0,0.2]]")), true),
    OpticsEdit::row("axis tilt", |db| save_optics_material(db, |m| m.c_axis_tilt_deg = Some(10.0)), true),
    OpticsEdit::row("axis azimuth", |db| save_optics_material(db, |m| m.c_axis_azimuth_deg = Some(20.0)), true),
    OpticsEdit::row("second axis", |db| save_optics_material(db, |m| m.c_axis_second_azimuth_deg = Some(30.0)), true),
    OpticsEdit::row("inclusions", |db| save_optics_material(db, |m| m.inclusion_families_json = Some("[]")), true),
    OpticsEdit::row("structure", |db| save_optics_material(db, |m| m.structure_json = Some("{}")), true),
    OpticsEdit::row("recipe", |db| save_optics_material(db, |m| m.color_recipe_json = Some("{}")), true),
    OpticsEdit::row("pattern", |db| {
        db.lock().expect("database").save_material_pattern(&pleochroma_vault::model::zoning::MaterialPatternRow {
            material_name: OPTICS_MATERIAL.to_owned(),
            version: 1,
            pattern_json: "{}".to_owned(),
        }).expect("store pattern");
    }, true),
    OpticsEdit::row("zones", |db| optics_zones(db, false), true),
    OpticsEdit {
        label: "relative flag",
        before_render: |db| optics_zones(db, false),
        after_render: |db| optics_zones(db, true),
        stale: true,
    },
    OpticsEdit::row("unchanged", |_| {}, false),
    OpticsEdit::row("specific gravity", |db| save_optics_material(db, |m| m.specific_gravity = Some(3.9)), false),
    OpticsEdit::row("gem facts", |db| save_optics_material(db, |m| m.gem_data_json = Some("{}")), false),
    OpticsEdit::row("name case", |db| save_optics_material(db, |m| m.name = "MY GARNET"), false),
];

fn optics_zones(db: &std::sync::Mutex<Database>, relative_to_stone: bool) {
    let guard = db.lock().expect("database");
    let zones = super::test_zoning::zoned_diamond().zoning.expect("zones");
    crate::gui::rough_colour::test_store::store_zone_row(
        &guard,
        OPTICS_MATERIAL,
        &zones,
        relative_to_stone,
    );
}

pub fn assert_optics_key(fingerprint: &str) {
    let (_, stamp) = fingerprint.split_once(";optics=").expect("optics stamp");
    let stamp = stamp.split(';').next().expect("stamp text");
    assert_eq!(stamp.len(), 16, "{fingerprint}");
    assert!(stamp.bytes().all(|byte| byte.is_ascii_hexdigit()), "{fingerprint}");
    assert!(!fingerprint.contains(";bands="), "{fingerprint}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_curves_have_one_value_everywhere() {
        let curves = flat_curves(2.0);
        assert_eq!(curves.axes.len(), TILT_CURVE_AXIS_COUNT);
        for axis in curves.axes {
            for samples in [axis.brilliance_pct, axis.extinction_pct, axis.windowing_pct] {
                assert_eq!(samples, [2.0; TILT_CURVE_POINTS_PER_AXIS]);
            }
        }
    }
}
