use super::*;
use pleochroma::optics::absorption::AbsorptionBand;
use pleochroma_vault::db::sqlite::CustomMaterialParams;

mod writes;

fn db() -> Database {
    Database::new(Some(":memory:")).expect("in-memory vault")
}

fn file_db() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().expect("temporary vault");
    let path = dir.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("open temporary vault");
    (dir, db)
}

#[test]
fn a_label_is_made_unique_among_the_taken_ones() {
    let taken = vec!["Blue".to_owned(), "blue 2".to_owned()];
    assert_eq!(unique_label("Pink", &taken), "Pink");
    assert_eq!(unique_label("Blue", &taken), "Blue 3");
    assert_eq!(unique_label("  Blue ", &[]), "Blue");
}

#[test]
fn the_suggested_name_is_the_first_direction_family_or_custom() {
    assert_eq!(suggested_label(&["Green", "Blue"], &[]), "Green");
    assert_eq!(suggested_label(&[], &[]), "Custom");
    assert_eq!(
        suggested_label(&["Green"], &["Green".to_owned()]),
        "Green 2"
    );
}

fn add_custom_material(db: &Database, name: &str) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.55,
        dispersion: 0.01,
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
    .expect("material saved");
}

/// A uniaxial tensor with awkward float values (a wavelength band, an energy band).
fn uniaxial_tensor() -> AbsorptionTensor {
    AbsorptionTensor::uniaxial(
        vec![
            AbsorptionBand::new(570.123, 41.7, 0.034_567),
            AbsorptionBand::energy(451.1, 1500.5, 0.000_123),
        ],
        vec![AbsorptionBand::new(430.0, 38.3333, 0.12)],
    )
}

/// A biaxial tensor with three different band sets.
fn biaxial_tensor() -> AbsorptionTensor {
    AbsorptionTensor::biaxial(
        vec![AbsorptionBand::new(600.7, 55.55, 0.31)],
        vec![
            AbsorptionBand::energy(520.3, 2100.1, 0.077),
            AbsorptionBand::new(380.0, 25.0, 1.0e-7),
        ],
        vec![AbsorptionBand::new(455.5, 30.3, 0.6)],
    )
}

fn variant_of(
    material: &str,
    label: &str,
    absorption: AbsorptionTensor,
    unit: AbsorptionUnit,
) -> ColorVariant {
    ColorVariant {
        key: String::new(),
        label: label.to_string(),
        material: material.to_string(),
        absorption,
        unit,
        reference_path_mm: 7.25,
        provenance: VariantProvenance::User,
    }
}

/// Every number of two tensors is the same bit pattern.
fn assert_bit_exact(a: &AbsorptionTensor, b: &AbsorptionTensor) {
    assert_eq!(a.is_pleochroic, b.is_pleochroic);
    assert_eq!(a.beta_ray.is_some(), b.beta_ray.is_some());
    let sets = |t: &AbsorptionTensor| {
        let mut sets = vec![t.o_ray.clone(), t.e_ray.clone()];
        sets.extend(t.beta_ray.clone());
        sets
    };
    let (left, right) = (sets(a), sets(b));
    assert_eq!(left.len(), right.len());
    for (x, y) in left.iter().zip(&right) {
        assert_eq!(x.len(), y.len());
        for (p, q) in x.iter().zip(y) {
            assert_eq!(p.center_nm.to_bits(), q.center_nm.to_bits());
            assert_eq!(p.width_nm.to_bits(), q.width_nm.to_bits());
            assert_eq!(p.peak.to_bits(), q.peak.to_bits());
            assert_eq!(p.shape, q.shape);
        }
    }
}

#[test]
fn a_uniaxial_and_a_biaxial_tensor_round_trip_through_the_json_bit_exact() {
    let db = db();
    for (material, tensor) in [
        ("Sapphire", uniaxial_tensor()),
        ("Tanzanite", biaxial_tensor()),
    ] {
        let variant = variant_of(material, "Round Trip", tensor, AbsorptionUnit::PerMm);
        let key = save_user_color_variant(&db, &variant).unwrap();
        let loaded = load_user_color_variant(&db, &key).unwrap().unwrap();
        assert_bit_exact(&variant.absorption, &loaded.absorption);
        assert_eq!(loaded.absorption, variant.absorption);
        assert_eq!(loaded.unit, AbsorptionUnit::PerMm);
        assert_eq!(
            loaded.reference_path_mm.to_bits(),
            variant.reference_path_mm.to_bits()
        );
        assert_eq!(loaded.provenance, VariantProvenance::User);
        assert_eq!(loaded.material, material);
    }
}

#[test]
fn the_json_spells_the_unit_and_the_band_shape_explicitly() {
    let variant = variant_of(
        "Sapphire",
        "Spelled",
        uniaxial_tensor(),
        AbsorptionUnit::ModelUnit,
    );
    let text = encode_variant(&variant).unwrap();
    assert!(text.contains("\"unit\":\"model_unit\""), "{text}");
    assert!(text.contains("\"shape\":\"energy\""), "{text}");
    assert!(text.contains("\"shape\":\"wavelength\""), "{text}");
    assert!(text.contains("\"reference_path_mm\":7.25"), "{text}");
}

#[test]
fn an_empty_key_gets_a_new_user_key_and_a_known_key_is_updated() {
    let db = db();
    let mut variant = variant_of(
        "Sapphire",
        "First",
        uniaxial_tensor(),
        AbsorptionUnit::PerMm,
    );
    let first = save_user_color_variant(&db, &variant).unwrap();
    variant.label = "Second".to_string();
    let second = save_user_color_variant(&db, &variant).unwrap();
    variant.label = "First".to_string();
    assert!(first.starts_with("user."));
    assert_eq!(first.len(), "user.".len() + 36);
    assert_ne!(first, second, "two saves of an empty key make two variants");
    assert_eq!(user_color_variants(&db, "sapphire").unwrap().len(), 2);

    variant.key = first.clone();
    variant.label = "  Edited  ".to_string();
    assert_eq!(save_user_color_variant(&db, &variant).unwrap(), first);
    let loaded = load_user_color_variant(&db, &first).unwrap().unwrap();
    assert_eq!(loaded.label, "Edited");
    assert_eq!(user_color_variants(&db, "Sapphire").unwrap().len(), 2);
}

#[test]
fn a_label_another_saved_variant_of_the_material_has_is_refused() {
    let db = db();
    let blue = variant_of("Sapphire", "Blue", uniaxial_tensor(), AbsorptionUnit::PerMm);
    let key = save_user_color_variant(&db, &blue).unwrap();

    // The same label again, in any case and with stray spaces, is a second row: refused.
    for label in ["Blue", "blue", "  BLUE "] {
        let again = variant_of("Sapphire", label, uniaxial_tensor(), AbsorptionUnit::PerMm);
        let error = save_user_color_variant(&db, &again)
            .unwrap_err()
            .to_string();
        assert!(error.contains("already exists for Sapphire"), "{error}");
    }
    assert_eq!(user_color_variants(&db, "Sapphire").unwrap().len(), 1);

    // Saving the variant again under its own key and label is an edit, and passes.
    let edit = ColorVariant {
        key: key.clone(),
        ..blue
    };
    assert_eq!(save_user_color_variant(&db, &edit).unwrap(), key);

    // Another material may use the label, and a rename onto a taken label is refused.
    let ruby = variant_of("Ruby", "Blue", uniaxial_tensor(), AbsorptionUnit::PerMm);
    assert!(save_user_color_variant(&db, &ruby).is_ok());
    // "Pink" and "Rose" are labels of the color picker's own Sapphire entries
    // now (such a name is refused as already used), so the rename uses labels no built-in has.
    let pink = variant_of(
        "Sapphire",
        "Studio Pink",
        uniaxial_tensor(),
        AbsorptionUnit::PerMm,
    );
    let pink_key = save_user_color_variant(&db, &pink).unwrap();
    let error = rename_user_color_variant(&db, &pink_key, "blue")
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists for Sapphire"), "{error}");
    assert!(rename_user_color_variant(&db, &pink_key, "Studio Pink").is_ok());
    assert!(rename_user_color_variant(&db, &pink_key, "Studio Rose").is_ok());
}

#[test]
fn a_colorless_material_default_can_be_duplicated_as_a_saved_variant() {
    // Quartz's own tensor is isotropic and empty on a uniaxial host: it has no pleochroism to
    // lose, so the copy fits.
    let db = db();
    let colorless = AbsorptionTensor::isotropic(vec![]);
    let copy = variant_of(
        "Quartz",
        "Colorless Copy",
        colorless,
        AbsorptionUnit::ModelUnit,
    );
    let key = save_user_color_variant(&db, &copy).unwrap();
    let loaded = load_user_color_variant(&db, &key).unwrap().unwrap();
    assert_eq!(loaded.absorption, copy.absorption);
}

#[test]
fn a_variant_of_another_material_is_not_listed() {
    let db = db();
    let variant = variant_of("Sapphire", "Mine", uniaxial_tensor(), AbsorptionUnit::PerMm);
    save_user_color_variant(&db, &variant).unwrap();
    assert_eq!(
        user_color_variants(&db, "Ruby").unwrap(),
        [] as [ColorVariant; 0]
    );
    assert_eq!(load_user_color_variant(&db, "user.missing").unwrap(), None);
}

#[test]
fn rename_and_delete_work_by_key() {
    let db = db();
    let variant = variant_of("Sapphire", "Old", uniaxial_tensor(), AbsorptionUnit::PerMm);
    let key = save_user_color_variant(&db, &variant).unwrap();
    rename_user_color_variant(&db, &key, " New ").unwrap();
    assert_eq!(
        load_user_color_variant(&db, &key).unwrap().unwrap().label,
        "New"
    );
    assert!(rename_user_color_variant(&db, &key, "   ").is_err());
    assert!(rename_user_color_variant(&db, "user.missing", "X").is_err());

    assert!(delete_user_color_variant(&db, &key).unwrap());
    assert!(!delete_user_color_variant(&db, &key).unwrap());
    assert_eq!(
        user_color_variants(&db, "Sapphire").unwrap(),
        [] as [ColorVariant; 0]
    );
}

#[test]
fn a_blank_label_a_foreign_key_and_a_non_finite_number_are_refused() {
    let db = db();
    let ok = variant_of("Sapphire", "Fine", uniaxial_tensor(), AbsorptionUnit::PerMm);
    let mut blank = ok.clone();
    blank.label = "  ".to_string();
    assert!(save_user_color_variant(&db, &blank).is_err());

    let mut foreign = ok.clone();
    foreign.key = "sapphire.padparadscha".to_string();
    assert!(save_user_color_variant(&db, &foreign).is_err());

    let mut nan = ok;
    nan.absorption.o_ray[0].peak = f32::NAN;
    assert!(save_user_color_variant(&db, &nan).is_err());
    assert_eq!(
        user_color_variants(&db, "Sapphire").unwrap(),
        [] as [ColorVariant; 0]
    );
}

#[test]
fn an_unknown_material_cannot_accept_a_variant() {
    let (_directory, db) = file_db();
    let variant = variant_of(
        "Not Yet Saved",
        "Early",
        AbsorptionTensor::isotropic(Vec::new()),
        AbsorptionUnit::PerMm,
    );
    assert!(save_user_color_variant(&db, &variant).is_err());
    assert_eq!(
        db.load_color_variants_of_material("Not Yet Saved").unwrap(),
        [] as [MaterialColorVariantRow; 0]
    );
    add_custom_material(&db, "Not Yet Saved");
    let key = save_user_color_variant(&db, &variant).unwrap();
    assert_eq!(
        load_user_color_variant(&db, &key)
            .unwrap()
            .unwrap()
            .absorption,
        variant.absorption
    );
}

#[test]
fn zero_versions_paths_and_reserved_action_labels_are_refused() {
    let (_directory, db) = file_db();
    let mut variant = variant_of(
        "Sapphire",
        "Material Default",
        uniaxial_tensor(),
        AbsorptionUnit::PerMm,
    );
    assert!(save_user_color_variant(&db, &variant).is_err());
    variant.label = "My color".to_owned();
    variant.reference_path_mm = 0.0;
    assert!(save_user_color_variant(&db, &variant).is_err());
    assert_eq!(
        db.load_color_variants_of_material("Sapphire").unwrap(),
        [] as [MaterialColorVariantRow; 0]
    );
    variant.reference_path_mm = 7.0;
    let key = save_user_color_variant(&db, &variant).unwrap();
    let mut row = db.load_color_variant(&key).unwrap().unwrap();
    row.version = 0;
    db.save_color_variant(&row).unwrap();
    assert!(load_user_color_variant(&db, &key).is_err());
    assert!(rename_user_color_variant(&db, &key, "New name").is_err());
    assert_eq!(
        db.load_color_variant(&key).unwrap().unwrap().variant_json,
        row.variant_json
    );
}

#[test]
fn a_newer_version_is_refused_with_a_sentence_and_left_out_of_the_list() {
    let db = db();
    let variant = variant_of(
        "Sapphire",
        "Future",
        uniaxial_tensor(),
        AbsorptionUnit::PerMm,
    );
    let key = save_user_color_variant(&db, &variant).unwrap();
    let mut row = db.load_color_variant(&key).unwrap().unwrap();
    row.version = COLOR_VARIANT_FORMAT_VERSION + 1;
    db.save_color_variant(&row).unwrap();

    let error = load_user_color_variant(&db, &key).unwrap_err().to_string();
    assert!(error.contains("newer version"), "{error}");
    assert!(error.contains("Future"), "{error}");
    assert_eq!(
        user_color_variants(&db, "Sapphire").unwrap(),
        [] as [ColorVariant; 0]
    );
    // The row is still in the vault: an older build never deletes what it cannot read.
    assert!(db.load_color_variant(&key).unwrap().is_some());
}

#[test]
fn a_damaged_row_is_refused_with_a_sentence() {
    let db = db();
    db.save_color_variant(&MaterialColorVariantRow {
        key: "user.bad".to_string(),
        material_name: "Sapphire".to_string(),
        label: "Broken".to_string(),
        version: 1,
        variant_json: "{\"unit\":\"per_mm\"".to_string(),
        created_utc: String::new(),
        updated_utc: String::new(),
    })
    .unwrap();
    let error = load_user_color_variant(&db, "user.bad")
        .unwrap_err()
        .to_string();
    assert!(error.contains("Broken"), "{error}");
    assert_eq!(
        user_color_variants(&db, "Sapphire").unwrap(),
        [] as [ColorVariant; 0]
    );
}

#[test]
fn deleting_a_material_removes_its_variants() {
    let db = db();
    let variant = variant_of("Sapphire", "Mine", uniaxial_tensor(), AbsorptionUnit::PerMm);
    save_user_color_variant(&db, &variant).unwrap();
    save_user_color_variant(
        &db,
        &variant_of("Ruby", "Mine", uniaxial_tensor(), AbsorptionUnit::PerMm),
    )
    .unwrap();
    assert_eq!(remove_color_variants(&db, "SAPPHIRE").unwrap(), 1);
    assert_eq!(remove_color_variants(&db, "SAPPHIRE").unwrap(), 0);
    assert_eq!(
        user_color_variants(&db, "Sapphire").unwrap(),
        [] as [ColorVariant; 0]
    );
    assert_eq!(user_color_variants(&db, "Ruby").unwrap().len(), 1);
}

#[test]
fn delayed_edits_reject_another_connection_and_only_change_the_confirmed_revision() {
    // The window thread is refused at once; a worker would wait for the other writer.
    crate::gui::window_thread::mark();
    let (dir, first) = file_db();
    let path = dir.path().join("vault.sqlite");
    let second = Database::new(path.to_str()).unwrap();
    let color = |label| variant_of("Sapphire", label, uniaxial_tensor(), AbsorptionUnit::PerMm);
    let b = save_user_color_variant(&first, &color("B")).unwrap();
    let c = save_user_color_variant(&first, &color("C")).unwrap();
    let expected = first.load_color_variant(&c).unwrap().unwrap();

    let mut competing = rusqlite::Connection::open(path).unwrap();
    let transaction = competing
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let busy = edit_user_color_variant_if_current(&first, &expected, VariantEdit::Delete)
        .unwrap_err();
    assert!(
        busy.to_string()
            .contains("The library could not be locked for editing"),
        "{busy:#}"
    );
    transaction.rollback().unwrap();

    rename_user_color_variant(&second, &c, "Other Window").unwrap();
    for edit in [VariantEdit::Rename("Stale Draft"), VariantEdit::Delete] {
        assert!(!edit_user_color_variant_if_current(&first, &expected, edit).unwrap());
    }
    let fresh = first.load_color_variant(&c).unwrap().unwrap();
    assert_eq!(fresh.label, "Other Window");
    let taken = edit_user_color_variant_if_current(&first, &fresh, VariantEdit::Rename(" b "))
        .unwrap_err();
    assert!(taken.to_string().contains("already exists"), "{taken:#}");

    assert!(
        edit_user_color_variant_if_current(&first, &fresh, VariantEdit::Rename("  Confirmed  "))
            .unwrap()
    );
    let renamed = second.load_color_variant(&c).unwrap().unwrap();
    assert_eq!(renamed.label, "Confirmed");
    assert_eq!(renamed.created_utc, expected.created_utc);
    assert_eq!(renamed.variant_json, expected.variant_json);
    assert!(edit_user_color_variant_if_current(&first, &renamed, VariantEdit::Delete).unwrap());
    assert!(!edit_user_color_variant_if_current(&first, &renamed, VariantEdit::Delete).unwrap());
    assert!(second.load_color_variant(&c).unwrap().is_none());
    assert_eq!(second.load_color_variant(&b).unwrap().unwrap().label, "B");
}

#[cfg(unix)]
#[test]
fn delayed_write_refuses_a_replaced_vault_file() {
    let (dir, db) = file_db();
    let path = dir.path().join("vault.sqlite");
    let mut writer = VaultWriter::bind(&db).unwrap();
    std::fs::rename(&path, dir.path().join("original.sqlite")).unwrap();
    std::fs::write(&path, b"replacement").unwrap();

    let error = writer.write(&db, |_| Ok(())).unwrap_err();
    assert!(error.to_string().contains("was replaced"), "{error:#}");
    assert_eq!(std::fs::read(path).unwrap().as_slice(), b"replacement");
}
