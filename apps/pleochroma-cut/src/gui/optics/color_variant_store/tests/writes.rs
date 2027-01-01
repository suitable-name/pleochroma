use super::*;

#[test]
fn a_variant_that_does_not_fit_its_material_is_refused_with_the_sentence() {
    let db = db();
    // An isotropic color on a uniaxial built-in host.
    let isotropic = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(500.0, 40.0, 0.2)]);
    let error = save_user_color_variant(
        &db,
        &variant_of("Sapphire", "Flat", isotropic.clone(), AbsorptionUnit::PerMm),
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        error,
        "The variant 'Flat' does not fit Sapphire: it has one color for every direction, and the \
         material needs two colors, along and across the axis"
    );

    // An isotropic color on a biaxial built-in host.
    assert!(
        save_user_color_variant(
            &db,
            &variant_of(
                "Tanzanite",
                "Flat",
                isotropic.clone(),
                AbsorptionUnit::PerMm
            )
        )
        .is_err()
    );

    // A custom (isotropic) material takes an isotropic color only.
    add_custom_material(&db, "Melon");
    assert!(
        save_user_color_variant(
            &db,
            &variant_of("melon", "Flat", isotropic, AbsorptionUnit::PerMm)
        )
        .is_ok()
    );
    assert!(
        save_user_color_variant(
            &db,
            &variant_of("Melon", "Two", uniaxial_tensor(), AbsorptionUnit::PerMm)
        )
        .is_err()
    );
    assert_eq!(user_color_variants(&db, "Melon").unwrap().len(), 1);
}

#[test]
fn a_write_to_one_material_leaves_the_others_alone() {
    let db = db();
    let (a, b) = ("Count Test Stone A", "Count Test Stone B");
    add_custom_material(&db, a);
    add_custom_material(&db, b);
    let asked_as = a.to_uppercase();
    let start = write_count(&asked_as);
    let other = write_count(b);
    let variant = variant_of(
        a,
        "Gone",
        AbsorptionTensor::isotropic(Vec::new()),
        AbsorptionUnit::PerMm,
    );

    let key = save_user_color_variant(&db, &variant).unwrap();
    assert_eq!(write_count(&asked_as), start + 1);
    rename_user_color_variant(&db, &key, "Renamed").unwrap();
    assert_eq!(write_count(&asked_as), start + 2);
    assert!(delete_user_color_variant(&db, &key).unwrap());
    assert_eq!(write_count(&asked_as), start + 3);
    remove_color_variants(&db, "count test stone a").unwrap();
    assert_eq!(write_count(&asked_as), start + 4);

    let blank = ColorVariant {
        label: "  ".to_owned(),
        ..variant
    };
    assert!(save_user_color_variant(&db, &blank).is_err());
    assert_eq!(write_count(&asked_as), start + 4);
    assert_eq!(write_count(b), other);
    assert_eq!(write_count("Count Test Stone Never Written"), 0);
}

/// A variant of `material` with the fitting color, saved under `label`.
fn saved_in(db: &Database, material: &str, label: &str) -> MaterialColorVariantRow {
    let variant = variant_of(material, label, uniaxial_tensor(), AbsorptionUnit::PerMm);
    let key = save_user_color_variant(db, &variant).unwrap();
    db.load_color_variant(&key).unwrap().unwrap()
}

/// A row as another version or a hand edit could leave it, stored without any check.
fn raw_row(key: &str, material: &str, label: &str, variant_json: String) -> MaterialColorVariantRow {
    MaterialColorVariantRow {
        key: key.to_owned(),
        material_name: material.to_owned(),
        label: label.to_owned(),
        version: COLOR_VARIANT_FORMAT_VERSION,
        variant_json,
        created_utc: String::new(),
        updated_utc: String::new(),
    }
}

fn row_of_variant(material: &str, label: &str, key: &str) -> MaterialColorVariantRow {
    let variant = variant_of(material, label, uniaxial_tensor(), AbsorptionUnit::PerMm);
    raw_row(key, material, label, encode_variant(&variant).unwrap())
}

/// The JSON of a color with one value for every direction, which Sapphire does not take.
fn flat_json(material: &str) -> String {
    let tensor = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(500.0, 40.0, 0.2)]);
    encode_variant(&variant_of(material, "Flat", tensor, AbsorptionUnit::PerMm)).unwrap()
}

fn raw_connection(db: &Database) -> rusqlite::Connection {
    rusqlite::Connection::open(db.path().expect("a library file")).unwrap()
}

#[test]
fn a_write_reaches_the_file_and_an_in_memory_library() {
    let (_directory, file) = file_db();
    let memory = db();
    let row = row_of_variant("Sapphire", "A", "user.a");
    for library in [&memory, &file] {
        on_table(library, |rows| rows.save(&row)).unwrap();
        assert!(library.load_color_variant("user.a").unwrap().is_some());
    }

    let error = on_table::<()>(&file, |rows| {
        rows.delete("user.a")?;
        anyhow::bail!("stop")
    })
    .unwrap_err();
    assert!(error.to_string().contains("stop"), "{error:#}");
    let error = on_table::<()>(&memory, |_| anyhow::bail!("stop")).unwrap_err();
    assert!(error.to_string().contains("stop"), "{error:#}");
    for library in [&memory, &file] {
        assert!(library.load_color_variant("user.a").unwrap().is_some());
    }

    raw_connection(&file)
        .execute_batch(
            "CREATE TRIGGER t AFTER INSERT ON material_color_variants BEGIN SELECT 1; END",
        )
        .unwrap();
    let mut ran = false;
    let refused = on_table(&file, |_| {
        ran = true;
        Ok(())
    });
    assert!(refused.is_err());
    assert!(!ran);
}

#[test]
fn an_edit_never_reaches_a_row_of_another_library() {
    let (_first_directory, a) = file_db();
    let (_second_directory, b) = file_db();
    let row = saved_in(&a, "Sapphire", "C");
    let other = saved_in(&b, "Sapphire", "C");
    for edit in [VariantEdit::Rename("X"), VariantEdit::Delete] {
        assert!(!edit_user_color_variant_if_current(&b, &row, edit).unwrap());
    }
    assert_eq!(
        b.load_color_variants_of_material("Sapphire").unwrap(),
        std::slice::from_ref(&other)
    );

    b.color_variants().insert_as_is(&row).unwrap();
    assert!(edit_user_color_variant_if_current(&b, &row, VariantEdit::Delete).unwrap());
    assert_eq!(
        b.load_color_variants_of_material("Sapphire").unwrap(),
        [other]
    );
}

#[test]
fn save_rename_and_delete_meet_the_same_checks() {
    for (sql, sentence) in [
        (
            "UPDATE library_writer SET min_generation = min_generation + 1",
            "This version of the program cannot edit this library format",
        ),
        (
            "CREATE TRIGGER t AFTER UPDATE ON material_color_variants BEGIN SELECT 1; END",
            "This version of the program cannot edit the library table material_color_variants",
        ),
    ] {
        let (_directory, db) = file_db();
        let row = saved_in(&db, "Sapphire", "C");
        raw_connection(&db).execute_batch(sql).unwrap();
        let other = variant_of("Sapphire", "D", uniaxial_tensor(), AbsorptionUnit::PerMm);
        let errors = [
            save_user_color_variant(&db, &other).unwrap_err(),
            edit_user_color_variant_if_current(&db, &row, VariantEdit::Rename("X")).unwrap_err(),
            edit_user_color_variant_if_current(&db, &row, VariantEdit::Delete).unwrap_err(),
        ];
        for error in errors {
            assert_eq!(error.to_string(), sentence);
        }
        assert_eq!(
            db.load_color_variants_of_material("Sapphire").unwrap(),
            [row]
        );
    }
}

#[test]
fn an_in_memory_library_saves_renames_and_deletes_without_a_file() {
    let db = db();
    assert!(db.path().is_none());
    let variant = variant_of("Sapphire", "Mine", uniaxial_tensor(), AbsorptionUnit::PerMm);
    let key = save_user_color_variant(&db, &variant).unwrap();
    rename_user_color_variant(&db, &key, "Yours").unwrap();
    let labels: Vec<String> = db
        .load_color_variants_of_material("Sapphire")
        .unwrap()
        .into_iter()
        .map(|row| row.label)
        .collect();
    assert_eq!(labels, ["Yours"]);
    assert!(delete_user_color_variant(&db, &key).unwrap());
    assert!(db.load_color_variant(&key).unwrap().is_none());
}

#[test]
fn a_variant_that_no_longer_fits_can_be_renamed_and_deleted() {
    let db = db();
    let stored = raw_row("user.flat", "Sapphire", "Flat", flat_json("Sapphire"));
    db.save_color_variant(&stored).unwrap();
    assert!(load_user_color_variant(&db, "user.flat").is_err());
    let row = db.load_color_variant("user.flat").unwrap().unwrap();
    assert!(
        edit_user_color_variant_if_current(&db, &row, VariantEdit::Rename("Kept")).unwrap()
    );
    let renamed = db.load_color_variant("user.flat").unwrap().unwrap();
    assert_eq!(renamed.label, "Kept");
    assert_eq!(renamed.variant_json, row.variant_json);
    assert!(edit_user_color_variant_if_current(&db, &renamed, VariantEdit::Delete).unwrap());
    assert!(db.load_color_variant("user.flat").unwrap().is_none());
}

#[test]
fn a_variant_of_a_missing_material_can_be_renamed() {
    let db = db();
    let stored = raw_row("user.flat", "Not Saved", "Flat", flat_json("Not Saved"));
    db.save_color_variant(&stored).unwrap();
    let row = db.load_color_variant("user.flat").unwrap().unwrap();
    assert!(
        edit_user_color_variant_if_current(&db, &row, VariantEdit::Rename("Kept")).unwrap()
    );
}

#[test]
fn a_row_this_version_cannot_read_is_never_renamed() {
    let db = db();
    let good = saved_in(&db, "Sapphire", "Good");
    saved_in(&db, "Sapphire", "Second");
    let refused = |row: &MaterialColorVariantRow, label: &str, sentence: &str| {
        let error = edit_user_color_variant_if_current(&db, row, VariantEdit::Rename(label))
            .unwrap_err()
            .to_string();
        assert!(error.contains(sentence), "{error}");
        assert_eq!(
            db.load_color_variant(&row.key).unwrap().as_ref(),
            Some(row)
        );
    };
    refused(&good, "   ", "a name");
    refused(&good, "Material Default", "already used by the color picker");
    refused(&good, "second", "already exists for Sapphire");
    for (key, version, text, sentence) in [
        ("user.zero", 0, None, "unsupported format version"),
        (
            "user.newer",
            COLOR_VARIANT_FORMAT_VERSION + 1,
            None,
            "newer version",
        ),
        (
            "user.damaged",
            COLOR_VARIANT_FORMAT_VERSION,
            Some("{\"unit\":\"per_mm\""),
            "cannot be read",
        ),
    ] {
        let mut row = row_of_variant("Sapphire", key, key);
        row.version = version;
        if let Some(text) = text {
            row.variant_json = text.to_owned();
        }
        db.save_color_variant(&row).unwrap();
        let stored = db.load_color_variant(key).unwrap().unwrap();
        refused(&stored, "Kept", sentence);
    }
}

#[test]
fn both_spellings_of_a_reserved_name_are_refused() {
    let db = db();
    let saved = saved_in(&db, "Sapphire", "Good");
    for label in ["Custom...", "cUsToM...", "Custom\u{2026}", "CUSTOM\u{2026}"] {
        let variant = variant_of("Sapphire", label, uniaxial_tensor(), AbsorptionUnit::PerMm);
        let sentence = format!("'{label}' is already used by the color picker. Choose another name");
        assert_eq!(save_user_color_variant(&db, &variant).unwrap_err().to_string(), sentence);
        assert_eq!(
            rename_user_color_variant(&db, &saved.key, label).unwrap_err().to_string(),
            sentence
        );
    }
    assert_eq!(user_color_variants(&db, "Sapphire").unwrap().len(), 1);
    assert_eq!(db.load_color_variant(&saved.key).unwrap(), Some(saved));
}

#[test]
fn the_store_refuses_a_variant_by_that_name() {
    let db = db();
    let teal = saved_in(&db, "Sapphire", "Teal");
    let ok = variant_of("Sapphire", "New", uniaxial_tensor(), AbsorptionUnit::PerMm);
    let said = |variant: &ColorVariant| {
        save_user_color_variant(&db, variant)
            .unwrap_err()
            .to_string()
    };
    let labelled = |label: &str| ColorVariant {
        label: label.to_owned(),
        ..ok.clone()
    };
    assert_eq!(said(&labelled(" ")), BLANK_NAME);
    assert_eq!(BLANK_NAME, "Give the variant a name before saving it");
    assert_eq!(
        rename_user_color_variant(&db, &teal.key, " ")
            .unwrap_err()
            .to_string(),
        "Give the variant a name"
    );
    let mut homeless = ok.clone();
    homeless.material = " ".to_owned();
    assert_eq!(said(&homeless), "A variant needs a material to belong to");
    let mut foreign = ok.clone();
    foreign.key = "sapphire.teal".to_owned();
    assert_eq!(
        said(&foreign),
        "'sapphire.teal' is not the key of a saved variant (it must start with 'user.')"
    );
    let mut broken = labelled("N");
    broken.absorption.o_ray[0].peak = f32::NAN;
    assert_eq!(said(&broken), "The variant 'N' has a value that is not a number");
    assert_eq!(
        said(&labelled("teal")),
        "A variant named 'teal' already exists for Sapphire. Choose another name"
    );
    let moved = ColorVariant {
        key: teal.key,
        material: "Ruby".to_owned(),
        ..ok.clone()
    };
    assert_eq!(said(&moved), "This saved variant belongs to a different material");
}

#[test]
fn the_store_refuses_a_row_it_cannot_use_by_that_name() {
    let db = db();
    let teal = saved_in(&db, "Sapphire", "Teal");
    let load = |version: u32, text: &str| {
        let mut row = teal.clone();
        row.version = version;
        row.variant_json = text.to_owned();
        db.save_color_variant(&row).unwrap();
        load_user_color_variant(&db, &teal.key)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        load(2, &teal.variant_json),
        "The variant 'Teal' was saved by a newer version of the program and cannot be used here"
    );
    assert_eq!(
        load(0, &teal.variant_json),
        "The saved variant 'Teal' has an unsupported format version"
    );
    let damaged = load(1, "{");
    assert!(
        damaged.starts_with("The saved variant 'Teal' cannot be read"),
        "{damaged}"
    );

    assert_eq!(
        rename_user_color_variant(&db, "user.gone", "X")
            .unwrap_err()
            .to_string(),
        "The saved variant 'user.gone' no longer exists"
    );
    let flat = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(500.0, 40.0, 0.2)]);
    let misfit = save_user_color_variant(
        &db,
        &variant_of("Sapphire", "Flat", flat, AbsorptionUnit::PerMm),
    )
    .unwrap_err()
    .to_string();
    assert!(
        misfit.starts_with("The variant 'Flat' does not fit Sapphire: "),
        "{misfit}"
    );
}

/// A file library with the saved colors "A" and "B" of Sapphire, "B" with a version no
/// reader takes.
fn with_a_damaged_row() -> (tempfile::TempDir, Database, MaterialColorVariantRow) {
    let (directory, db) = file_db();
    let a = saved_in(&db, "Sapphire", "A");
    let b = saved_in(&db, "Sapphire", "B");
    raw_connection(&db)
        .execute(
            "UPDATE material_color_variants SET version = -1 WHERE key = ?1",
            [&b.key],
        )
        .unwrap();
    (directory, db, a)
}

#[test]
fn a_damaged_row_does_not_empty_the_color_list() {
    let (_directory, db, a) = with_a_damaged_row();
    let listed = user_color_variants(&db, "Sapphire").unwrap();
    let keys: Vec<&str> = listed.iter().map(|variant| variant.key.as_str()).collect();
    assert_eq!(keys, [a.key.as_str()]);
}

#[test]
fn a_damaged_row_does_not_stop_a_save_or_a_rename() {
    let (_directory, db, a) = with_a_damaged_row();
    let c = variant_of("Sapphire", "C", uniaxial_tensor(), AbsorptionUnit::PerMm);
    save_user_color_variant(&db, &c).unwrap();
    assert!(edit_user_color_variant_if_current(&db, &a, VariantEdit::Rename("A 2")).unwrap());
    let error = save_user_color_variant(&db, &c).unwrap_err().to_string();
    assert!(error.contains("already exists for Sapphire"), "{error}");
    let damaged: i64 = raw_connection(&db)
        .query_row(
            "SELECT version FROM material_color_variants WHERE label = 'B'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(damaged, -1);
}
