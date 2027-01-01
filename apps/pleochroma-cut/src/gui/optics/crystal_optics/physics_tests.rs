//! The render-physics columns (per-axis curves, inclusion families, structure) through the
//! editor's save and the row-to-material conversion.

use super::*;
use pleochroma::optics::{
    dispersion::DispersionModel,
    inclusions::{CrystalDir, Family, FamilyKind},
    materials::OpticalCharacter,
};
use pleochroma_cut_core::material::{
    PerAxisDispersion, inclusion_families_to_json, per_axis_dispersion_to_json,
};

fn fields() -> MaterialSaveFields<'static> {
    MaterialSaveFields {
        ri: 1.77,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [0.0; 3],
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        per_axis_dispersion_json: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    }
}

fn material() -> GemMaterial {
    GemMaterial::new_custom("Silky", 1.77, 0.018, -0.008, [0.0; 3])
}

/// The extraordinary curve of [`material`], which is uniaxial negative: it has to lie below the
/// ordinary curve at every wavelength from 300 to 780 nm, or the row is built without it. The
/// ordinary curve is `1.742_9 + 0.009_42 / um^2`; this one has the smaller constant and the
/// smaller dispersion term (`n_d` 1.760 against 1.770).
fn e_curve() -> DispersionModel {
    DispersionModel::Cauchy {
        a: 1.734,
        b: 0.009,
        c: 0.0,
    }
}

fn stored(db: &Database) -> CustomMaterialRow {
    db.get_custom_materials()
        .expect("read")
        .into_iter()
        .next()
        .expect("one row")
}

/// The library load warns about a row whose per-axis curves are not used, beside a zone
/// problem, and is silent for a row that uses them.
#[test]
fn the_library_load_warns_about_unused_curves() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let save = |curve: DispersionModel| {
        let text = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(curve)).unwrap();
        save_gem_material(
            &db,
            &material(),
            &MaterialSaveFields {
                per_axis_dispersion_json: Some(&text),
                ..fields()
            },
        )
        .expect("saves");
        stored(&db)
    };
    assert_eq!(library_load_warning(None, &[save(e_curve())]), None);
    let crossed = save(DispersionModel::Cauchy {
        a: 1.8,
        b: 0.009,
        c: 0.0,
    });
    let zones = ("Banded".to_owned(), "damaged".to_owned());
    assert_eq!(
        library_load_warning(Some(&zones), &[crossed]).as_deref(),
        Some(
            "The zones of 'Banded' could not be used; it renders in its base color. (damaged) \
             The per-axis curves of 'Silky' are not used. At 380 nm the extraordinary-ray index \
             is not below the ordinary-ray index."
        )
    );
}

/// Text is stored in the render-physics columns; blank text and `None` clear them.
#[test]
fn a_save_writes_the_render_physics_columns_as_given() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let curve = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(e_curve())).unwrap();
    let families = inclusion_families_to_json(&[Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }])
    .unwrap();
    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            per_axis_dispersion_json: Some(&curve),
            inclusion_families_json: Some(&families),
            structure_json: Some("{}"),
            ..fields()
        },
    )
    .expect("first save");
    let row = stored(&db);
    assert_eq!(
        row.per_axis_dispersion_json.as_deref(),
        Some(curve.as_str())
    );
    assert_eq!(
        row.inclusion_families_json.as_deref(),
        Some(families.as_str())
    );
    assert_eq!(row.structure_json.as_deref(), Some("{}"));

    let other = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(DispersionModel::Cauchy {
        a: 1.735,
        b: 0.009,
        c: 0.0,
    }))
    .unwrap();
    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            per_axis_dispersion_json: Some(&other),
            inclusion_families_json: Some(&families),
            structure_json: Some(r#"{"a":1}"#),
            ..fields()
        },
    )
    .expect("second save");
    let row = stored(&db);
    assert_eq!(
        row.per_axis_dispersion_json.as_deref(),
        Some(other.as_str())
    );
    assert_eq!(
        row.inclusion_families_json.as_deref(),
        Some(families.as_str())
    );
    assert_eq!(row.structure_json.as_deref(), Some(r#"{"a":1}"#));

    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            per_axis_dispersion_json: Some("  "),
            inclusion_families_json: None,
            structure_json: Some("{}"),
            ..fields()
        },
    )
    .expect("clearing save");
    let row = stored(&db);
    assert_eq!(row.per_axis_dispersion_json, None);
    assert_eq!(row.inclusion_families_json, None);
    assert_eq!(row.structure_json.as_deref(), Some("{}"));
}

/// A stored row builds the stone with its curve and its families; the same row without them is
/// what `new_custom` infers.
#[test]
fn a_row_with_render_physics_builds_the_curve_and_the_families() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let curve = per_axis_dispersion_to_json(&PerAxisDispersion::Uniaxial(e_curve())).unwrap();
    let families = inclusion_families_to_json(&[Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }])
    .unwrap();
    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            per_axis_dispersion_json: Some(&curve),
            inclusion_families_json: Some(&families),
            ..fields()
        },
    )
    .expect("save");
    let built = gem_material_from_row(&stored(&db));
    assert_eq!(built.uniaxial_extraordinary_dispersion, Some(e_curve()));
    assert!(built.oriented_inclusions().is_some());

    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            per_axis_dispersion_json: Some(""),
            inclusion_families_json: Some(""),
            ..fields()
        },
    )
    .expect("clear");
    let plain = gem_material_from_row(&stored(&db));
    assert_eq!(plain.uniaxial_extraordinary_dispersion, None);
    assert!(plain.oriented_inclusions().is_none());
    assert_eq!(
        plain,
        GemMaterial::new_custom("Silky", 1.77, 0.018, -0.008, [0.0; 3])
    );
}

/// The biaxial curve seed of the Material Editor (the editor crate's `curves::seeded`) reads
/// the dialog's fields as the material stores them: the refractive index is `n_beta`, `delta`
/// is `n_beta - n_alpha` and the birefringence is `n_gamma - n_alpha`. This pins that reading
/// to `GemMaterial::biaxial_indicatrix`, so the seed and the optics cannot drift apart.
#[test]
fn the_biaxial_curve_seed_reads_the_dialog_fields_as_the_material_does() {
    let (ri, delta, biref) = (1.60_f32, 0.010_f32, 0.030_f32);
    let mut material = GemMaterial::new_custom("Biaxial Seed", ri, 0.015, biref, [0.0; 3]);
    material.optical_character = OpticalCharacter::BiaxialPositive;
    material.biaxial_delta_beta_alpha = Some(delta);
    let indicatrix = material.biaxial_indicatrix(589.3).expect("biaxial");
    // The seed's two curves start from these indices.
    let mut form = pleochroma_editor::material_editor::prefill(None).form;
    form.refractive_index = ri;
    form.dispersion = 0.015;
    form.birefringence = biref;
    form.biaxial_delta_beta_alpha = delta;
    form.optical_character_index = 3;
    let seed = pleochroma_editor::material_editor::curves::seeded(&form);
    let index = |curve: usize| {
        pleochroma_editor::material_editor::curves::curve_model(2, &seed.texts[curve])
            .expect("a usable seed")
            .n_d()
    };
    let (seed_alpha, seed_gamma) = (index(0), index(1));
    assert!((indicatrix.n_alpha - seed_alpha).abs() < 1e-3);
    assert!((indicatrix.n_beta - ri).abs() < 1e-3);
    assert!((indicatrix.n_gamma - seed_gamma).abs() < 1e-3);
}

/// Gem data is written as given, `None` clears it, and the stored text reads back as the
/// display type.
#[test]
fn a_save_writes_the_gem_data_as_given() {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    let json = r#"{"mohs":[7.5,8.0],"toughness":["good","good"],"cleavage":"Imperfect basal"}"#;
    save_gem_material(
        &db,
        &material(),
        &MaterialSaveFields {
            gem_data_json: Some(json),
            ..fields()
        },
    )
    .expect("save with data");
    let rows = db.get_custom_materials().expect("read");
    assert_eq!(rows[0].gem_data_json.as_deref(), Some(json));
    let entries = custom_material_gem_data_from_rows(&rows);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.mohs, Some((7.5, 8.0)));
    assert_eq!(entries[0].1.cleavage.as_deref(), Some("Imperfect basal"));

    save_gem_material(&db, &material(), &fields()).expect("save without");
    let rows = db.get_custom_materials().expect("read again");
    assert_eq!(rows[0].gem_data_json, None);
    // Only the recorded crystal system is left of the entry.
    let entries = custom_material_gem_data_from_rows(&rows);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].1,
        CustomGemData {
            crystal_system: Some(CrystalSystem::Trigonal),
            ..CustomGemData::default()
        }
    );
}
