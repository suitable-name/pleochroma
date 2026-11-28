//! Tests of the `custom_gem_materials` column migrations.
//!
//! The columns are crystal optics, per-axis dispersion, specific
//! gravity, colour recipe, dispersion model and absorption bands; the tests also cover the
//! `save_custom_material`/`get_custom_materials` round trip through them.

use super::{super::*, fixtures::temp_db_path};

/// A test database file that is removed, with its write-ahead files, when this value is
/// dropped. Declared before the connections of a test, it is dropped after them: SQLite holds
/// the file open until its connection closes, and Windows refuses to delete an open file.
pub(super) struct DbFiles(std::path::PathBuf);

impl DbFiles {
    /// A fresh path under `label`; nothing exists there yet.
    pub(super) fn new(label: &str) -> Self {
        Self(temp_db_path(label))
    }

    /// The path as text, for `Database::new`.
    pub(super) fn text(&self) -> &str {
        self.0.to_str().unwrap()
    }

    /// The path.
    pub(super) fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for DbFiles {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

/// The values every material here starts from; a test names the fields it checks and takes
/// the rest from this.
fn base(name: &str) -> CustomMaterialParams<'_> {
    CustomMaterialParams {
        name,
        refractive_index: 1.5168,
        dispersion: 0.008,
        birefringence: 0.0,
        absorption_rgb: [0.0, 0.0, 0.0],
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
    }
}

/// Opens `files` and checks that a fresh database's `CREATE TABLE` already has `columns`.
fn assert_fresh_database_has(label: &str, columns: &[&str]) {
    let files = DbFiles::new(label);
    let db = Database::new(Some(files.text())).expect("create fresh db");
    for column in columns {
        assert!(
            Database::column_exists(&db.conn, "custom_gem_materials", column).unwrap(),
            "a fresh database's CREATE TABLE must already include {column}"
        );
    }
}

/// Opens the file at `files` twice, as a migration test does: the first open migrates, the
/// second is a no-op. `check_first` and `check_second` read the materials each time.
fn open_twice(
    files: &DbFiles,
    column: &str,
    check_first: impl Fn(&[crate::model::material::CustomMaterialRow]),
    check_second: impl Fn(&[crate::model::material::CustomMaterialRow]),
) {
    {
        let db = Database::new(Some(files.text())).expect("first open migrates");
        assert!(
            Database::column_exists(&db.conn, "custom_gem_materials", column).unwrap(),
            "migration must add {column}"
        );
        check_first(&db.get_custom_materials().expect("read back materials"));
    }
    // Second open: no-op, pre-existing row survives untouched.
    let db2 = Database::new(Some(files.text())).expect("second open is idempotent");
    check_second(
        &db2.get_custom_materials()
            .expect("read back materials again"),
    );
}

#[test]
fn a_fresh_database_already_has_the_crystal_optics_columns() {
    assert_fresh_database_has(
        "fresh_crystal_optics",
        &[
            "crystal_system",
            "optical_character",
            "biaxial_delta_beta_alpha",
        ],
    );
}

/// Seeds a `custom_gem_materials` row via the pre-crystal-optics schema directly
/// (bypassing `Database::new`): no `crystal_system`/`optical_character`/
/// `biaxial_delta_beta_alpha` columns at all.
fn seed_pre_crystal_optics_custom_material(path: &std::path::Path) {
    let conn = Connection::open(path).expect("open raw connection for seeding");
    conn.execute_batch(
            "CREATE TABLE custom_gem_materials (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                refractive_index REAL NOT NULL,
                dispersion REAL NOT NULL,
                birefringence REAL NOT NULL,
                absorption_r REAL NOT NULL,
                absorption_g REAL NOT NULL,
                absorption_b REAL NOT NULL
            );
            INSERT INTO custom_gem_materials
                (name, refractive_index, dispersion, birefringence, absorption_r, absorption_g, absorption_b)
                VALUES ('Legacy Custom Sapphire', 1.768, 0.018, -0.008, 2.8, 1.2, 0.1);",
        )
        .expect("create pre-crystal-optics custom_gem_materials and seed a row");
}

#[test]
fn crystal_optics_migration_adds_the_columns_and_leaves_existing_rows_nullable() {
    let files = DbFiles::new("crystal_optics_migration");
    seed_pre_crystal_optics_custom_material(files.path());

    {
        let db = Database::new(Some(files.text())).expect("first open migrates");
        for column in [
            "crystal_system",
            "optical_character",
            "biaxial_delta_beta_alpha",
        ] {
            assert!(
                Database::column_exists(&db.conn, "custom_gem_materials", column).unwrap(),
                "migration must add {column}"
            );
        }

        // Pre-existing row survives; new fields are None (fall back to
        // GemMaterial::new_custom's inference), not defaulted to a guessed value.
        let materials = db.get_custom_materials().expect("read back materials");
        assert_eq!(materials.len(), 1);
        let m = &materials[0];
        assert_eq!(m.name, "Legacy Custom Sapphire");
        assert!((m.refractive_index - 1.768).abs() < 1e-6);
        assert_eq!(m.crystal_system, None);
        assert_eq!(m.optical_character, None);
        assert_eq!(m.biaxial_delta_beta_alpha, None);
    }

    // Second open: no-op, pre-existing row survives untouched.
    let db2 = Database::new(Some(files.text())).expect("second open is idempotent");
    let materials = db2
        .get_custom_materials()
        .expect("read back materials again");
    assert_eq!(materials.len(), 1);
    assert_eq!(materials[0].crystal_system, None);
}

#[test]
fn save_custom_material_round_trips_crystal_optics_fields() {
    let files = DbFiles::new("crystal_optics_roundtrip");
    let db = Database::new(Some(files.text())).expect("create migrated db");

    // Biaxial material: all three new fields set.
    db.save_custom_material(&CustomMaterialParams {
        refractive_index: 1.691,
        dispersion: 0.030,
        birefringence: 0.0130,
        absorption_rgb: [1.8, 1.6, 0.2],
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.0070),
        per_axis_dispersion_json: Some(r#"{"kind":"uniaxial_extraordinary","a":1.7,"b":0.01}"#),
        specific_gravity: Some(3.35),
        ..base("Custom Tanzanite")
    })
    .expect("save biaxial custom material");

    // Uniaxial material: crystal_system/optical_character set, biaxial delta None.
    let sapphire_params = || CustomMaterialParams {
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [2.8, 1.2, 0.1],
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        specific_gravity: Some(4.00),
        ..base("Custom Sapphire")
    };
    db.save_custom_material(&sapphire_params())
        .expect("save uniaxial custom material");

    let materials = db.get_custom_materials().expect("read back materials");
    assert_eq!(materials.len(), 2);

    let tanzanite = materials
        .iter()
        .find(|m| m.name == "Custom Tanzanite")
        .expect("Custom Tanzanite present");
    assert_eq!(tanzanite.crystal_system.as_deref(), Some("Orthorhombic"));
    assert_eq!(
        tanzanite.optical_character.as_deref(),
        Some("BiaxialPositive")
    );
    assert!((tanzanite.biaxial_delta_beta_alpha.unwrap() - 0.0070).abs() < 1e-6);
    assert_eq!(
        tanzanite.per_axis_dispersion_json.as_deref(),
        Some(r#"{"kind":"uniaxial_extraordinary","a":1.7,"b":0.01}"#)
    );
    assert!((tanzanite.specific_gravity.unwrap() - 3.35).abs() < 1e-6);

    let sapphire = materials
        .iter()
        .find(|m| m.name == "Custom Sapphire")
        .expect("Custom Sapphire present");
    assert_eq!(sapphire.crystal_system.as_deref(), Some("Trigonal"));
    assert_eq!(
        sapphire.optical_character.as_deref(),
        Some("UniaxialNegative")
    );
    assert_eq!(sapphire.biaxial_delta_beta_alpha, None);
    assert_eq!(sapphire.per_axis_dispersion_json, None);
    assert!((sapphire.specific_gravity.unwrap() - 4.00).abs() < 1e-6);

    // Re-saving over the same name (upsert) must update crystal-optics columns too.
    db.save_custom_material(&CustomMaterialParams {
        crystal_system: None,
        optical_character: None,
        specific_gravity: None,
        ..sapphire_params()
    })
    .expect("re-save clears crystal-optics fields");
    let materials = db.get_custom_materials().expect("read back after re-save");
    let sapphire = materials
        .iter()
        .find(|m| m.name == "Custom Sapphire")
        .expect("Custom Sapphire still present");
    assert_eq!(sapphire.crystal_system, None);
    assert_eq!(sapphire.optical_character, None);
    assert_eq!(sapphire.specific_gravity, None);
}

/// Mirrors `a_fresh_database_already_has_the_crystal_optics_columns` for
/// `per_axis_dispersion_json`.
#[test]
fn a_fresh_database_already_has_the_per_axis_dispersion_column() {
    assert_fresh_database_has("fresh_per_axis_dispersion", &["per_axis_dispersion_json"]);
}

/// Seeds a `custom_gem_materials` row via the schema predating this column
/// (bypassing `Database::new`), including the crystal-optics columns
/// `migrate_crystal_optics_columns` already added -- this migration is purely
/// additive on top of that one.
fn seed_pre_per_axis_dispersion_custom_material(path: &std::path::Path) {
    let conn = Connection::open(path).expect("open raw connection for seeding");
    conn.execute_batch(
            "CREATE TABLE custom_gem_materials (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                refractive_index REAL NOT NULL,
                dispersion REAL NOT NULL,
                birefringence REAL NOT NULL,
                absorption_r REAL NOT NULL,
                absorption_g REAL NOT NULL,
                absorption_b REAL NOT NULL,
                crystal_system TEXT,
                optical_character TEXT,
                biaxial_delta_beta_alpha REAL
            );
            INSERT INTO custom_gem_materials
                (name, refractive_index, dispersion, birefringence, absorption_r, absorption_g, absorption_b,
                 crystal_system, optical_character, biaxial_delta_beta_alpha)
                VALUES ('Legacy Custom Quartz', 1.544, 0.013, 0.0091, 0.8, 1.8, 0.6,
                        'Trigonal', 'UniaxialPositive', NULL);",
        )
        .expect("create pre-per-axis-dispersion custom_gem_materials and seed a row");
}

/// Old schema (crystal-optics columns, no `per_axis_dispersion_json`) is migrated and read
/// back, with the new column `NULL`.
#[test]
fn per_axis_dispersion_migration_adds_the_column_and_leaves_existing_rows_nullable() {
    let files = DbFiles::new("per_axis_dispersion_migration");
    seed_pre_per_axis_dispersion_custom_material(files.path());
    open_twice(
        &files,
        "per_axis_dispersion_json",
        |materials| {
            // Pre-existing row survives, crystal-optics fields intact, new field None.
            assert_eq!(materials.len(), 1);
            let m = &materials[0];
            assert_eq!(m.name, "Legacy Custom Quartz");
            assert!((m.refractive_index - 1.544).abs() < 1e-6);
            assert_eq!(m.crystal_system.as_deref(), Some("Trigonal"));
            assert_eq!(m.optical_character.as_deref(), Some("UniaxialPositive"));
            assert_eq!(m.per_axis_dispersion_json, None);
        },
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].per_axis_dispersion_json, None);
        },
    );
}

/// Mirrors `a_fresh_database_already_has_the_per_axis_dispersion_column` for the
/// `specific_gravity` column.
#[test]
fn a_fresh_database_already_has_the_specific_gravity_column() {
    assert_fresh_database_has("fresh_specific_gravity", &["specific_gravity"]);
}

/// Seeds a `custom_gem_materials` row via the schema predating this column
/// (bypassing `Database::new`), including every column
/// `migrate_per_axis_dispersion_column` already added -- this migration is purely
/// additive on top of that one.
fn seed_pre_specific_gravity_custom_material(path: &std::path::Path) {
    let conn = Connection::open(path).expect("open raw connection for seeding");
    conn.execute_batch(
            "CREATE TABLE custom_gem_materials (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                refractive_index REAL NOT NULL,
                dispersion REAL NOT NULL,
                birefringence REAL NOT NULL,
                absorption_r REAL NOT NULL,
                absorption_g REAL NOT NULL,
                absorption_b REAL NOT NULL,
                crystal_system TEXT,
                optical_character TEXT,
                biaxial_delta_beta_alpha REAL,
                per_axis_dispersion_json TEXT
            );
            INSERT INTO custom_gem_materials
                (name, refractive_index, dispersion, birefringence, absorption_r, absorption_g, absorption_b,
                 crystal_system, optical_character, biaxial_delta_beta_alpha, per_axis_dispersion_json)
                VALUES ('Legacy Custom Peridot', 1.690, 0.020, 0.0360, 0.4, 1.6, 0.2,
                        'Orthorhombic', 'BiaxialPositive', 0.0360, NULL);",
        )
        .expect("create pre-specific-gravity custom_gem_materials and seed a row");
}

/// Old schema (per-axis dispersion column, no `specific_gravity`) is migrated and read back,
/// with the new column `NULL`.
#[test]
fn specific_gravity_migration_adds_the_column_and_leaves_existing_rows_nullable() {
    let files = DbFiles::new("specific_gravity_migration");
    seed_pre_specific_gravity_custom_material(files.path());
    open_twice(
        &files,
        "specific_gravity",
        |materials| {
            // Pre-existing row survives, earlier columns intact, new field None.
            assert_eq!(materials.len(), 1);
            let m = &materials[0];
            assert_eq!(m.name, "Legacy Custom Peridot");
            assert!((m.refractive_index - 1.690).abs() < 1e-6);
            assert_eq!(m.crystal_system.as_deref(), Some("Orthorhombic"));
            assert_eq!(m.specific_gravity, None);
        },
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].specific_gravity, None);
        },
    );
}

#[test]
fn a_fresh_database_already_has_the_color_recipe_column() {
    assert_fresh_database_has("fresh_color_recipe", &["color_recipe_json"]);
}

pub(super) fn seed_pre_color_recipe_custom_material(path: &std::path::Path) {
    let conn = Connection::open(path).expect("open raw connection for seeding");
    conn.execute_batch(
        "CREATE TABLE custom_gem_materials (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            refractive_index REAL NOT NULL,
            dispersion REAL NOT NULL,
            birefringence REAL NOT NULL,
            absorption_r REAL NOT NULL,
            absorption_g REAL NOT NULL,
            absorption_b REAL NOT NULL,
            crystal_system TEXT,
            optical_character TEXT,
            biaxial_delta_beta_alpha REAL,
            per_axis_dispersion_json TEXT,
            specific_gravity REAL
        );
        INSERT INTO custom_gem_materials
            (name, refractive_index, dispersion, birefringence, absorption_r, absorption_g, absorption_b,
             crystal_system, optical_character, biaxial_delta_beta_alpha, per_axis_dispersion_json, specific_gravity)
            VALUES ('Legacy Custom Ruby', 1.768, 0.018, -0.008, 0.1, 2.5, 2.0,
                    'Trigonal', 'UniaxialNegative', NULL, NULL, 4.0);",
    )
    .expect("create pre-color-recipe custom_gem_materials and seed a row");
}

#[test]
fn color_recipe_migration_adds_the_column_and_leaves_existing_rows_nullable() {
    let files = DbFiles::new("color_recipe_migration");
    seed_pre_color_recipe_custom_material(files.path());
    open_twice(
        &files,
        "color_recipe_json",
        |materials| {
            assert_eq!(materials.len(), 1);
            let m = &materials[0];
            assert_eq!(m.name, "Legacy Custom Ruby");
            assert_eq!(m.color_recipe_json, None);
        },
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].color_recipe_json, None);
        },
    );
}

/// A real, resolved ruby recipe (the typed payload the desktop stores).
fn typed_ruby_recipe() -> pleochroma::optics::chromophore::ColorRecipe {
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    let cat = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", cat.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    recipe
}

/// The column is opaque text to this crate: whatever string is stored comes back byte for byte.
#[test]
fn custom_material_color_recipe_round_trip() {
    let files = DbFiles::new("color_recipe_round_trip");
    let db = Database::new(Some(files.text())).expect("create db");

    // `ResolvedBands` field names; `beta_ray` is optional and left out.
    let recipe_json = r#"{"host":"corundum","data_version":2,"entries":[],"treatments":[],"strength":1.0,"reference_path_mm":5.0,"resolved_bands":{"o_ray":[],"e_ray":[],"is_pleochroic":true}}"#;
    assert!(
        serde_json::from_str::<pleochroma::optics::chromophore::ColorRecipe>(recipe_json).is_ok(),
        "the fixture JSON must deserialize into the real recipe type"
    );

    db.save_custom_material(&CustomMaterialParams {
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [1.0, 0.5, 0.0],
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        specific_gravity: Some(4.0),
        color_recipe_json: Some(recipe_json),
        ..base("Physics Sapphire")
    })
    .expect("save custom material");

    let materials = db.get_custom_materials().expect("get custom materials");
    let mat = materials
        .iter()
        .find(|m| m.name == "Physics Sapphire")
        .expect("find mat");
    assert_eq!(mat.color_recipe_json.as_deref(), Some(recipe_json));
}

/// Typed round trip: a real recipe (with its resolved bands and data version) serialised, stored
/// in the vault, read back and deserialised is equal to the original.
#[test]
fn typed_color_recipe_survives_the_vault() {
    use pleochroma::optics::chromophore::ColorRecipe;

    let files = DbFiles::new("color_recipe_typed_round_trip");
    let db = Database::new(Some(files.text())).expect("create db");
    let recipe = typed_ruby_recipe();
    assert!(!recipe.resolved_bands.o_ray.is_empty(), "a ruby has bands");
    let json = serde_json::to_string(&recipe).expect("serialise recipe");

    db.save_custom_material(&CustomMaterialParams {
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [0.2, 1.4, 2.8],
        crystal_system: Some("Trigonal"),
        optical_character: Some("UniaxialNegative"),
        color_recipe_json: Some(&json),
        ..base("Typed Ruby")
    })
    .expect("save custom material");

    let rows = db.get_custom_materials().expect("get custom materials");
    let stored = rows
        .iter()
        .find(|m| m.name == "Typed Ruby")
        .and_then(|m| m.color_recipe_json.as_deref())
        .expect("recipe stored");
    let back: ColorRecipe = serde_json::from_str(stored).expect("deserialise the stored recipe");
    assert_eq!(back, recipe);
    assert_eq!(back.data_version, recipe.data_version);
}

#[test]
fn a_fresh_database_already_has_the_dispersion_model_column() {
    assert_fresh_database_has("fresh_dispersion_model", &["dispersion_model_json"]);
}

/// A database from before the column existed gains it as `NULL` on every row (so the row
/// keeps loading as the plain refractive-index path), and opening it again changes nothing.
#[test]
fn dispersion_model_migration_adds_the_column_and_leaves_existing_rows_null() {
    let files = DbFiles::new("dispersion_model_migration");
    seed_pre_color_recipe_custom_material(files.path());
    open_twice(
        &files,
        "dispersion_model_json",
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].name, "Legacy Custom Ruby");
            assert_eq!(materials[0].dispersion_model_json, None);
            assert!((materials[0].refractive_index - 1.768).abs() < 1e-6);
        },
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].dispersion_model_json, None);
        },
    );
}

/// The column is opaque text to this crate: the stored string comes back byte for byte, a
/// row saved without one reads `None`, and re-saving over a name clears or replaces it.
#[test]
fn dispersion_model_json_round_trips_and_a_resave_replaces_it() {
    let files = DbFiles::new("dispersion_model_round_trip");
    let db = Database::new(Some(files.text())).expect("create db");
    let model_json = r#"{"kind":"sellmeier3","b":[1.0396122,0.23179235,1.0104694],"c":[0.006000699,0.020017914,103.56065]}"#;
    let save = |name: &str, json: Option<&str>| {
        db.save_custom_material(&CustomMaterialParams {
            crystal_system: Some("Cubic"),
            optical_character: Some("Isotropic"),
            dispersion_model_json: json,
            ..base(name)
        })
        .expect("save custom material");
    };
    let stored = |name: &str| {
        db.get_custom_materials()
            .expect("read back")
            .into_iter()
            .find(|m| m.name == name)
            .expect("row present")
    };

    save("With Model", Some(model_json));
    save("Plain", None);
    assert_eq!(
        stored("With Model").dispersion_model_json.as_deref(),
        Some(model_json)
    );
    assert_eq!(stored("Plain").dispersion_model_json, None);

    // Back to the plain path: the model is cleared.
    save("With Model", None);
    assert_eq!(stored("With Model").dispersion_model_json, None);
    // And on again with a different one.
    let cauchy = r#"{"kind":"cauchy","a":1.7,"b":0.006,"c":0.0}"#;
    save("With Model", Some(cauchy));
    assert_eq!(
        stored("With Model").dispersion_model_json.as_deref(),
        Some(cauchy)
    );
}

/// A database from before the bands column existed opens unchanged: the column is added as
/// `NULL` (no bands) on every row, the legacy triple still reads, and a second open is a no-op.
#[test]
fn absorption_bands_migration_adds_the_column_and_leaves_existing_rows_null() {
    let files = DbFiles::new("absorption_bands_migration");
    seed_pre_color_recipe_custom_material(files.path());
    open_twice(
        &files,
        "absorption_bands_json",
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].absorption_bands_json, None);
            assert!((materials[0].refractive_index - 1.768).abs() < 1e-6);
        },
        |materials| {
            assert_eq!(materials.len(), 1);
            assert_eq!(materials[0].absorption_bands_json, None);
        },
    );
}

/// A fresh database has the column in its CREATE TABLE, the stored text comes back byte for
/// byte beside the legacy triple, a row saved without bands reads `None`, and a re-save
/// replaces or clears it.
#[test]
fn absorption_bands_json_round_trips_beside_the_legacy_triple() {
    let files = DbFiles::new("absorption_bands_round_trip");
    let db = Database::new(Some(files.text())).expect("create db");
    assert!(
        Database::column_exists(&db.conn, "custom_gem_materials", "absorption_bands_json").unwrap(),
        "a fresh database's CREATE TABLE must already include absorption_bands_json"
    );
    let bands = "[[460.0,45.0,0.25],[540.0,45.0,0.1]]";
    let save = |name: &str, bands: Option<&str>| {
        db.save_custom_material(&CustomMaterialParams {
            absorption_rgb: [0.3, 0.2, 0.1],
            crystal_system: Some("Cubic"),
            optical_character: Some("Isotropic"),
            absorption_bands_json: bands,
            ..base(name)
        })
        .expect("save custom material");
    };
    let stored = |name: &str| {
        db.get_custom_materials()
            .expect("read back")
            .into_iter()
            .find(|m| m.name == name)
            .expect("row present")
    };

    save("Banded", Some(bands));
    save("Plain", None);
    assert_eq!(
        stored("Banded").absorption_bands_json.as_deref(),
        Some(bands)
    );
    assert_eq!(stored("Banded").absorption_rgb, [0.3, 0.2, 0.1]);
    assert_eq!(stored("Plain").absorption_bands_json, None);

    save("Banded", None);
    assert_eq!(stored("Banded").absorption_bands_json, None);
}

/// A fresh database's `CREATE TABLE` already holds the gem data column.
#[test]
fn a_fresh_database_already_has_the_gem_data_column() {
    assert_fresh_database_has("fresh_gem_data", &["gem_data_json"]);
}

/// A database that predates the column is migrated, its rows read `None`, a second open is a
/// no-op, and a saved value reads back.
#[test]
fn gem_data_migration_adds_the_column_and_leaves_existing_rows_nullable() {
    let files = DbFiles::new("gem_data_migration");
    seed_pre_specific_gravity_custom_material(files.path());
    {
        let conn = Connection::open(files.path()).expect("open raw connection");
        assert!(!Database::column_exists(&conn, "custom_gem_materials", "gem_data_json").unwrap());
    }

    {
        let db = Database::new(Some(files.text())).expect("first open migrates");
        assert!(
            Database::column_exists(&db.conn, "custom_gem_materials", "gem_data_json").unwrap(),
            "migration must add gem_data_json"
        );
        let materials = db.get_custom_materials().expect("read back materials");
        assert_eq!(materials.len(), 1);
        assert_eq!(materials[0].name, "Legacy Custom Peridot");
        assert_eq!(materials[0].gem_data_json, None);
    }

    let db = Database::new(Some(files.text())).expect("second open is idempotent");
    let gem_data = r#"{"mohs":[7.5,8.0],"toughness":["good","good"]}"#;
    let peridot = |gem_data_json| CustomMaterialParams {
        refractive_index: 1.690,
        dispersion: 0.020,
        birefringence: 0.0360,
        absorption_rgb: [0.4, 1.6, 0.2],
        crystal_system: Some("Orthorhombic"),
        optical_character: Some("BiaxialPositive"),
        biaxial_delta_beta_alpha: Some(0.0360),
        gem_data_json,
        ..base("Legacy Custom Peridot")
    };
    db.save_custom_material(&peridot(Some(gem_data)))
        .expect("save with gem data");
    let materials = db.get_custom_materials().expect("read back materials");
    assert_eq!(materials.len(), 1);
    assert_eq!(materials[0].gem_data_json.as_deref(), Some(gem_data));

    // Saving again without gem data clears the column.
    db.save_custom_material(&peridot(None))
        .expect("save without gem data");
    let materials = db.get_custom_materials().expect("read back materials");
    assert_eq!(materials[0].gem_data_json, None);
}

// LEGACY_SOURCE_ID has no guard test here: what it must stay equal to isn't visible
// from this crate. See that constant's own doc comment.
