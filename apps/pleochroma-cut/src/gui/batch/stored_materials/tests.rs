use super::*;
use crate::gui::{
    batch::{
        frosting_scan::{RefusedInputs, checked_inputs, render_inputs_digest_with},
        test_zoning,
    },
    rough_colour::test_store::{store_relative_zones, store_zone_row, store_zones},
};
use pleochroma::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
    render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM,
};
use pleochroma_cut_core::{material::ColorMode, rough_plan::zoned_plan::ZONING_FORMAT_VERSION};
use pleochroma_vault::{db::sqlite::CustomMaterialParams, model::entry::FacetingDiagramEntry};

/// The material whose zones the tests of the install store.
const NAME: &str = "Zoned";

fn save_material(db: &Database, name: &str, recipe: Option<&str>) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [0.1, 1.2, 0.9],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: recipe,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("store material");
}

fn recipe() -> String {
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.0; 3]).try_to_json().expect("serialize recipe")
}

fn zoning() -> pleochroma::optics::zoning::ZonedAbsorption {
    test_zoning::zoned_diamond().zoning.expect("zoned fixture")
}

#[test]
fn the_batch_reads_the_library_once_and_keys_what_it_drew_with() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    for name in ["Plain", "Zoned", "Patterned", "émeraude"] {
        save_material(&db, name, None);
    }
    store_zones(&db, "Zoned", &zoning());
    db.save_material_pattern(&MaterialPatternRow {
        material_name: "Patterned".to_owned(),
        version: 1,
        pattern_json: "{}".to_owned(),
    }).expect("store pattern");
    let stored = StoredMaterials::read_from(&db).expect("read snapshot");
    assert_eq!(stored.materials().len(), 4);
    assert!(stored.stamp(Some("PLAIN")).is_some());
    assert_eq!(stored.stamp(Some("ÉMERAUDE")), None);
    assert_eq!(stored.stamp(Some("Quartz")), None);
    assert_eq!(stored.stamp(None), None);
    assert!(stored.stamp(Some("zoned")).is_some());
    assert!(stored.physics_color("Plain").is_none());
    assert!(stored.materials().iter().find(|m| m.name == "Zoned").expect("zoned entry").zoning.is_none());
    for name in [Some("Plain"), Some("Zoned"), Some("Patterned"), Some("émeraude"), None, Some("Quartz")] {
        assert_eq!(stored_stamp(&db, name).expect("read stamp").as_deref(), stored.stamp(name));
    }

    save_material(&db, "Plain", Some(&recipe()));
    let before = RECIPES_READ.get();
    let updated = StoredMaterials::read_from(&db).expect("updated snapshot");
    assert_eq!(RECIPES_READ.get(), before + 1);
    assert!(updated.physics_color("PLAIN").is_some());
    assert!(updated.physics_color("plain").is_some());
    assert_eq!(RECIPES_READ.get(), before + 1);
    assert!(stored.physics_color("Plain").is_none());
    assert_ne!(stored.stamp(Some("Plain")), updated.stamp(Some("Plain")));
}

/// Zones with a place that scales with the stone: a slab beside the center.
fn slab() -> ZonedAbsorption {
    let band = |center: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            center, 60.0, 1.0,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(band(640.0));
    zoned.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: glam::DVec3::X,
            offset_min: -1.0,
            offset_max: 2.0,
        },
        absorption: band(450.0),
    });
    zoned
}

#[test]
fn relative_zones_without_a_width_take_the_default_stone_width() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    save_material(&db, NAME, None);
    store_relative_zones(&db, NAME, &slab(), 7.0);
    let mut base = test_zoning::unzoned_base();
    base.name = NAME.to_owned();
    let zoned = |materials: &StoredMaterials, mm: f64| {
        let mut material = base.clone();
        assert!(materials.install_zones(&mut material, mm).expect("install zones"));
        material.zoning.expect("zoned")
    };
    let relative = StoredMaterials::read_from(&db).expect("read relative zones");
    let default = zoned(&relative, f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM));
    for mm in [0.0, -3.0, f64::NAN] {
        assert_eq!(zoned(&relative, mm), default, "{mm}");
    }
    assert_ne!(zoned(&relative, 14.0), default);

    store_zones(&db, NAME, &slab());
    let absolute = StoredMaterials::read_from(&db).expect("read absolute zones");
    assert_ne!(absolute.stamp(Some(NAME)), relative.stamp(Some(NAME)));
    assert_eq!(zoned(&absolute, 0.0), zoned(&absolute, 14.0));
}

#[test]
fn zones_that_cannot_be_used_are_an_error() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    for name in [NAME, "Plain"] {
        save_material(&db, name, None);
    }
    let mut base = test_zoning::unzoned_base();
    base.name = NAME.to_owned();
    let refused = || {
        let materials = StoredMaterials::read_from(&db).expect("read snapshot");
        let mut material = base.clone();
        let answer = materials.install_zones(&mut material, 7.0);
        assert!(answer.is_err(), "{answer:?}");
        assert_eq!(material, base, "the material is unchanged");
    };

    db.save_material_zoning(&MaterialZoningRow {
        material_name: NAME.to_owned(),
        zoned_json: "{}".to_owned(),
        relative_to_stone: true,
        version: ZONING_FORMAT_VERSION,
    })
    .expect("store unreadable zones");
    refused();

    store_zone_row(&db, NAME, &zoning(), true);
    let mut row = db
        .load_material_zoning(NAME)
        .expect("the row reads")
        .expect("the row exists");
    row.version = ZONING_FORMAT_VERSION + 1;
    db.save_material_zoning(&row).expect("store a newer format");
    refused();

    let materials = StoredMaterials::read_from(&db).expect("read snapshot");
    let mut plain = base.clone();
    plain.name = "Plain".to_owned();
    assert!(!materials.install_zones(&mut plain, 7.0).expect("material has no zones"));
}

#[test]
fn a_picture_drawn_with_other_zones_than_are_stored_now_is_refused_with_a_sentence() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let entry = db.save_diagram_entry(&FacetingDiagramEntry {
        title: "Zoned".to_owned(),
        url: "local://zoned.asc".to_owned(),
        design_id: String::new(),
    }, "local-import").expect("store design");
    let name = Some("Zoned");
    save_material(&db, "Zoned", None);
    store_zones(&db, "Zoned", &zoning());
    let snapshot = StoredMaterials::read_from(&db).expect("read snapshot");
    let machine = pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT;
    let digest = render_inputs_digest_with(&db, entry, snapshot.stamp(name), &machine)
        .expect("read digest");
    assert!(checked_inputs(&db, entry, name, Some(digest), &machine).is_ok());

    store_zone_row(&db, "Zoned", &zoning(), true);
    let error =
        checked_inputs(&db, entry, name, Some(digest), &machine).expect_err("material changed");
    assert!(matches!(error, RefusedInputs::Changed(_)));
    assert!(error.to_string().contains("material changed"), "{error}");
}

#[test]
fn each_recipe_is_read_once_per_library_read() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let ruby = recipe();
    for name in ["One", "Two", "Three"] {
        save_material(&db, name, Some(&ruby));
    }
    save_material(&db, "Plain", None);
    RECIPES_READ.set(0);
    let materials = StoredMaterials::read_from(&db).expect("the library reads");
    assert_eq!(RECIPES_READ.get(), 3);
    for name in ["One", "Two", "Three"] {
        assert!(materials.physics_color(name).is_some(), "{name}");
    }
    assert!(materials.physics_color("Plain").is_none());
}

#[test]
fn an_unreadable_material_table_is_reported() {
    for (table, column, list_message, row_message) in [
        ("custom_gem_materials", "refractive_index", "the library's custom materials", "the custom material 'Plain'"),
        ("material_zoning", "zoned_json", "the color zones of the library", "the color zones of 'Plain'"),
        ("material_pattern", "pattern_json", "the Color Patterns of the library", "the Color Pattern of 'Plain'"),
    ] {
        let folder = tempfile::tempdir().expect("create test folder");
        let path = folder.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("UTF-8 path"))).expect("open database");
        save_material(&db, "Plain", None);
        let second = rusqlite::Connection::open(&path).expect("open second connection");
        pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
        second
            .execute_batch(&format!("ALTER TABLE {table} RENAME COLUMN {column} TO damaged;"))
            .expect("damage table");
        let error = StoredMaterials::read_from(&db).expect_err("listing failed");
        assert!(format!("{error:#}").starts_with(list_message), "{error:#}");
        let error = stored_stamp(&db, Some("Plain")).expect_err("single read failed");
        assert!(error.starts_with(row_message), "{error}");
    }
}

#[test]
fn test_catalogs_provide_distinct_stamps() {
    assert_eq!(StoredMaterials::empty().materials(), [] as [GemMaterial; 0]);
    assert_eq!(StoredMaterials::empty().stamp(Some("x")), None);
    let stored = StoredMaterials::of(vec![GemMaterial::ruby(), GemMaterial::sapphire()]);
    assert_eq!(stored.materials().len(), 2);
    assert_eq!(stored.stamp(Some("Ruby")), Some("0000000000000000"));
    assert_eq!(stored.stamp(Some("Sapphire")), Some("0000000000000001"));
}
