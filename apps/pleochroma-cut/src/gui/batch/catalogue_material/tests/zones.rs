//! The color zones of a design's material, as a batch installs them.

use super::*;
use crate::gui::{
    batch::{
        frosting_scan::{checked_inputs, render_inputs_digest_with},
        stored_materials::StoredMaterials,
        test_zoning,
    },
    rough_colour::{
        store::with_stored_zoning,
        test_store::{store_relative_zones, store_zones},
    },
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};
use pleochroma_vault::db::sqlite::CustomMaterialParams;

/// Stores the plain, colorless custom material `name` (index 1.76) as a library row.
fn store_material(db: &Mutex<Database>, name: &str) {
    lock(db)
        .save_custom_material(&CustomMaterialParams {
            name,
            refractive_index: 1.76,
            dispersion: 0.018,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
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
        })
        .expect("the material saves");
}

/// A custom material "Zoned Custom" whose slab zone is stored relative to a 7 mm stone, and the
/// zones in mm it was stored from.
fn relative_zoned_custom(db: &Mutex<Database>) -> ZonedAbsorption {
    let band = |center: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            center, 60.0, 1.0,
        )]))
    };
    let mut zoning = ZonedAbsorption::new(band(640.0));
    zoning.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: glam::DVec3::X,
            offset_min: -1.0,
            offset_max: 2.0,
        },
        absorption: band(450.0),
    });
    store_material(db, "Zoned Custom");
    store_relative_zones(&lock(db), "Zoned Custom", &zoning, 7.0);
    zoning
}

/// A material snapshot as a design file carries it.
fn file_snapshot() -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic")
}

/// Resolves `design` for `entry_id` as a batch does, against the stamp stored now.
fn resolve(
    db: &Mutex<Database>,
    entry_id: i64,
    design: &CataloguePlanes,
    materials: &StoredMaterials,
) -> CheckedMaterial {
    catalogue_material_checked(
        db,
        entry_id,
        stamp(db, entry_id),
        design,
        materials,
        RiPick {
            candidates: &[],
            target_ri: Some(1.76),
            cancel: &|| false,
        },
    )
    .expect("the material resolves")
}

fn material_of(checked: CheckedMaterial) -> CatalogueMaterial {
    let CheckedMaterial::Material { material, .. } = checked else {
        panic!("a material is chosen: {checked:?}");
    };
    *material
}

#[test]
fn a_design_that_carries_a_copy_of_its_material_is_drawn_with_the_librarys_zones() {
    let (db, entry_id) = db_with_one_entry();
    relative_zoned_custom(&db);
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let drawn = |snapshot| {
        material_of(resolve(
            &db,
            entry_id,
            &resolved(Some(named("Zoned Custom")), Some(14.0), snapshot),
            &materials,
        ))
    };
    let without = drawn(None);
    let with = drawn(Some(file_snapshot()));
    assert!(without.material.zoning.is_some());
    assert!(with.material.zoning.is_some());
    assert_eq!(with.material, without.material);
    assert_eq!(without.source, CatalogueMaterialSource::DesignFile);
    assert_eq!(with.source, CatalogueMaterialSource::DesignFile);
}

#[test]
fn the_zones_go_only_on_a_named_material_of_the_library() {
    let (db, entry_id) = db_with_one_entry();
    relative_zoned_custom(&db);
    store_material(&db, "Plain Custom");
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let zoned = |selection, snapshot| {
        zoned_for_design(
            &materials,
            &resolved(selection, Some(14.0), snapshot),
            14.0,
        )
        .expect("the zones install")
    };

    assert!(zoned(None, None).is_none());
    assert!(zoned(Some(named("   ")), None).is_none());
    assert!(zoned(Some(named("Unknown Garnet")), Some(file_snapshot())).is_none());
    assert!(zoned(Some(named("Plain Custom")), None).is_none());
    let found = zoned(Some(named("zoned CUSTOM")), None).expect("the letter case is ignored");
    assert_eq!(found.name, "Zoned Custom");
    assert!(found.zoning.is_some());

    let from_file = material_of(resolve(
        &db,
        entry_id,
        &resolved(
            Some(named("Unknown Garnet")),
            Some(14.0),
            Some(file_snapshot()),
        ),
        &materials,
    ));
    assert_eq!(from_file.material.name, "Unknown Garnet");
    assert!(from_file.material.zoning.is_none());
}

/// Zones stored relative to the stone are scaled to EACH design's own width (not a default one),
/// so two designs of one material get two different geometries, each equal to the stored unit
/// geometry resolved at that design's width.
#[test]
fn relative_zones_are_scaled_to_each_designs_own_width() {
    use pleochroma_cut_core::rough_plan::zoned_plan::{make_relative, resolve_relative};

    let (db, entry_id) = db_with_one_entry();
    let zoning_mm = relative_zoned_custom(&db);
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let shape_at = |width: f64| {
        let design = resolved(Some(named("Zoned Custom")), Some(width), None);
        material_of(resolve(&db, entry_id, &design, &materials))
            .material
            .zoning
            .expect("zoned")
            .zones[0]
            .shape
            .clone()
    };
    let unit = make_relative(&zoning_mm, 7.0).expect("the unit geometry");
    let expected = |width: f64| {
        resolve_relative(&unit, width).expect("scaled").zones[0]
            .shape
            .clone()
    };
    let (narrow, wide) = (shape_at(5.0), shape_at(14.0));
    assert_eq!(narrow, expected(5.0));
    assert_eq!(wide, expected(14.0));
    assert_ne!(narrow, wide, "two widths, two geometries");
}

#[test]
fn a_design_without_a_girdle_width_is_drawn_with_the_viewports_zones() {
    let (db, entry_id) = db_with_one_entry();
    relative_zoned_custom(&db);
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let entry = materials
        .materials()
        .iter()
        .find(|material| material.name == "Zoned Custom")
        .expect("the library holds it")
        .clone();
    let viewport = with_stored_zoning(&lock(&db), entry, 0.0);
    let expected = viewport.zoning.expect("zoned").zones[0].shape.clone();
    for width in [None, Some(0.0)] {
        let design = resolved(Some(named("Zoned Custom")), width, None);
        let got = material_of(resolve(&db, entry_id, &design, &materials));
        assert_eq!(got.girdle_mm, 0.0);
        assert_eq!(
            got.material.zoning.expect("zoned").zones[0].shape,
            expected,
            "{width:?}"
        );
    }
}

#[test]
fn two_materials_that_differ_in_an_accented_capital_stay_two_materials() {
    let (db, entry_id) = db_with_one_entry();
    store_material(&db, "émeraude");
    let zones = test_zoning::zoned_diamond()
        .zoning
        .expect("the fixture is zoned");
    store_zones(&lock(&db), "émeraude", &zones);
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let drawn_and_checked = |name: &str| {
        let design = resolved(Some(named(name)), Some(9.0), Some(file_snapshot()));
        let got = material_of(resolve(&db, entry_id, &design, &materials));
        let machine = pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT;
        let stamp = materials.stamp(Some(name));
        let digest = render_inputs_digest_with(&lock(&db), entry_id, stamp, &machine)
            .expect("the inputs read");
        let checked = checked_inputs(&lock(&db), entry_id, Some(name), Some(digest), &machine);
        (got, checked.is_ok())
    };

    let (other, stored) = drawn_and_checked("ÉMERAUDE");
    assert!(other.material.zoning.is_none());
    assert!(materials.stamp(Some("ÉMERAUDE")).is_none());
    assert!(stored, "the picture is stored");

    let (own, stored) = drawn_and_checked("émeraude");
    assert!(own.material.zoning.is_some());
    assert!(materials.stamp(Some("émeraude")).is_some());
    assert!(stored, "the control is stored");
}
